mod common;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use common::{areas, at, edge_id, ms, project, run_for, site, Options, Server, EDGE, T0};
use iron_domain::path::TagPath;
use iron_domain::sim::{seed, Generator};
use iron_domain::transport::Ownership;
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage};
use iron_domain::{Quality, TagType, Value};
use iron_testkit::modbus::device;
use iron_transport::{Lane, SessionStatus};

const N: fn(f64) -> Option<Value> = |n| Some(Value::Number(n));
const B: fn(bool) -> Option<Value> = |b| Some(Value::Bool(b));

fn fast_reconnect(config: &mut iron_edge::EdgeConfig) {
    config.reconnect_initial = Duration::from_millis(100);
    config.reconnect_cap = Duration::from_millis(400);
}

const SIM: &str = r#"
a:
  temp:
    source: sim://sine:20:180:60s
    type: float32
    unit: "°C"
    range: [0, 200]
  count:
    source: sim://walk:5:1
    type: int16
    unit: "1"
    range: [-100, 100]
    scan_rate: 500ms
  flag:
    source: sim://cycle:2s:false:true
    type: bool
"#;

#[tokio::test(start_paused = true)]
async fn req_drv_016_simulated_values_reach_the_server_as_good_samples() {
    let site = site(&project(&[("config/tags/a.yaml", SIM)]), Options::new(&["a"]));
    run_for(4_400).await;
    let sine = Generator::parse("sine:20:180:60s").unwrap();
    let want: Vec<_> = (0..5)
        .map(|k| (k * 1000, Some(TagType::Float32.hold(sine.value_at(ms(k * 1000), ms(1000), seed("a.temp")).unwrap())), Quality::Good))
        .collect();
    assert_eq!(site.server.samples("a.temp"), want);
    assert_eq!(
        site.server.samples("a.flag"),
        [(0, B(false), Quality::Good), (2000, B(true), Quality::Good), (4000, B(false), Quality::Good)]
    );
    let walk = Generator::parse("walk:5:1").unwrap();
    let mut last = None;
    let mut published = Vec::new();
    for k in 0..9u64 {
        let held = TagType::Int16.hold(walk.value_at(ms(i64::try_from(k).unwrap() * 500), ms(500), seed("a.count")).unwrap());
        if last != Some(held) {
            published.push((k as i64 * 500, Some(held), Quality::Good));
            last = Some(held);
        }
    }
    assert!(published.len() >= 3, "the walk moves");
    assert_eq!(site.server.samples("a.count"), published);
    assert!(site.server.received().iter().all(|r| r.lane == Lane::Live));
}

#[tokio::test(start_paused = true)]
async fn req_edg_004_a_stable_value_is_republished_at_the_heartbeat_interval() {
    let files =
        [("config/tags/a.yaml", "a:\n  still:\n    source: sim://step:5:5:1h\n    type: int16\n    unit: \"1\"\n    range: [0, 10]\n")];
    let mut options = Options::new(&["a"]);
    options.config = Box::new(|c| c.publish_heartbeat = ms(5_000));
    let site = site(&project(&files), options);
    run_for(14_500).await;
    let five = |t| (t, N(5.0), Quality::Good);
    assert_eq!(site.server.samples("a.still"), [five(0), five(5000), five(10000)]);
}

