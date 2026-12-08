use iron_domain::{Quality, Value};
use iron_transport::{
    in_process, AlarmEvent, AlarmTransition, Bus, Command, CommandResult, CommandState, Config, ConfigError, DataMessage, EdgeSession,
    Hello, Issuer, Lane, ManualClock, SampleMessage, SendError, SessionError, SessionStatus, UndeliveredReason, PROTOCOL_VERSION,
};
use std::collections::HashSet;
use std::sync::Arc;

const T0: i64 = 1_750_000_000_000;

fn config() -> Config {
    Config::new(
        "greenhouse",
        "h1",
        vec![
            ("edge-01".to_string(), vec!["zone_1".to_string(), "zone_2".to_string()]),
            ("edge-02".to_string(), vec!["zone_3".to_string()]),
        ],
    )
}

fn bus_with(adjust: impl FnOnce(&mut Config)) -> (Bus, Arc<ManualClock>) {
    let clock = Arc::new(ManualClock::new(T0));
    let mut config = config();
    adjust(&mut config);
    (in_process(config, clock.clone()).unwrap(), clock)
}

fn bus() -> (Bus, Arc<ManualClock>) {
    bus_with(|_| {})
}

fn hello(edge: &str) -> Hello {
    Hello { edge: edge.to_string(), protocol_version: PROTOCOL_VERSION, config_hash: "h1".to_string() }
}

fn connect(bus: &Bus, edge: &str) -> EdgeSession {
    bus.edges.connect(hello(edge)).unwrap()
}

fn sample(tag: &str, ts: i64, value: f64) -> DataMessage {
    DataMessage::Sample(SampleMessage {
        tag: tag.to_string(),
        value: Some(Value::Number(value)),
        quality: Quality::Good,
        ts,
        clock_suspect: false,
    })
}

fn command(id: &str, path: &str, issued_at: i64) -> Command {
    Command {
        id: id.to_string(),
        command: path.to_string(),
        value: Value::Number(40.0),
        issued_at,
        ttl: 10_000,
        config_hash: "h1".to_string(),
        issuer: Issuer { identity: "operator@plant".to_string(), role: "operator".to_string() },
    }
}

fn ts_of(message: &DataMessage) -> i64 {
    match message {
        DataMessage::Sample(s) => s.ts,
        DataMessage::Alarm(a) => a.ts,
        DataMessage::Gap(g) => g.from,
    }
}

#[test]
fn req_trn_008_a_message_is_acknowledged_only_once_the_server_accepts_it() {
    let (mut bus, _) = bus();
    let mut edge = connect(&bus, "edge-01");
    let seq = edge.data.try_send(Lane::Live, sample("zone_1.air_temperature", T0, 21.5)).unwrap();
    assert_eq!(edge.data.try_ack(), None, "sent is not acknowledged");
    let delivery = bus.data.try_recv().unwrap();
    assert_eq!(edge.data.try_ack(), None, "handed to the server is not acknowledged");
    assert_eq!(delivery.seq, seq);
    delivery.ack();
    assert_eq!(edge.data.try_ack(), Some(seq));
    assert_eq!(edge.data.try_ack(), None);
}

#[test]
fn req_trn_003_008_an_unacknowledged_message_is_resent_in_a_later_session_and_deduplicates_by_identity() {
    let (mut bus, _) = bus();
    let mut first = connect(&bus, "edge-01");
    let a = sample("zone_1.air_temperature", T0, 21.5);
    let b = sample("zone_1.air_temperature", T0 + 1000, 21.7);
    let seq_a = first.data.try_send(Lane::Live, a.clone()).unwrap();
    first.data.try_send(Lane::Live, b.clone()).unwrap();
    let mut stored = HashSet::new();
    let da = bus.data.try_recv().unwrap();
    stored.insert(da.message.identity());
    da.ack();
    let db = bus.data.try_recv().unwrap();
    stored.insert(db.message.identity());
    assert_eq!(first.data.try_ack(), Some(seq_a));
    assert_eq!(first.data.try_ack(), None);
    let unacked = vec![b.clone()];
    drop(first);
    db.ack();

    let second = connect(&bus, "edge-01");
    for message in unacked {
        second.data.try_send(Lane::Replay, message).unwrap();
    }
    let again = bus.data.try_recv().unwrap();
    assert_eq!(again.message, b);
    assert_eq!(again.message.identity(), db.message.identity());
    assert!(!stored.insert(again.message.identity()), "the resent message is the same message");
    assert_eq!(stored.len(), 2);
}

