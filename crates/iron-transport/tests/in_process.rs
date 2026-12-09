use iron_domain::path::{AreaName, CommandPath, EdgeId, TagPath};
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::Ownership;
use iron_domain::{Quality, Value};
use iron_transport::{
    in_process, AlarmEvent, AlarmTransition, Bus, Command, CommandResult, CommandState, Config, ConfigError, DataMessage, EdgeData,
    EdgeSession, Heartbeat, Hello, Issuer, Lane, ManualClock, ResultError, SampleMessage, SendError, SessionError, SessionStatus,
    UndeliveredReason, PROTOCOL_VERSION,
};
use std::collections::HashSet;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

const T0: i64 = 1_750_000_000_000;

fn at(ms: i64) -> Timestamp {
    Timestamp::from_epoch_ms(ms)
}

fn ms(n: i64) -> Millis {
    Millis::from_ms(n)
}

fn edge_id(id: &str) -> EdgeId {
    EdgeId::parse(id).unwrap()
}

fn own(id: &str, areas: &[&str]) -> Ownership {
    Ownership { edge: edge_id(id), areas: areas.iter().map(|a| AreaName::parse(a).unwrap()).collect() }
}

fn config() -> Config {
    Config::new("greenhouse", "h1", vec![own("edge_01", &["zone_1", "zone_2"]), own("edge_02", &["zone_3"])])
}

fn bus_with(adjust: impl FnOnce(&mut Config)) -> (Bus, Arc<ManualClock>) {
    let clock = Arc::new(ManualClock::new(at(T0)));
    let mut config = config();
    adjust(&mut config);
    (in_process(config, clock.clone()).unwrap(), clock)
}

fn bus() -> (Bus, Arc<ManualClock>) {
    bus_with(|_| {})
}

fn hello(edge: &str) -> Hello {
    Hello { edge: EdgeId::parse(edge).unwrap(), protocol_version: PROTOCOL_VERSION, config_hash: "h1".to_string() }
}

fn connect(bus: &Bus, edge: &str) -> EdgeSession {
    bus.edges.connect(hello(edge)).unwrap()
}

fn sample(tag: &str, ts: i64, value: f64) -> DataMessage {
    DataMessage::Sample(SampleMessage {
        tag: TagPath::parse(tag).unwrap(),
        value: Some(Value::Number(value)),
        quality: Quality::Good,
        ts: at(ts),
        clock_suspect: false,
    })
}

fn command(id: &str, path: &str, issued_at: i64) -> Command {
    Command {
        id: id.to_string(),
        command: CommandPath::parse(path).unwrap(),
        value: Value::Number(40.0),
        issued_at: at(issued_at),
        ttl: ms(10_000),
        config_hash: "h1".to_string(),
        issuer: Issuer { identity: "operator@plant".to_string(), role: "operator".to_string() },
        awaits_feedback: false,
    }
}

fn ts_of(message: &DataMessage) -> i64 {
    match message {
        DataMessage::Sample(s) => s.ts.epoch_ms(),
        DataMessage::Alarm(a) => a.ts.epoch_ms(),
        DataMessage::Gap(g) => g.from.epoch_ms(),
    }
}