#[tokio::test(start_paused = true)]
async fn req_edg_012_samples_are_marked_until_the_clock_is_trusted() {
    let site = site(&project(&[("config/tags/a.yaml", SIM)]), Options::new(&["a"]));
    let trusted = "_iron.edge_01.clock.trusted";
    run_for(1_500).await;
    assert!(site.server.sample_messages().iter().all(|s| !s.clock_suspect), "an unknown trust marks nothing");
    assert!(site.server.samples(trusted).is_empty(), "and publishes no clock.trusted");
    site.clock.trust.set(Some(false));
    run_for(2_000).await;
    let untrusted: Vec<_> = site.server.sample_messages().into_iter().filter(|s| s.ts > at(T0 + 1_500)).collect();
    assert!(untrusted.len() > 5 && untrusted.iter().all(|s| s.clock_suspect), "{untrusted:?}");
    assert!(untrusted.iter().any(|s| s.tag.is_system()));
    site.clock.trust.set(Some(true));
    run_for(2_000).await;
    let trusted_since: Vec<_> = site.server.sample_messages().into_iter().filter(|s| s.ts > at(T0 + 3_600)).collect();
    assert!(!trusted_since.is_empty() && trusted_since.iter().all(|s| !s.clock_suspect), "{trusted_since:?}");
    let published: Vec<_> = site.server.samples(trusted).into_iter().map(|(_, value, _)| value).collect();
    assert_eq!(published, [B(false), B(true)]);
}

const DERIVED: &str = r#"
zone:
  a:
    source: sim://step:10:30:3s
    type: int16
    unit: "l"
    range: [0, 100]
  b:
    source: sim://step:10:10:1s
    type: int16
    unit: "l"
    range: [0, 100]
  sum:
    derived: "zone.a + zone.b"
    type: float64
    unit: "l"
    range: [0, 100]
    alarms:
      high: { limit: 35, priority: 1, message: "Sum high" }
"#;

#[tokio::test(start_paused = true)]
async fn req_edg_005_006_016_derived_tags_and_their_alarms_are_evaluated_at_the_edge() {
    let site = site(&project(&[("config/tags/zone.yaml", DERIVED)]), Options::new(&["zone"]));
    run_for(5_500).await;
    assert_eq!(site.server.samples("zone.sum"), [(0, N(20.0), Quality::Good), (3000, N(40.0), Quality::Good)]);
    let active = AlarmEvent {
        tag: TagPath::parse("zone.sum").unwrap(),
        alarm: "high".into(),
        transition: AlarmTransition::Active,
        ts: at(T0 + 3000),
    };
    assert_eq!(site.server.alarms(), std::slice::from_ref(&active));
    let alarm = site.server.received().into_iter().find(|r| r.message == DataMessage::Alarm(active.clone())).unwrap();
    assert_eq!(alarm.lane, Lane::Live);
    let sums: Vec<i64> = site.server.sample_messages().iter().filter(|s| s.tag == "zone.sum").map(|s| s.ts.epoch_ms()).collect();
    assert_eq!(sums.len(), BTreeSet::from_iter(sums.iter()).len(), "one evaluation per batch");
}

const TANK: &str = r#"
tank:
  level:
    source: modbus://plc_01/input/0
    type: int16
    unit: "%"
    range: [0, 100]
    deadband: 1
    scaling: { raw: [0, 27648], engineering: [0, 100] }
"#;

const PLC: &str = "plc_01:\n  host: 10.0.0.5\n  timeout: 100ms\n  retries: 0\n";

#[tokio::test(start_paused = true)]
async fn req_edg_001_002_013_024_modbus_values_carry_quality_and_pass_the_deadband() {
    let plc = device();
    plc.lock().unwrap().input[0] = 13824;
    let mut options = Options::new(&["tank"]);
    options.devices = vec![("plc_01".into(), plc.clone())];
    let site = site(&project(&[("config/tags/tank.yaml", TANK), ("config/connections.yaml", PLC)]), options);
    run_for(1_500).await;
    plc.lock().unwrap().input[0] = 13900;
    run_for(1_000).await;
    plc.lock().unwrap().input[0] = 14200;
    run_for(1_000).await;
    plc.lock().unwrap().hang = true;
    run_for(6_000).await;
    plc.lock().unwrap().hang = false;
    run_for(20_000).await;
    let seen: Vec<(Option<Value>, Quality)> = site.server.samples("tank.level").into_iter().map(|(_, v, q)| (v, q)).collect();
    let level = |raw: f64| N(raw / 27648.0 * 100.0);
    assert_eq!(
        seen,
        [
            (level(13824.0), Quality::Good),
            (level(14200.0), Quality::Good),
            (level(14200.0), Quality::Uncertain),
            (None, Quality::Bad),
            (level(14200.0), Quality::Good),
        ]
    );
    let online: Vec<Option<Value>> =
        site.server.samples("_iron.edge_01.connections.plc_01.online").into_iter().map(|(_, v, _)| v).collect();
    assert_eq!(online, [B(false), B(true), B(false), B(true)]);
    let overruns = site.server.samples("_iron.edge_01.connections.plc_01.overruns");
    assert_eq!(overruns.first().map(|(t, v, q)| (*t, *v, *q)), Some((0, N(0.0), Quality::Good)));
}