#[test]
fn req_trn_004_late_and_interleaved_messages_are_all_delivered() {
    let (mut bus, _) = bus();
    let one = connect(&bus, "edge-01");
    let three = connect(&bus, "edge-02");
    let sent = vec![
        (Lane::Live, sample("zone_1.air_temperature", T0 + 2000, 22.0)),
        (Lane::Live, sample("zone_2.humidity", T0 + 1000, 60.0)),
        (Lane::Live, sample("zone_1.air_temperature", T0 - 86_400_000, 18.0)),
        (Lane::Replay, sample("zone_1.air_temperature", T0 - 3_600_000, 19.0)),
        (
            Lane::Live,
            DataMessage::Alarm(AlarmEvent {
                tag: "zone_1.air_temperature".to_string(),
                alarm: "high".to_string(),
                transition: AlarmTransition::Active,
                ts: T0 - 10,
            }),
        ),
    ];
    for (lane, message) in &sent {
        one.data.try_send(*lane, message.clone()).unwrap();
    }
    three.data.try_send(Lane::Live, sample("zone_3.air_temperature", T0 - 5, 20.0)).unwrap();
    let mut received = Vec::new();
    while let Some(d) = bus.data.try_recv() {
        received.push(d.message);
    }
    assert_eq!(received.len(), sent.len() + 1);
    for (_, message) in &sent {
        assert!(received.contains(message), "{message:?} was not delivered");
    }
}

#[test]
fn req_trn_005_a_full_replay_lane_never_blocks_live_and_live_is_received_first() {
    let (mut bus, _) = bus_with(|c| c.replay_capacity = 3);
    let edge = connect(&bus, "edge-01");
    for i in 0..3 {
        edge.data.try_send(Lane::Replay, sample("zone_1.air_temperature", T0 - 1000 + i, 20.0)).unwrap();
    }
    let overflow = sample("zone_1.air_temperature", T0 - 990, 20.0);
    assert_eq!(edge.data.try_send(Lane::Replay, overflow.clone()), Err(SendError::Full(overflow)));
    let live = sample("zone_1.air_temperature", T0, 25.0);
    edge.data.try_send(Lane::Live, live.clone()).unwrap();
    let first = bus.data.try_recv().unwrap();
    assert_eq!((first.lane, first.message), (Lane::Live, live));
    let rest: Vec<i64> = std::iter::from_fn(|| bus.data.try_recv()).map(|d| ts_of(&d.message)).collect();
    assert_eq!(rest, vec![T0 - 1000, T0 - 999, T0 - 998]);
}

#[test]
fn req_trn_009_one_lane_of_one_session_arrives_in_send_order() {
    let (mut bus, _) = bus();
    let edge = connect(&bus, "edge-01");
    let other = connect(&bus, "edge-02");
    let tags = ["zone_1.a", "zone_2.b", "zone_1.c"];
    for i in 0..300 {
        let lane = if i % 3 == 0 { Lane::Replay } else { Lane::Live };
        edge.data.try_send(lane, sample(tags[usize::try_from(i % 3).unwrap()], T0 + i, 1.0)).unwrap();
        other.data.try_send(Lane::Live, sample("zone_3.d", T0 - i, 1.0)).unwrap();
    }
    let mut last = std::collections::HashMap::new();
    let mut count = 0;
    while let Some(d) = bus.data.try_recv() {
        let previous = last.insert((d.edge.clone(), d.lane), d.seq);
        assert!(previous.is_none_or(|p| p < d.seq), "{} {:?} went backwards", d.edge, d.lane);
        count += 1;
    }
    assert_eq!(count, 600);
}