#[test]
fn req_trn_008_a_message_is_acknowledged_only_once_the_server_accepts_it() {
    let (mut bus, _) = bus();
    let mut edge = connect(&bus, "edge_01");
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
    let mut first = connect(&bus, "edge_01");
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

    let second = connect(&bus, "edge_01");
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
    let one = connect(&bus, "edge_01");
    let three = connect(&bus, "edge_02");
    let sent = vec![
        (Lane::Live, sample("zone_1.air_temperature", T0 + 2000, 22.0)),
        (Lane::Live, sample("zone_2.humidity", T0 + 1000, 60.0)),
        (Lane::Live, sample("zone_1.air_temperature", T0 - 86_400_000, 18.0)),
        (Lane::Replay, sample("zone_1.air_temperature", T0 - 3_600_000, 19.0)),
        (
            Lane::Live,
            DataMessage::Alarm(AlarmEvent {
                tag: TagPath::parse("zone_1.air_temperature").unwrap(),
                alarm: "high".to_string(),
                transition: AlarmTransition::Active,
                ts: at(T0 - 10),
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
    let edge = connect(&bus, "edge_01");
    for i in 0..3 {
        edge.data.try_send(Lane::Replay, sample("zone_1.air_temperature", T0 - 1000 + i, 20.0)).unwrap();
    }
    let overflow = sample("zone_1.air_temperature", T0 - 990, 20.0);
    assert_eq!(edge.data.try_send(Lane::Replay, overflow.clone()), Err(SendError::Full(overflow)));
    let live = sample("zone_1.air_temperature", T0, 25.0);
    assert_eq!(edge.data.try_send(Lane::Live, live.clone()), Ok(4), "a refused send does not use up a sequence number");
    let first = bus.data.try_recv().unwrap();
    assert_eq!((first.lane, first.message), (Lane::Live, live));
    let rest: Vec<i64> = std::iter::from_fn(|| bus.data.try_recv()).map(|d| ts_of(&d.message)).collect();
    assert_eq!(rest, vec![T0 - 1000, T0 - 999, T0 - 998]);
}

#[test]
fn req_trn_009_one_lane_of_one_session_arrives_in_send_order() {
    let (mut bus, _) = bus();
    let edge = connect(&bus, "edge_01");
    let other = connect(&bus, "edge_02");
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
    for offered in [PROTOCOL_VERSION + 1, 0] {
        let error = bus.edges.connect(Hello { protocol_version: offered, ..hello("edge_01") }).err().unwrap();
        assert!(matches!(error, SessionError::UnsupportedVersion { .. }), "{error:?}");
        let diagnostic = error.to_string();
        assert!(diagnostic.contains("edge_01") && diagnostic.contains(&offered.to_string()), "{diagnostic}");
        assert_eq!(bus.sessions.status(&edge_id("edge_01")), SessionStatus::Refused(diagnostic));
    }
    let _live = connect(&bus, "edge_01");
    assert!(bus.edges.connect(Hello { protocol_version: PROTOCOL_VERSION + 1, ..hello("edge_01") }).is_err());
    assert_eq!(
        bus.sessions.status(&edge_id("edge_01")),
        SessionStatus::Live { protocol_version: PROTOCOL_VERSION, config_matches: true, accepts_commands: true }
    );
}

#[test]
fn req_trn_007_a_server_accepts_its_current_and_its_previous_protocol_version() {
    let (upgraded, _) = bus_with(|c| c.protocol_version = 2);
    let old = upgraded.edges.connect(Hello { protocol_version: 1, ..hello("edge_01") }).unwrap();
    assert_eq!(old.welcome.protocol_version, 1);
    assert_eq!(
        upgraded.sessions.status(&edge_id("edge_01")),
        SessionStatus::Live { protocol_version: 1, config_matches: true, accepts_commands: true }
    );
    let new = upgraded.edges.connect(Hello { protocol_version: 2, ..hello("edge_02") }).unwrap();
    assert_eq!(new.welcome.protocol_version, 2);
    assert!(upgraded.edges.connect(Hello { protocol_version: 3, ..hello("edge_02") }).is_err());

    let (current, _) = bus();
    let session = current.edges.connect(hello("edge_01")).unwrap();
    assert_eq!(session.welcome.protocol_version, PROTOCOL_VERSION);
    assert_eq!(session.welcome.site, "greenhouse");
    assert_eq!(session.welcome.config_hash, "h1");
}

#[test]
fn req_trn_010_a_hello_from_an_unknown_edge_fails_with_a_diagnostic_naming_it() {
    let (bus, _) = bus();
    let error = bus.edges.connect(hello("edge_99")).err().unwrap();
    assert_eq!(error, SessionError::UnknownEdge { edge: edge_id("edge_99") });
    assert!(error.to_string().contains("edge_99"));
    assert_eq!(bus.sessions.status(&edge_id("edge_99")), SessionStatus::Unknown, "no record is kept per unknown id");
    for i in 0..100 {
        assert!(bus.edges.connect(hello(&format!("invented_{i}"))).is_err());
    }
    assert_eq!(bus.sessions.unknown_hellos(), 101);
}

#[test]
fn req_trn_011_data_outside_owned_areas_is_refused_and_commands_reach_only_the_owner() {
    let (mut bus, _) = bus();
    let mut one = connect(&bus, "edge_01");
    let mut three = connect(&bus, "edge_02");
    let foreign = sample("zone_3.air_temperature", T0, 20.0);
    assert_eq!(one.data.try_send(Lane::Live, foreign.clone()), Err(SendError::NotOwned(foreign)));
    let impostor = sample("_iron.edge_02.connections.plc.online", T0, 1.0);
    assert_eq!(one.data.try_send(Lane::Live, impostor.clone()), Err(SendError::NotOwned(impostor)));
    one.data.try_send(Lane::Live, sample("_iron.edge_01.connections.plc.online", T0, 1.0)).unwrap();
    assert_eq!(bus.data.try_recv().unwrap().edge, "edge_01");
    assert!(bus.data.try_recv().is_none());

    bus.commands.send(command("c-1", "zone_3.vent_setpoint", T0)).unwrap();
    assert_eq!(one.commands.try_recv(), None);
    assert_eq!(three.commands.try_recv().unwrap().id, "c-1");
}

#[test]
fn req_cmd_004_a_command_is_delivered_at_most_once_and_its_results_return() {
    let (mut bus, _) = bus();
    let mut edge = connect(&bus, "edge_01");
    let sent = command("c-0008", "zone_1.vent_setpoint", T0);
    bus.commands.send(sent.clone()).unwrap();
    assert_eq!(edge.commands.try_recv(), Some(sent));
    assert_eq!(edge.commands.try_recv(), None);
    let delivered = CommandResult { id: "c-0008".to_string(), state: CommandState::Delivered, observed: None, reason: None, ts: at(T0) };
    let executed = CommandResult { state: CommandState::Executed, observed: Some(Value::Number(40.0)), ..delivered.clone() };
    edge.commands.send_result(delivered.clone()).unwrap();
    edge.commands.send_result(executed.clone()).unwrap();
    assert_eq!(bus.commands.try_result(), Some(delivered));
    assert_eq!(bus.commands.try_result(), Some(executed));
    assert_eq!(bus.commands.try_result(), None);
    drop(edge);
    let mut again = connect(&bus, "edge_01");
    assert_eq!(again.commands.try_recv(), None, "nothing is retried to a new session");
}

#[test]
fn req_trn_012_a_command_not_received_before_its_session_ends_is_never_delivered_later() {
    let (bus, _) = bus();
    let edge = connect(&bus, "edge_01");
    bus.commands.send(command("c-1", "zone_1.vent_setpoint", T0)).unwrap();
    drop(edge);
    let mut next = connect(&bus, "edge_01");
    assert_eq!(next.commands.try_recv(), None);

    bus.commands.send(command("c-2", "zone_1.vent_setpoint", T0)).unwrap();
    let mut newest = connect(&bus, "edge_01");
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
    let r = no_owner.result(at(T0));
    assert_eq!((r.id.as_str(), r.state, r.reason.as_deref()), ("c-1", CommandState::Rejected, Some("no_owner")));

    let offline = reason(&bus, command("c-2", "zone_1.vent_setpoint", T0));
    assert_eq!(offline.reason, UndeliveredReason::EdgeOffline);
    assert_eq!(offline.result(at(T0)).state, CommandState::Expired);
    assert_eq!(offline.command.id, "c-2");

    let mut edge = connect(&bus, "edge_01");
    let late = reason(&bus, command("c-3", "zone_1.vent_setpoint", T0 - 10_001));
    assert_eq!((late.reason, late.result(at(T0)).state), (UndeliveredReason::Ttl, CommandState::Expired));
    bus.commands.send(command("c-4", "zone_1.vent_setpoint", T0 - 10_000)).unwrap();
    bus.commands.send(command("c-5", "zone_1.vent_setpoint", T0)).unwrap();
    let busy = reason(&bus, command("c-6", "zone_1.vent_setpoint", T0));
    assert_eq!((busy.reason, busy.result(at(T0)).state), (UndeliveredReason::EdgeBusy, CommandState::Expired));
    assert_eq!(edge.commands.try_recv().unwrap().id, "c-4");
    assert_eq!(edge.commands.try_recv().unwrap().id, "c-5");
    assert_eq!(edge.commands.try_recv(), None);

    let mut mismatched = bus.edges.connect(Hello { config_hash: "h2".to_string(), ..hello("edge_02") }).unwrap();
    assert_eq!(
        bus.sessions.status(&edge_id("edge_02")),
        SessionStatus::Live { protocol_version: PROTOCOL_VERSION, config_matches: false, accepts_commands: true }
    );
    let refused = reason(&bus, command("c-7", "zone_3.vent_setpoint", T0));
    assert_eq!((refused.reason, refused.result(at(T0)).state), (UndeliveredReason::ConfigMismatch, CommandState::Rejected));
    assert_eq!(mismatched.commands.try_recv(), None);
    mismatched.data.try_send(Lane::Live, sample("zone_3.air_temperature", T0, 20.0)).unwrap();
    assert_eq!(bus.data.try_recv().unwrap().edge, "edge_02", "a config mismatch does not stop data");
}

#[test]
fn req_trn_014_a_session_without_a_heartbeat_for_three_intervals_is_dead() {
    let (bus, clock) = bus();
    let mut edge = connect(&bus, "edge_01");
    clock.advance(ms(6_000));
    assert!(matches!(bus.sessions.status(&edge_id("edge_01")), SessionStatus::Live { .. }), "three intervals exactly is not yet dead");
    edge.heartbeat.beat().unwrap();
    clock.advance(ms(6_000));
    bus.commands.send(command("c-1", "zone_1.vent_setpoint", clock_now(&clock))).unwrap();
    clock.advance(ms(1));
    assert_eq!(bus.sessions.status(&edge_id("edge_01")), SessionStatus::Offline);
    let undelivered = bus.commands.send(command("c-2", "zone_1.vent_setpoint", clock_now(&clock))).unwrap_err();
    assert_eq!(undelivered.reason, UndeliveredReason::EdgeOffline);
    assert_eq!(edge.commands.try_recv(), None, "a command sent before the session died is not handed over after");
    let late = sample("zone_1.air_temperature", T0, 1.0);
    assert_eq!(edge.data.try_send(Lane::Live, late.clone()), Err(SendError::SessionEnded(late)));
    assert_eq!(edge.heartbeat.beat(), Err(SessionError::Ended { edge: edge_id("edge_01") }));
    let result = CommandResult { id: "c-1".to_string(), state: CommandState::Delivered, observed: None, reason: None, ts: at(T0) };
    assert!(edge.commands.send_result(result).is_err());
    let fresh = connect(&bus, "edge_01");
    assert!(fresh.heartbeat.beat().is_ok());
}

fn clock_now(clock: &ManualClock) -> i64 {
    iron_transport::Clock::now(clock).epoch_ms()
}

#[test]
fn req_trn_015_in_process_clock_offset_is_zero_from_the_hello() {
    let (bus, clock) = bus();
    let edge = connect(&bus, "edge_01");
    assert_eq!(edge.commands.clock_offset(), Some(ms(0)), "known before the first heartbeat");
    clock.advance(ms(1_234));
    assert_eq!(edge.heartbeat.beat(), Ok(ms(0)));
    assert_eq!(edge.commands.clock_offset(), Some(ms(0)));
}

#[test]
fn req_trn_018_a_bus_refuses_an_ownership_it_cannot_route_by() {
    let refused = |adjust: &dyn Fn(&mut Config)| {
        let mut config = config();
        adjust(&mut config);
        in_process(config, Arc::new(ManualClock::new(at(T0)))).err().unwrap()
    };
    assert_eq!(
        refused(&|c| c.ownership.push(own("edge_03", &["zone_1"]))),
        ConfigError::AreaOwnedTwice { area: AreaName::parse("zone_1").unwrap(), first: edge_id("edge_01"), second: edge_id("edge_03") }
    );
    assert_eq!(refused(&|c| c.ownership.push(own("edge_01", &["zone_4"]))), ConfigError::EdgeListedTwice { edge: edge_id("edge_01") });
    assert_eq!(refused(&|c| c.ownership.push(own("edge_03", &["_iron"]))), ConfigError::ReservedAreaOwned { edge: edge_id("edge_03") });
    assert!(EdgeId::parse("edge-03").is_err(), "an edge id that is not a path segment cannot be configured");
    assert_eq!(refused(&|c| c.heartbeat_interval = ms(0)), ConfigError::NonPositiveHeartbeatInterval { interval: ms(0) });
    assert_eq!(refused(&|c| c.heartbeat_interval = ms(-5)), ConfigError::NonPositiveHeartbeatInterval { interval: ms(-5) });
    assert_eq!(refused(&|c| c.outstanding_capacity = 0), ConfigError::ZeroCapacity);
}

#[test]
fn req_trn_014_a_command_sent_right_after_a_heartbeat_lapse_fails_without_any_other_check() {
    let (bus, clock) = bus();
    let _edge = connect(&bus, "edge_01");
    clock.advance(ms(6_001));
    let undelivered = bus.commands.send(command("c-1", "zone_1.vent_setpoint", clock_now(&clock))).unwrap_err();
    assert_eq!(undelivered.reason, UndeliveredReason::EdgeOffline);
}

fn expired(id: &str) -> (String, CommandState, Option<String>) {
    (id.to_string(), CommandState::Expired, Some("edge_offline".to_string()))
}

fn results(bus: &mut Bus) -> Vec<(String, CommandState, Option<String>)> {
    std::iter::from_fn(|| bus.commands.try_result()).map(|r| (r.id, r.state, r.reason)).collect()
}

#[test]
fn req_trn_016_a_command_discarded_with_its_session_gets_exactly_one_expired_result() {
    let (mut bus, _) = bus();
    let mut edge = connect(&bus, "edge_01");
    bus.commands.send(command("c-1", "zone_1.vent_setpoint", T0)).unwrap();
    bus.commands.send(command("c-2", "zone_1.vent_setpoint", T0)).unwrap();
    assert_eq!(edge.commands.try_recv().unwrap().id, "c-1");
    drop(edge);
    assert_eq!(results(&mut bus), vec![expired("c-2")], "only the command the edge never received expires");

    let mut old = connect(&bus, "edge_01");
    bus.commands.send(command("c-3", "zone_1.vent_setpoint", T0)).unwrap();
    let _new = connect(&bus, "edge_01");
    assert_eq!(results(&mut bus), vec![expired("c-3")], "a new hello ends the old session");
    assert_eq!(old.commands.try_recv(), None);
    drop(old);
    assert_eq!(results(&mut bus), vec![], "exactly one result, not another when the old handles drop");
}

#[test]
fn req_trn_016_a_heartbeat_lapse_is_reported_when_results_are_read() {
    let (mut bus, clock) = bus();
    let mut edge = connect(&bus, "edge_01");
    bus.commands.send(command("c-1", "zone_1.vent_setpoint", T0)).unwrap();
    clock.advance(ms(6_001));
    assert_eq!(results(&mut bus), vec![expired("c-1")]);
    assert_eq!(edge.commands.try_recv(), None);
    assert_eq!(results(&mut bus), vec![]);
}

fn result(id: &str, state: CommandState) -> CommandResult {
    CommandResult { id: id.to_string(), state, observed: None, reason: None, ts: at(T0) }
}

#[test]
fn req_trn_017_only_the_edge_given_a_command_may_report_its_result() {
    let (mut bus, _) = bus();
    let mut one = connect(&bus, "edge_01");
    let two = connect(&bus, "edge_02");
    bus.commands.send(Command { awaits_feedback: true, ..command("c-1", "zone_1.vent_setpoint", T0) }).unwrap();
    one.commands.try_recv().unwrap();
    let forged = result("c-1", CommandState::Executed);
    assert_eq!(two.commands.send_result(forged.clone()), Err(ResultError::NotOutstanding(forged)));
    let unknown = result("c-9", CommandState::Executed);
    assert_eq!(one.commands.send_result(unknown.clone()), Err(ResultError::NotOutstanding(unknown)));

    one.commands.send_result(result("c-1", CommandState::Delivered)).unwrap();
    one.commands.send_result(result("c-1", CommandState::Delivered)).unwrap();
    drop(one);
    let later = connect(&bus, "edge_01");
    later.commands.send_result(result("c-1", CommandState::Confirmed)).unwrap();
    let after_final = result("c-1", CommandState::Failed);
    assert_eq!(later.commands.send_result(after_final.clone()), Err(ResultError::NotOutstanding(after_final)));
    let states: Vec<CommandState> = std::iter::from_fn(|| bus.commands.try_result()).map(|r| r.state).collect();
    assert_eq!(states, vec![CommandState::Delivered, CommandState::Confirmed], "a repeated identity is dropped");
}

#[test]
fn req_trn_017_outstanding_commands_are_bounded_and_expire_after_retention() {
    let (bus, clock) = bus_with(|c| {
        c.outstanding_capacity = 2;
        c.result_retention = ms(60_000);
        c.heartbeat_interval = ms(100_000);
    });
    let mut edge = connect(&bus, "edge_01");
    bus.commands.send(command("c-1", "zone_1.vent_setpoint", T0)).unwrap();
    bus.commands.send(command("c-2", "zone_1.vent_setpoint", T0)).unwrap();
    edge.commands.try_recv().unwrap();
    edge.commands.try_recv().unwrap();
    let busy = bus.commands.send(command("c-3", "zone_1.vent_setpoint", T0)).unwrap_err();
    assert_eq!(busy.reason, UndeliveredReason::EdgeBusy);
    edge.commands.send_result(result("c-1", CommandState::Failed)).unwrap();
    bus.commands.send(command("c-4", "zone_1.vent_setpoint", T0)).unwrap();
    edge.commands.try_recv().unwrap();

    clock.advance(ms(60_001));
    let stale = result("c-2", CommandState::Executed);
    assert_eq!(edge.commands.send_result(stale.clone()), Err(ResultError::NotOutstanding(stale)));
    bus.commands.send(command("c-5", "zone_1.vent_setpoint", T0 + 60_001)).unwrap();
}

async fn within<T>(future: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(5), future).await.expect("timed out instead of failing")
}

#[tokio::test]
async fn req_trn_005_async_recv_takes_live_before_replay() {
    let (bus, _) = bus();
    let Bus { mut data, edges, .. } = bus;
    let edge = edges.connect(hello("edge_01")).unwrap();
    within(edge.data.send(Lane::Replay, sample("zone_1.a", T0 - 1, 1.0))).await.unwrap();
    within(edge.data.send(Lane::Live, sample("zone_1.a", T0, 2.0))).await.unwrap();
    assert_eq!(within(data.recv()).await.unwrap().lane, Lane::Live);
    assert_eq!(within(data.recv()).await.unwrap().lane, Lane::Replay);
}

#[tokio::test]
async fn req_trn_008_cmd_004_async_handles_wake_on_replay_commands_and_acks() {
    let (bus, _) = bus();
    let Bus { mut data, commands, edges, .. } = bus;
    let mut edge = edges.connect(hello("edge_01")).unwrap();
    let sender = tokio::spawn(async move {
        edge.data.send(Lane::Replay, sample("zone_1.a", T0 - 1, 1.0)).await.unwrap();
        let received = edge.commands.recv().await.unwrap();
        assert_eq!(edge.data.next_ack().await, Some(1));
        received.id
    });
    let replayed = within(data.recv()).await.unwrap();
    assert_eq!(replayed.lane, Lane::Replay);
    replayed.ack();
    commands.send(command("c-1", "zone_1.vent_setpoint", T0)).unwrap();
    assert_eq!(within(sender).await.unwrap(), "c-1");
}

#[tokio::test]
async fn req_trn_005_async_send_waits_for_replay_capacity_and_rechecks_the_session() {
    let (bus, clock) = bus_with(|c| c.replay_capacity = 1);
    let Bus { mut data, edges, .. } = bus;
    let edge = edges.connect(hello("edge_01")).unwrap();
    edge.data.try_send(Lane::Replay, sample("zone_1.a", T0 - 2, 1.0)).unwrap();
    let blocked = sample("zone_1.a", T0 - 1, 1.0);
    let waiting = edge.data.send(Lane::Replay, blocked.clone());
    tokio::pin!(waiting);
    assert!(futures_poll_once(waiting.as_mut()).await.is_none(), "waits while the lane is full");
    clock.advance(ms(6_001));
    assert_eq!(data.try_recv().unwrap().seq, 1);
    assert_eq!(within(waiting).await, Err(SendError::SessionEnded(blocked)));
}

async fn futures_poll_once<F: Future + Unpin>(mut future: F) -> Option<F::Output> {
    std::future::poll_fn(|cx| match std::pin::Pin::new(&mut future).poll(cx) {
        std::task::Poll::Ready(v) => std::task::Poll::Ready(Some(v)),
        std::task::Poll::Pending => std::task::Poll::Ready(None),
    })
    .await
}

#[test]
fn req_trn_016_a_result_for_a_command_not_yet_received_is_refused_so_only_one_final_state_exists() {
    let (mut bus, _) = bus();
    let edge = connect(&bus, "edge_01");
    bus.commands.send(command("c-1", "zone_1.vent_setpoint", T0)).unwrap();
    let early = result("c-1", CommandState::Failed);
    assert_eq!(edge.commands.send_result(early.clone()), Err(ResultError::NotOutstanding(early)));
    drop(edge);
    assert_eq!(results(&mut bus), vec![expired("c-1")]);
}

#[test]
fn req_trn_016_017_a_command_the_binding_expired_refuses_a_later_edge_result() {
    let (mut bus, _) = bus();
    let edge = connect(&bus, "edge_01");
    bus.commands.send(command("c-1", "zone_1.vent_setpoint", T0)).unwrap();
    drop(edge);
    assert_eq!(results(&mut bus), vec![expired("c-1")]);
    let later = connect(&bus, "edge_01");
    let late = result("c-1", CommandState::Executed);
    assert_eq!(later.commands.send_result(late.clone()), Err(ResultError::NotOutstanding(late)));
    assert_eq!(results(&mut bus), vec![]);
}

#[test]
fn req_trn_016_dropping_only_the_command_side_expires_its_inbox_and_refuses_later_commands() {
    let (mut bus, _) = bus();
    let EdgeSession { data, commands, heartbeat, .. } = connect(&bus, "edge_01");
    bus.commands.send(command("c-1", "zone_1.vent_setpoint", T0)).unwrap();
    bus.commands.send(command("c-2", "zone_1.vent_setpoint", T0)).unwrap();
    drop(commands);
    let executor_offline = |id: &str| (id.to_string(), CommandState::Expired, Some("executor_offline".to_string()));
    assert_eq!(results(&mut bus), vec![executor_offline("c-1"), executor_offline("c-2")]);
    heartbeat.beat().unwrap();
    assert_eq!(
        bus.sessions.status(&edge_id("edge_01")),
        SessionStatus::Live { protocol_version: PROTOCOL_VERSION, config_matches: true, accepts_commands: false }
    );
    let refused = bus.commands.send(command("c-3", "zone_1.vent_setpoint", T0)).unwrap_err();
    assert_eq!((refused.reason, refused.result(at(T0)).state), (UndeliveredReason::ExecutorOffline, CommandState::Expired));
    data.try_send(Lane::Live, sample("zone_1.air_temperature", T0, 20.0)).unwrap();
    assert_eq!(bus.data.try_recv().unwrap().edge, "edge_01", "data continues");
    drop((data, heartbeat));
    assert_eq!(results(&mut bus), vec![], "the session's end adds no second result");
}

#[test]
fn req_trn_016_receiving_and_ending_concurrently_yields_a_command_or_its_expiry_never_both() {
    for round in 0..500 {
        let (mut bus, _) = bus();
        let EdgeSession { data, mut commands, heartbeat, .. } = connect(&bus, "edge_01");
        bus.commands.send(command("c-1", "zone_1.vent_setpoint", T0)).unwrap();
        let receiver = std::thread::spawn(move || commands.try_recv().is_some());
        drop((data, heartbeat));
        let received = receiver.join().unwrap();
        let finals = results(&mut bus);
        assert_eq!(finals.len(), usize::from(!received), "round {round}: received {received}, results {finals:?}");
    }
}

#[test]
fn req_cmd_008_trn_017_executed_frees_the_slot_only_when_no_feedback_follows() {
    let (mut bus, _) = bus_with(|c| c.outstanding_capacity = 1);
    let mut edge = connect(&bus, "edge_01");
    bus.commands.send(command("c-1", "zone_1.vent_setpoint", T0)).unwrap();
    edge.commands.try_recv().unwrap();
    edge.commands.send_result(result("c-1", CommandState::Executed)).unwrap();
    bus.commands.send(Command { awaits_feedback: true, ..command("c-2", "zone_1.vent_setpoint", T0) }).unwrap();
    edge.commands.try_recv().unwrap();
    edge.commands.send_result(result("c-2", CommandState::Executed)).unwrap();
    let busy = bus.commands.send(command("c-3", "zone_1.vent_setpoint", T0)).unwrap_err();
    assert_eq!(busy.reason, UndeliveredReason::EdgeBusy, "c-2 still waits for its feedback");
    edge.commands.send_result(result("c-2", CommandState::Confirmed)).unwrap();
    bus.commands.send(command("c-4", "zone_1.vent_setpoint", T0)).unwrap();
    let states: Vec<CommandState> = std::iter::from_fn(|| bus.commands.try_result()).map(|r| r.state).collect();
    assert_eq!(states, vec![CommandState::Executed, CommandState::Executed, CommandState::Confirmed]);
}

#[test]
fn req_trn_017_retention_shorter_than_the_longest_command_window_is_refused() {
    let mut config = config();
    config.longest_command_window = ms(70_000);
    config.result_retention = ms(69_999);
    assert_eq!(
        in_process(config.clone(), Arc::new(ManualClock::new(at(T0)))).err(),
        Some(ConfigError::RetentionTooShort { retention: ms(69_999), window: ms(70_000) })
    );
    config.result_retention = ms(70_000);
    assert!(in_process(config, Arc::new(ManualClock::new(at(T0)))).is_ok());
}

#[test]
fn req_trn_017_stale_entries_are_purged_before_the_outstanding_bound_is_checked() {
    let (bus, clock) = bus_with(|c| {
        c.outstanding_capacity = 2;
        c.result_retention = ms(60_000);
        c.heartbeat_interval = ms(100_000);
    });
    let mut edge = connect(&bus, "edge_01");
    for id in ["c-1", "c-2"] {
        bus.commands.send(command(id, "zone_1.vent_setpoint", T0)).unwrap();
        edge.commands.try_recv().unwrap();
    }
    assert_eq!(bus.commands.send(command("c-3", "zone_1.vent_setpoint", T0)).unwrap_err().reason, UndeliveredReason::EdgeBusy);
    clock.advance(ms(60_001));
    bus.commands.send(command("c-4", "zone_1.vent_setpoint", T0 + 60_001)).unwrap();
    bus.commands.send(command("c-5", "zone_1.vent_setpoint", T0 + 60_001)).unwrap();
}

#[test]
fn req_cmd_008_a_confirmation_never_asked_for_is_refused() {
    let (mut bus, _) = bus();
    let mut edge = connect(&bus, "edge_01");
    bus.commands.send(command("c-1", "zone_1.vent_setpoint", T0)).unwrap();
    edge.commands.try_recv().unwrap();
    let confirmed = result("c-1", CommandState::Confirmed);
    assert_eq!(edge.commands.send_result(confirmed.clone()), Err(ResultError::StateNotAllowed(confirmed)));
    edge.commands.send_result(result("c-1", CommandState::Executed)).unwrap();
    let states: Vec<CommandState> = std::iter::from_fn(|| bus.commands.try_result()).map(|r| r.state).collect();
    assert_eq!(states, vec![CommandState::Executed]);
}

#[test]
fn req_trn_016_a_whole_session_ending_reports_edge_offline_in_any_drop_order() {
    for order in 0..6 {
        let (mut bus, _) = bus();
        let EdgeSession { data, heartbeat, commands, .. } = connect(&bus, "edge_01");
        bus.commands.send(command("c-1", "zone_1.vent_setpoint", T0)).unwrap();
        let (mut d, mut h, mut c) = (Some(data), Some(heartbeat), Some(commands));
        let sequence: [u8; 3] = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]][order];
        for handle in sequence {
            match handle {
                0 => drop(d.take()),
                1 => drop(h.take()),
                _ => drop(c.take()),
            }
        }
        assert_eq!(results(&mut bus), vec![expired("c-1")], "drop order {sequence:?}");
    }
}

#[test]
fn req_trn_016_a_held_heartbeat_keeps_the_session_live_so_a_closed_command_side_is_executor_offline() {
    let (mut bus, _) = bus();
    let EdgeSession { data, heartbeat, commands, .. } = connect(&bus, "edge_01");
    let held = heartbeat.clone();
    bus.commands.send(command("c-1", "zone_1.vent_setpoint", T0)).unwrap();
    drop((commands, data, heartbeat));
    assert_eq!(results(&mut bus), vec![("c-1".to_string(), CommandState::Expired, Some("executor_offline".to_string()))]);
    held.beat().unwrap();
    drop(held);
    assert_eq!(results(&mut bus), vec![]);
}

#[test]
fn req_trn_017_a_negative_command_window_is_refused() {
    let mut config = config();
    config.longest_command_window = ms(-1);
    assert_eq!(in_process(config, Arc::new(ManualClock::new(at(T0)))).err(), Some(ConfigError::NegativeCommandWindow { window: ms(-1) }));
}

fn settled_reason(touch: impl FnOnce(&EdgeData, &Heartbeat)) -> Vec<(String, CommandState, Option<String>)> {
    let (mut bus, _) = bus();
    let EdgeSession { data, heartbeat, commands, .. } = connect(&bus, "edge_01");
    bus.commands.send(command("c-1", "zone_1.vent_setpoint", T0)).unwrap();
    drop(commands);
    touch(&data, &heartbeat);
    drop((data, heartbeat));
    results(&mut bus)
}

#[test]
fn req_trn_016_a_heartbeat_after_the_command_side_closed_settles_it_as_executor_offline() {
    let executor_offline = vec![("c-1".to_string(), CommandState::Expired, Some("executor_offline".to_string()))];
    assert_eq!(settled_reason(|_, h| assert_eq!(h.beat(), Ok(ms(0)))), executor_offline);
    assert_eq!(settled_reason(|_, _| {}), vec![expired("c-1")], "untouched, the session's end decides");
}

#[test]
fn req_trn_016_a_data_send_after_the_command_side_closed_settles_it_as_executor_offline() {
    let executor_offline = vec![("c-1".to_string(), CommandState::Expired, Some("executor_offline".to_string()))];
    let sent = settled_reason(|d, _| {
        d.try_send(Lane::Live, sample("zone_1.air_temperature", T0, 20.0)).unwrap();
    });
    assert_eq!(sent, executor_offline);
}