#[tokio::test(start_paused = true)]
async fn req_drv_011_a_derived_tag_of_a_fast_and_a_slow_device_keeps_its_history_in_order() {
    let (fast, slow) = (device(), device());
    slow.lock().unwrap().delay = std::time::Duration::from_millis(313);
    let input = |name: &str, alias: &str, scan_rate: &str| {
        format!("  {name}: {{ source: \"modbus://{alias}/holding/1\", type: int16, range: [0, 10000], scan_rate: {scan_rate} }}\n")
    };
    let sum = "  sum: { derived: \"tank.a + tank.b\", type: int16, range: [0, 20000] }\n";
    let tags = format!("tank:\n{}{}{sum}", input("a", "fast", "100ms"), input("b", "slow", "437ms"));
    let connections = "fast: { host: 10.0.0.1 }\nslow: { host: 10.0.0.2 }\n";
    let mut options = Options::new(&["tank"]);
    options.devices = vec![("fast".into(), fast.clone()), ("slow".into(), slow.clone())];
    let site = site(&project(&[("config/tags/tank.yaml", &tags), ("config/connections.yaml", connections)]), options);
    for n in 0..100 {
        fast.lock().unwrap().holding[1] = n;
        slow.lock().unwrap().holding[1] = 2 * n;
        run_for(100).await;
    }
    let sums: Vec<_> = site.server.sample_messages().into_iter().filter(|s| s.tag == "tank.sum").collect();
    let suspect = sums.iter().filter(|s| s.clock_suspect).count();
    assert!(sums.len() > 50, "{}", sums.len());
    assert_eq!(suspect, 0, "of {} samples", sums.len());
}

const WALK: &str = r#"
zone:
  level:
    source: sim://walk:0:1
    type: float64
    unit: "m"
    range: [-1000, 1000]
"#;

#[tokio::test(start_paused = true)]
async fn req_edg_008_020_024_a_lost_link_is_buffered_and_replayed_with_original_timestamps() {
    let mut options = Options::new(&["zone"]);
    options.config = Box::new(fast_reconnect);
    let site = site(&project(&[("config/tags/zone.yaml", WALK)]), options);
    run_for(3_500).await;
    site.switch.cut();
    run_for(5_000).await;
    site.switch.restore();
    run_for(3_000).await;
    let walk = Generator::parse("walk:0:1").unwrap();
    let want: Vec<_> =
        (0..12).map(|k| (k * 1000, Some(walk.value_at(ms(k * 1000), ms(1000), seed("zone.level")).unwrap()), Quality::Good)).collect();
    assert_eq!(site.server.samples("zone.level"), want);
    let lanes: Vec<(i64, Lane)> = site
        .server
        .received()
        .into_iter()
        .filter_map(|r| match r.message {
            DataMessage::Sample(s) if s.tag == "zone.level" => Some((s.ts.epoch_ms() - T0, r.lane)),
            _ => None,
        })
        .collect();
    for (ts, lane) in &lanes {
        let outage = (4000..=8000).contains(ts);
        assert_eq!(*lane, if outage { Lane::Replay } else { Lane::Live }, "sample at {ts}");
    }
    let link: Vec<(i64, Option<Value>)> = site.server.samples("_iron.edge_01.link.online").into_iter().map(|(t, v, _)| (t, v)).collect();
    assert_eq!(link.first(), Some(&(0, B(true))));
    assert!(link.iter().any(|(t, v)| *v == B(false) && (4000..=8500).contains(t)), "{link:?}");
    assert_eq!(link.last().map(|(_, v)| *v), Some(B(true)));
    assert!(site.server.gaps().is_empty());
}