#[test]
fn req_trn_006_an_unsupported_protocol_version_fails_the_session_with_a_diagnostic() {
    let (bus, _) = bus();
    for offered in [PROTOCOL_VERSION + 1, PROTOCOL_VERSION - 1] {
        let error = bus.edges.connect(Hello { protocol_version: offered, ..hello("edge-01") }).err().unwrap();
        assert!(matches!(error, SessionError::UnsupportedVersion { .. }), "{error:?}");
        let diagnostic = error.to_string();
        assert!(diagnostic.contains("edge-01") && diagnostic.contains(&offered.to_string()), "{diagnostic}");
        assert_eq!(bus.sessions.status("edge-01"), SessionStatus::Refused(diagnostic));
    }
    let _live = connect(&bus, "edge-01");
    assert!(bus.edges.connect(Hello { protocol_version: PROTOCOL_VERSION + 1, ..hello("edge-01") }).is_err());
    assert_eq!(bus.sessions.status("edge-01"), SessionStatus::Live { protocol_version: PROTOCOL_VERSION, config_matches: true });
}

#[test]
fn req_trn_007_a_server_accepts_its_current_and_its_previous_protocol_version() {
    let (upgraded, _) = bus_with(|c| c.protocol_version = 2);
    let old = upgraded.edges.connect(Hello { protocol_version: 1, ..hello("edge-01") }).unwrap();
    assert_eq!(old.welcome.protocol_version, 1);
    assert_eq!(upgraded.sessions.status("edge-01"), SessionStatus::Live { protocol_version: 1, config_matches: true });
    let new = upgraded.edges.connect(Hello { protocol_version: 2, ..hello("edge-02") }).unwrap();
    assert_eq!(new.welcome.protocol_version, 2);
    assert!(upgraded.edges.connect(Hello { protocol_version: 3, ..hello("edge-02") }).is_err());

    let (current, _) = bus();
    let session = current.edges.connect(hello("edge-01")).unwrap();
    assert_eq!(session.welcome.protocol_version, PROTOCOL_VERSION);
    assert_eq!(session.welcome.site, "greenhouse");
    assert_eq!(session.welcome.config_hash, "h1");
}

#[test]
fn req_trn_010_a_hello_from_an_unknown_edge_fails_with_a_diagnostic_naming_it() {
    let (bus, _) = bus();
    let error = bus.edges.connect(hello("edge-99")).err().unwrap();
    assert_eq!(error, SessionError::UnknownEdge { edge: "edge-99".to_string() });
    assert!(error.to_string().contains("edge-99"));
    assert_eq!(bus.sessions.status("edge-99"), SessionStatus::Refused(error.to_string()));
}

#[test]
fn req_trn_011_data_outside_owned_areas_is_refused_and_commands_reach_only_the_owner() {
    let (mut bus, _) = bus();
    let mut one = connect(&bus, "edge-01");
    let mut three = connect(&bus, "edge-02");
    let foreign = sample("zone_3.air_temperature", T0, 20.0);
    assert_eq!(one.data.try_send(Lane::Live, foreign.clone()), Err(SendError::NotOwned(foreign)));
    let impostor = sample("_iron.edge-02.connections.plc.online", T0, 1.0);
    assert_eq!(one.data.try_send(Lane::Live, impostor.clone()), Err(SendError::NotOwned(impostor)));
    one.data.try_send(Lane::Live, sample("_iron.edge-01.connections.plc.online", T0, 1.0)).unwrap();
    assert_eq!(bus.data.try_recv().unwrap().edge, "edge-01");
    assert!(bus.data.try_recv().is_none());

    bus.commands.send(command("c-1", "zone_3.vent_setpoint", T0)).unwrap();
    assert_eq!(one.commands.try_recv(), None);
    assert_eq!(three.commands.try_recv().unwrap().id, "c-1");
}