const ALARMED: &str = r#"
zone:
  level:
    source: sim://walk:0:1
    type: float64
    unit: "m"
    range: [-1000, 1000]
  pressure:
    source: sim://step:10:90:6s
    type: float64
    unit: "bar"
    range: [0, 100]
    alarms:
      high: { limit: 50, priority: 1, message: "Pressure high" }
"#;

#[tokio::test(start_paused = true)]
async fn req_edg_022_023_024_an_overflow_while_offline_is_marked_by_a_gap_and_keeps_alarm_events() {
    let mut options = Options::new(&["zone"]);
    options.config = Box::new(|c| {
        fast_reconnect(c);
        c.buffer_capacity = 5;
    });
    let site = site(&project(&[("config/tags/zone.yaml", ALARMED)]), options);
    run_for(2_500).await;
    site.switch.cut();
    run_for(10_000).await;
    site.switch.restore();
    run_for(3_000).await;
    let gaps = site.server.gaps();
    assert_eq!(gaps.len(), 1, "{gaps:?}");
    let (lane, gap) = &gaps[0];
    assert_eq!(*lane, Lane::Replay);
    assert_eq!((gap.edge.as_str(), gap.areas.clone(), gap.alarm_events_lost), (EDGE, areas(&["zone".to_string()]), false));
    let levels = site.server.samples("zone.level");
    let missing: Vec<i64> = (0..15).map(|k| k * 1000).filter(|t| !levels.iter().any(|(ts, _, _)| ts == t)).collect();
    assert!(!missing.is_empty());
    assert!(missing.iter().all(|t| (gap.from.epoch_ms() - T0..=gap.to.epoch_ms() - T0).contains(t)), "{missing:?} outside {gap:?}");
    let first_replayed = site.server.received().into_iter().find(|r| r.lane == Lane::Replay).unwrap();
    assert!(matches!(first_replayed.message, DataMessage::Gap(_)), "the gap marker goes before the backlog");
    let active = AlarmEvent {
        tag: TagPath::parse("zone.pressure").unwrap(),
        alarm: "high".into(),
        transition: AlarmTransition::Active,
        ts: at(T0 + 6000),
    };
    assert_eq!(site.server.alarms(), [active]);
    let dropped = site.server.samples("_iron.edge_01.buffer.dropped");
    assert!(dropped.iter().any(|(_, v, _)| matches!(v, Some(Value::Number(n)) if *n > 0.0)), "{dropped:?}");
    let pending = site.server.samples("_iron.edge_01.buffer.pending");
    assert!(pending.iter().any(|(_, v, _)| matches!(v, Some(Value::Number(n)) if *n >= 1.0)), "{pending:?}");
}

#[tokio::test(start_paused = true)]
async fn req_trn_008_unacknowledged_messages_are_sent_again_in_a_later_session() {
    let mut options = Options::new(&["zone"]);
    options.config = Box::new(fast_reconnect);
    let site = site(&project(&[("config/tags/zone.yaml", WALK)]), options);
    site.server.set_acking(false);
    run_for(2_500).await;
    let first: Vec<(u64, i64)> = sessions_of(&site.server, "zone.level");
    assert!(first.iter().all(|(s, _)| *s == first[0].0) && first.len() == 3, "{first:?}");
    site.server.set_acking(true);
    site.switch.cut();
    run_for(500).await;
    site.switch.restore();
    run_for(2_000).await;
    let again: Vec<i64> = sessions_of(&site.server, "zone.level").into_iter().filter(|(s, _)| *s != first[0].0).map(|(_, ts)| ts).collect();
    for (_, ts) in &first {
        assert!(again.contains(ts), "{ts} was not sent again: {again:?}");
    }
    let replayed: Vec<i64> = site
        .server
        .received()
        .into_iter()
        .filter(|r| r.lane == Lane::Replay)
        .filter_map(|r| if let DataMessage::Sample(s) = r.message { (s.tag == "zone.level").then_some(s.ts.epoch_ms() - T0) } else { None })
        .collect();
    assert_eq!(replayed[..3], [0, 1000, 2000], "the backlog replays oldest first");
}

fn sessions_of(server: &Server, tag: &str) -> Vec<(u64, i64)> {
    server
        .received()
        .into_iter()
        .filter_map(
            |r| if let DataMessage::Sample(s) = r.message { (s.tag == tag).then_some((r.session, s.ts.epoch_ms() - T0)) } else { None },
        )
        .collect()
}

const MANY: &str = r#"
zone:
  a:
    source: sim://walk:0:1
    type: float64
    unit: "m"
    range: [-1000, 1000]
    scan_rate: 250ms
  b:
    source: sim://walk:0:1
    type: float64
    unit: "m"
    range: [-1000, 1000]
    scan_rate: 250ms
"#;

#[tokio::test(start_paused = true)]
async fn req_edg_010_020_replaying_a_backlog_does_not_delay_live_samples() {
    let mut options = Options::new(&["zone"]);
    options.config = Box::new(fast_reconnect);
    options.bus = Box::new(|b| b.replay_capacity = 2);
    options.server_pace = Duration::from_millis(20);
    let site = site(&project(&[("config/tags/zone.yaml", MANY)]), options);
    run_for(1_000).await;
    site.switch.cut();
    run_for(8_000).await;
    site.switch.restore();
    let restored = T0 + 9_000;
    run_for(6_000).await;
    let after: Vec<_> = site.server.received().into_iter().filter(|r| r.at >= restored).collect();
    let last_replay = after.iter().filter(|r| r.lane == Lane::Replay).map(|r| r.at).max().unwrap();
    assert!(last_replay - restored >= 500, "the backlog takes a while to drain: {}", last_replay - restored);
    let live_during_replay: Vec<i64> = after
        .iter()
        .filter(|r| r.lane == Lane::Live && r.at <= last_replay)
        .filter_map(|r| if let DataMessage::Sample(s) = &r.message { (!s.tag.is_system()).then_some(r.at - s.ts.epoch_ms()) } else { None })
        .collect();
    assert!(live_during_replay.len() >= 4, "{live_during_replay:?}");
    assert!(live_during_replay.iter().all(|lag| *lag <= 250), "live samples waited behind the backlog: {live_during_replay:?}");
    let levels = site.server.samples("zone.a");
    assert_eq!(levels.len(), 60, "every sample arrived once the backlog drained");
}

#[tokio::test(start_paused = true)]
async fn req_edg_027_the_acquisition_loop_hands_the_command_side_off_and_never_holds_it() {
    let mut handed = site(&project(&[("config/tags/a.yaml", SIM)]), Options::new(&["a"]));
    run_for(100).await;
    let commands = handed.commands.try_recv().expect("the session's command handle is handed to the executor side");
    assert!(matches!(handed.sessions.status(&edge_id()), SessionStatus::Live { accepts_commands: true, .. }));
    drop(commands);
    assert!(matches!(handed.sessions.status(&edge_id()), SessionStatus::Live { accepts_commands: false, .. }));
    let mut options = Options::new(&["a"]);
    options.hand_off_commands = false;
    let without = site(&project(&[("config/tags/a.yaml", SIM)]), options);
    run_for(100).await;
    assert!(matches!(without.sessions.status(&edge_id()), SessionStatus::Live { accepts_commands: false, .. }));
}

const BLINK: &str = r#"
a:
  blink:
    source: sim://cycle:2s:false:true
    type: bool