#[test]
fn req_cmd_004_a_command_is_delivered_at_most_once_and_its_results_return() {
    let (mut bus, _) = bus();
    let mut edge = connect(&bus, "edge-01");
    let sent = command("c-0008", "zone_1.vent_setpoint", T0);
    bus.commands.send(sent.clone()).unwrap();
    assert_eq!(edge.commands.try_recv(), Some(sent));
    assert_eq!(edge.commands.try_recv(), None);
    let delivered = CommandResult { id: "c-0008".to_string(), state: CommandState::Delivered, observed: None, reason: None, ts: T0 };
    let executed = CommandResult { state: CommandState::Executed, observed: Some(Value::Number(40.0)), ..delivered.clone() };
    edge.commands.send_result(delivered.clone()).unwrap();
    edge.commands.send_result(executed.clone()).unwrap();
    assert_eq!(bus.commands.try_result(), Some(delivered));
    assert_eq!(bus.commands.try_result(), Some(executed));
    assert_eq!(bus.commands.try_result(), None);
    drop(edge);
    let mut again = connect(&bus, "edge-01");
    assert_eq!(again.commands.try_recv(), None, "nothing is retried to a new session");
}

#[test]
fn req_trn_012_a_command_not_received_before_its_session_ends_is_never_delivered_later() {
    let (bus, _) = bus();
    let edge = connect(&bus, "edge-01");
    bus.commands.send(command("c-1", "zone_1.vent_setpoint", T0)).unwrap();
    drop(edge);
    let mut next = connect(&bus, "edge-01");
    assert_eq!(next.commands.try_recv(), None);

    bus.commands.send(command("c-2", "zone_1.vent_setpoint", T0)).unwrap();
    let mut newest = connect(&bus, "edge-01");
    assert_eq!(next.commands.try_recv(), None, "a new hello ends the previous session");
    assert_eq!(newest.commands.try_recv(), None);
    let stale = sample("zone_1.air_temperature", T0, 1.0);
    assert_eq!(next.data.try_send(Lane::Live, stale.clone()), Err(SendError::SessionEnded(stale)));
    bus.commands.send(command("c-3", "zone_1.vent_setpoint", T0)).unwrap();
    assert_eq!(newest.commands.try_recv().unwrap().id, "c-3");
}

#[test]
fn req_trn_013_an_undeliverable_command_fails_at_once_with_its_reason() {
    let (mut bus, _) = bus_with(|c| c.command_capacity = 2);
    let reason = |bus: &Bus, c: Command| bus.commands.send(c).unwrap_err();

    let no_owner = reason(&bus, command("c-1", "zone_9.vent_setpoint", T0));
    assert_eq!(no_owner.reason, UndeliveredReason::NoOwner);
    let r = no_owner.result(T0);
    assert_eq!((r.id.as_str(), r.state, r.reason.as_deref()), ("c-1", CommandState::Rejected, Some("no_owner")));

    let offline = reason(&bus, command("c-2", "zone_1.vent_setpoint", T0));
    assert_eq!(offline.reason, UndeliveredReason::EdgeOffline);
    assert_eq!(offline.result(T0).state, CommandState::Expired);
    assert_eq!(offline.command.id, "c-2");

    let mut edge = connect(&bus, "edge-01");
    let late = reason(&bus, command("c-3", "zone_1.vent_setpoint", T0 - 10_001));
    assert_eq!((late.reason, late.result(T0).state), (UndeliveredReason::Ttl, CommandState::Expired));
    bus.commands.send(command("c-4", "zone_1.vent_setpoint", T0 - 10_000)).unwrap();
    bus.commands.send(command("c-5", "zone_1.vent_setpoint", T0)).unwrap();
    let busy = reason(&bus, command("c-6", "zone_1.vent_setpoint", T0));
    assert_eq!((busy.reason, busy.result(T0).state), (UndeliveredReason::EdgeBusy, CommandState::Expired));
    assert_eq!(edge.commands.try_recv().unwrap().id, "c-4");
    assert_eq!(edge.commands.try_recv().unwrap().id, "c-5");
    assert_eq!(edge.commands.try_recv(), None);

    let mut mismatched = bus.edges.connect(Hello { config_hash: "h2".to_string(), ..hello("edge-02") }).unwrap();
    assert_eq!(bus.sessions.status("edge-02"), SessionStatus::Live { protocol_version: PROTOCOL_VERSION, config_matches: false });
    let refused = reason(&bus, command("c-7", "zone_3.vent_setpoint", T0));
    assert_eq!((refused.reason, refused.result(T0).state), (UndeliveredReason::ConfigMismatch, CommandState::Rejected));
    assert_eq!(mismatched.commands.try_recv(), None);
    mismatched.data.try_send(Lane::Live, sample("zone_3.air_temperature", T0, 20.0)).unwrap();
    assert_eq!(bus.data.try_recv().unwrap().edge, "edge-02", "a config mismatch does not stop data");
}