"#;

#[tokio::test(start_paused = true)]
async fn req_edg_018_025_a_clock_stepped_back_never_holds_back_a_change_and_marks_samples_suspect() {
    let site = site(&project(&[("config/tags/a.yaml", BLINK)]), Options::new(&["a"]));
    run_for(1_500).await;
    site.clock.step(-10_000);
    run_for(1_000).await;
    let changed = site
        .server
        .sample_messages()
        .into_iter()
        .find(|s| s.tag == "a.blink" && s.value == Some(Value::Bool(true)))
        .expect("the change at 2 s is published");
    assert_eq!((changed.ts, changed.clock_suspect), (at(T0 + 1), true), "stamped one millisecond after the last published sample");
    let system: Vec<_> = site.server.sample_messages().into_iter().filter(|s| s.tag.is_system() && s.ts > at(T0 + 1_000)).collect();
    assert!(!system.is_empty() && system.iter().all(|s| s.clock_suspect), "{system:?}");
    run_for(14_000).await;
    let late: Vec<_> = site.server.sample_messages().into_iter().filter(|s| s.tag == "a.blink" && s.ts > at(T0 + 2_000)).collect();
    assert!(!late.is_empty());
    assert!(late.iter().all(|s| !s.clock_suspect), "the mark clears once the clock passes its high-water mark: {late:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn req_trn_011_edg_028_a_refused_message_is_dropped_and_acquisition_goes_on() {
    use iron_transport::{in_process, Bus, Clock, Config, SystemClock};
    let files = [
        (
            "config/tags/a.yaml",
            "a:\n  x:\n    source: sim://cycle:10ms:1:2\n    type: int16\n    unit: \"1\"\n    range: [0, 9]\n    scan_rate: 10ms\n",
        ),
        (
            "config/tags/b.yaml",
            "b:\n  y:\n    source: sim://cycle:10ms:1:2\n    type: int16\n    unit: \"1\"\n    range: [0, 9]\n    scan_rate: 10ms\n",
        ),
    ];
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let Bus { mut data, edges, .. } =
        in_process(Config::new("site", "h", vec![Ownership { edge: edge_id(), areas: areas(&["a".to_string()]) }]), clock.clone()).unwrap();
    let mut config = iron_edge::EdgeConfig::new(&edge_id(), areas(&["a".to_string(), "b".to_string()]), "h");
    config.buffer_capacity = 1000;
    let plan = iron_edge::Plan::new(&project(&files), &config).unwrap();
    let dial = |_: &iron_edge::ConnectionPlan| -> Box<dyn iron_drivers::Driver> { unreachable!("no modbus sources") };
    let _edge = iron_edge::start(plan, config, clock, dial, edges, None).unwrap();
    let mut xs = 0;
    let mut refused = 0.0;
    let mut mismatch = false;
    let outcome = tokio::time::timeout(Duration::from_secs(20), async {
        while xs < 50 || refused == 0.0 || !mismatch {
            let delivery = data.recv().await.expect("the bus is open");
            delivery.ack();
            match delivery.message {
                DataMessage::Sample(s) if s.tag == "a.x" => xs += 1,
                DataMessage::Sample(s) if s.tag == "_iron.edge_01.link.refused" => {
                    if let Some(Value::Number(n)) = s.value {
                        refused = n;
                    }
                }
                DataMessage::Sample(s) if s.tag == "_iron.edge_01.link.areas_match" => mismatch = s.value == Some(Value::Bool(false)),
                DataMessage::Sample(s) if s.tag == "_iron.edge_01.buffer.dropped" => assert_eq!(s.value, Some(Value::Number(0.0))),
                DataMessage::Gap(g) => panic!("a refusal is not a loss: {g:?}"),
                _ => {}
            }
        }
    })
    .await;
    assert!(outcome.is_ok(), "acquisition stalled: {xs} samples of a.x, refused {refused}, mismatch {mismatch}");
}

const SLOW_BLINK: &str = r#"
a:
  blink:
    source: sim://cycle:4s:false:true
    type: bool
"#;

#[tokio::test(start_paused = true)]
async fn req_edg_025_samples_stay_suspect_until_the_clock_passes_its_high_water_mark() {
    let site = site(&project(&[("config/tags/a.yaml", SLOW_BLINK)]), Options::new(&["a"]));
    run_for(1_500).await;
    site.clock.step(-3_000);
    run_for(3_000).await;
    let blink = |value: bool| site.server.sample_messages().into_iter().find(|s| s.tag == "a.blink" && s.value == Some(Value::Bool(value)));
    let changed = blink(true).expect("the change at 4 s is published");
    assert_eq!(
        (changed.ts, changed.clock_suspect),
        (at(T0 + 1_000), true),
        "a later timestamp, but read before the clock passed its high-water mark"
    );
    run_for(4_000).await;
    let later = site.server.sample_messages().into_iter().rfind(|s| s.tag == "a.blink").unwrap();
    assert_eq!((later.value, later.ts, later.clock_suspect), (Some(Value::Bool(false)), at(T0 + 5_000), false));
}

const TWO_AREAS: &str = r#"
zone:
  level:
    source: sim://walk:0:1
    type: float64
    unit: "m"
    range: [-1000, 1000]
other:
  level:
    source: sim://walk:0:1
    type: float64
    unit: "m"
    range: [-1000, 1000]
"#;

#[tokio::test(start_paused = true)]
async fn req_edg_023_028_a_loss_in_an_owned_area_is_reported_even_when_another_area_is_misconfigured() {
    let mut options = Options::new(&["zone"]);
    options.config = Box::new(|c| {
        fast_reconnect(c);
        c.areas = areas(&["zone".to_string(), "other".to_string()]);
        c.buffer_capacity = 4;
    });
    let site = site(&project(&[("config/tags/t.yaml", TWO_AREAS)]), options);
    run_for(2_500).await;
    site.switch.cut();
    run_for(10_000).await;
    site.switch.restore();
    run_for(3_000).await;
    let gaps = site.server.gaps();
    assert!(!gaps.is_empty(), "the loss in zone is reported");
    assert!(gaps.iter().all(|(_, g)| g.areas == areas(&["zone".to_string()])), "{gaps:?}");
    assert!(site.server.sample_messages().iter().all(|s| !s.tag.as_str().starts_with("other.")));
}

#[tokio::test(start_paused = true)]
async fn req_edg_018_025_an_hour_long_step_back_keeps_stamps_increasing_and_never_ahead_of_the_clock() {
    let files = [(
        "config/tags/a.yaml",
        "a:\n  level:\n    source: sim://walk:0:1\n    type: float64\n    unit: \"m\"\n    range: [-100000, 100000]\n",
    )];
    let site = site(&project(&files), Options::new(&["a"]));
    run_for(1_500).await;
    site.clock.step(-3_600_000);
    run_for(3_610_000).await;
    let stamps: Vec<(i64, bool)> =
        site.server.sample_messages().into_iter().filter(|s| s.tag == "a.level").map(|s| (s.ts.epoch_ms(), s.clock_suspect)).collect();
    assert!(stamps.len() > 3_600, "the walk publishes every scan: {}", stamps.len());
    assert!(stamps.windows(2).all(|w| w[0].0 < w[1].0), "stamps strictly increase");
    let now = iron_transport::Clock::now(&*site.clock).epoch_ms();
    assert!(stamps.iter().all(|(ts, _)| *ts <= now), "no stamp is ahead of the clock");
    let restamped = stamps.iter().filter(|(ts, suspect)| *suspect && *ts <= T0 + 1_000 + 3_600).count();
    assert!(restamped >= 3_590, "every change during the step is published, restamped: {restamped}");
    assert!(!stamps.last().unwrap().1, "the mark clears once the clock is past its high-water mark");
}