#[test]
fn req_trn_014_a_session_without_a_heartbeat_for_three_intervals_is_dead() {
    let (bus, clock) = bus();
    let mut edge = connect(&bus, "edge-01");
    clock.advance(6_000);
    assert!(matches!(bus.sessions.status("edge-01"), SessionStatus::Live { .. }), "three intervals exactly is not yet dead");
    edge.heartbeat.beat().unwrap();
    clock.advance(6_000);
    bus.commands.send(command("c-1", "zone_1.vent_setpoint", clock_now(&clock))).unwrap();
    clock.advance(1);
    assert_eq!(bus.sessions.status("edge-01"), SessionStatus::Offline);
    let undelivered = bus.commands.send(command("c-2", "zone_1.vent_setpoint", clock_now(&clock))).unwrap_err();
    assert_eq!(undelivered.reason, UndeliveredReason::EdgeOffline);
    assert_eq!(edge.commands.try_recv(), None, "a command sent before the session died is not handed over after");
    let late = sample("zone_1.air_temperature", T0, 1.0);
    assert_eq!(edge.data.try_send(Lane::Live, late.clone()), Err(SendError::SessionEnded(late)));
    assert_eq!(edge.heartbeat.beat(), Err(SessionError::Ended { edge: "edge-01".to_string() }));
    let result = CommandResult { id: "c-1".to_string(), state: CommandState::Delivered, observed: None, reason: None, ts: T0 };
    assert!(edge.commands.send_result(result).is_err());
    let fresh = connect(&bus, "edge-01");
    assert!(fresh.heartbeat.beat().is_ok());
}

fn clock_now(clock: &ManualClock) -> i64 {
    iron_transport::Clock::now_ms(clock)
}

#[test]
fn in_process_heartbeat_measures_a_zero_clock_offset() {
    let (bus, _) = bus();
    let edge = connect(&bus, "edge-01");
    assert_eq!(edge.commands.clock_offset_ms(), None);
    assert_eq!(edge.heartbeat.beat(), Ok(0));
    assert_eq!(edge.commands.clock_offset_ms(), Some(0));
}

#[test]
fn a_bus_refuses_an_area_owned_by_two_edges() {
    let mut config = config();
    config.ownership.push(("edge-03".to_string(), vec!["zone_1".to_string()]));
    let error = in_process(config, Arc::new(ManualClock::new(T0))).err().unwrap();
    assert_eq!(
        error,
        ConfigError::AreaOwnedTwice { area: "zone_1".to_string(), first: "edge-01".to_string(), second: "edge-03".to_string() }
    );
}

#[tokio::test]
async fn async_handles_wake_on_live_before_replay_and_on_commands() {
    let (bus, _) = bus();
    let Bus { mut data, commands, edges, .. } = bus;
    let mut edge = edges.connect(hello("edge-01")).unwrap();
    let sender = tokio::spawn(async move {
        edge.data.send(Lane::Replay, sample("zone_1.a", T0 - 1, 1.0)).await.unwrap();
        edge.data.send(Lane::Live, sample("zone_1.a", T0, 2.0)).await.unwrap();
        let received = edge.commands.recv().await.unwrap();
        assert_eq!(edge.data.next_ack().await, Some(1));
        received.id
    });
    let first = data.recv().await.unwrap();
    let second = data.recv().await.unwrap();
    let mut lanes = [first.lane, second.lane];
    lanes.sort_by_key(|l| *l == Lane::Replay);
    assert_eq!(lanes, [Lane::Live, Lane::Replay]);
    let replayed = if first.lane == Lane::Replay { first } else { second };
    replayed.ack();
    commands.send(command("c-1", "zone_1.vent_setpoint", T0)).unwrap();
    assert_eq!(sender.await.unwrap(), "c-1");
}
