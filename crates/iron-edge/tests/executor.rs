mod common;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use common::{areas, edge_id, modbus_over, project, InMemory};
use iron_config::model::Project;
use iron_domain::path::CommandPath;
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::{Command, CommandResult, CommandState, Issuer, Ownership};
use iron_domain::Value;
use iron_drivers::Driver;
use iron_edge::{Commands, ConnectionPlan, EdgeConfig, Plan};
use iron_testkit::modbus::{device, writes, Shared};
use iron_testkit::mqtt::{Broker, Device};
use iron_transport::{in_process, Bus, CommandSender, Config, ManualClock, SessionStatus};
use log::{LevelFilter, Log, Metadata, Record};

struct Capture {
    lines: Mutex<Vec<String>>,
}

impl Log for Capture {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.target().starts_with("iron_")
    }

    fn log(&self, record: &Record<'_>) {
        self.lines.lock().unwrap_or_else(PoisonError::into_inner).push(record.args().to_string());
    }

    fn flush(&self) {}
}

static CAPTURE: Capture = Capture { lines: Mutex::new(Vec::new()) };

const TAGS: &str = "site:\n  raw: { source: \"modbus://plc/holding/0x000E\", type: float32, unit: \"%\", range: [0, 100], scan_rate: 100ms }\n  position: { derived: \"site.raw * 1\", type: float32, unit: \"%\", range: [0, 100] }\n";
const COMMANDS: &str = "site:\n  set: { target: \"modbus://plc/holding/0x0010\", type: float32, unit: \"%\", limits: [0, 100], feedback_tag: site.position, feedback_timeout: 3s }\n  plain: { target: \"modbus://plc/holding/0x0020\", type: float32, unit: \"%\", limits: [0, 100] }\n";

const PATIENT: &str = "plc: { host: 10.0.0.1, timeout: 30s }\n";

fn command(id: &str, path: &str, at: Timestamp, awaits_feedback: bool) -> Command {
    Command {
        id: id.to_string(),
        command: CommandPath::parse(path).unwrap(),
        value: Value::Number(40.0),
        issued_at: at,
        ttl: Millis::from_secs(10),
        config_hash: "h".to_string(),
        issuer: Issuer { identity: "local".into(), role: "operator".into() },
        awaits_feedback,
    }
}

async fn results(sender: &mut CommandSender, id: &str, until: CommandState) -> Vec<CommandResult> {
    let mut seen = Vec::new();
    while !seen.iter().any(|r: &CommandResult| r.id == id && r.state == until) {
        let next = tokio::time::timeout(Duration::from_secs(30), sender.next_result())
            .await
            .unwrap_or_else(|_| panic!("no {until:?} for {id}, only {seen:?}"))
            .expect("open");
        seen.push(next);
    }
    seen
}

const START: Timestamp = Timestamp::from_epoch_ms(1_700_000_000_000);

struct Site {
    sender: CommandSender,
    clock: Arc<ManualClock>,
    _edge: iron_edge::Running,
}

async fn site(plc: &Shared) -> Site {
    let project =
        project(&[("config/tags/site.yaml", TAGS), ("config/commands/site.yaml", COMMANDS), ("config/connections.yaml", PATIENT)]);
    let site = site_of(&project, over(&[("plc", plc)])).await;
    polled(plc, 1).await;
    site
}

fn over(devices: &[(&str, &Shared)]) -> impl Fn(&ConnectionPlan) -> Box<dyn Driver> + use<> {
    let devices: Vec<(String, Shared)> = devices.iter().map(|(alias, device)| ((*alias).to_string(), (*device).clone())).collect();
    move |m| {
        let (_, device) = devices.iter().find(|(alias, _)| m.alias == alias.as_str()).expect("a device");
        modbus_over(m, InMemory(device.clone()))
    }
}

async fn polled(plc: &Shared, times: usize) {
    let asked = async {
        while plc.lock().unwrap().requests.len() < times {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(60), asked).await.expect("the connection opens and polls");
}

async fn site_of(project: &Project, dial: impl Fn(&ConnectionPlan) -> Box<dyn Driver>) -> Site {
    let clock = Arc::new(ManualClock::new(START));
    let mut bus = Config::new("site", "h", vec![Ownership { edge: edge_id(), areas: areas(&["site".to_string()]) }]);
    bus.longest_command_window = Millis::from_secs(1);
    bus.result_retention = Millis::from_secs(1);
    let Bus { commands: sender, edges, sessions, mut data } = in_process(bus, clock.clone()).unwrap();
    tokio::spawn(async move {
        while let Some(delivery) = data.recv().await {
            delivery.ack();
        }
    });
    let config = EdgeConfig::new(&edge_id(), areas(&["site".to_string()]), "h");
    let plan = Plan::new(project, &config).unwrap();
    let commands = Commands::from_project(project, &config, false);
    let edge = iron_edge::start_commanding(plan, config, project, &commands, clock.clone(), dial, edges).unwrap();
    for _ in 0..100 {
        if matches!(sessions.status(&edge_id()), SessionStatus::Live { accepts_commands: true, .. }) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    Site { sender, clock, _edge: edge }
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_005_req_cmd_010_the_executor_rejects_a_repeated_id_and_logs_a_result_the_transport_refuses() {
    log::set_logger(&CAPTURE).unwrap();
    log::set_max_level(LevelFilter::Trace);
    let plc = device();
    let Site { mut sender, clock, _edge } = site(&plc).await;
    sender.send(command("c-1", "site.plain", START, false)).unwrap();
    let first = results(&mut sender, "c-1", CommandState::Executed).await;
    assert!(first.iter().any(|r| r.state == CommandState::Delivered));
    sender.send(command("c-1", "site.plain", START, false)).unwrap();
    let again = results(&mut sender, "c-1", CommandState::Rejected).await;
    let again: Vec<(CommandState, Option<&str>)> = again.iter().map(|r| (r.state, r.reason.as_deref())).collect();
    assert_eq!(again, [(CommandState::Rejected, Some("duplicate"))], "the repeat is refused before anything else happens");
    let to_plain = writes(&plc).iter().filter(|(_, start, _)| *start == 0x20).count();
    assert_eq!(to_plain, 1, "the same id wrote to the device once");

    sender.send(command("c-2", "site.set", START, true)).unwrap();
    results(&mut sender, "c-2", CommandState::Executed).await;
    clock.advance(Millis::from_secs(2));
    let refused = |line: &String| {
        line.contains("command result refused by the transport") && line.contains("id=c-2") && line.contains("state=FAILED")
    };
    let lines = || CAPTURE.lines.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let logged = async {
        while !lines().iter().any(refused) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let logged = tokio::time::timeout(Duration::from_secs(30), logged).await;
    assert!(logged.is_ok(), "the feedback timeout the transport no longer accepts leaves a trace: {:#?}", lines());
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_001_a_command_that_waits_for_the_device_past_its_ttl_expires_and_is_not_written() {
    let plc = device();
    plc.lock().unwrap().delay = Duration::from_millis(400);
    let Site { mut sender, _edge, .. } = site(&plc).await;
    let brief = Command { ttl: Millis::from_ms(100), ..command("late", "site.plain", START, false) };
    sender.send(brief).unwrap();
    let last = results(&mut sender, "late", CommandState::Expired).await.pop().unwrap();
    assert_eq!(last.reason.as_deref(), Some("ttl"));
    assert!(writes(&plc).is_empty());
}

const TWO_TAGS: &str =
    "site:\n  slow: { source: \"modbus://slow/holding/1\", type: int16, range: [0, 100] }\n  other: { source: \"modbus://other/holding/1\", type: int16, range: [0, 100] }\n";
const TWO_COMMANDS: &str = "site:\n  slow: { target: \"modbus://slow/holding/9\", type: float32 }\n  other: { target: \"modbus://other/holding/9\", type: float32 }\n";
const TWO_CONNECTIONS: &str = "slow: { host: 10.0.0.1, timeout: 5s }\nother: { host: 10.0.0.2, timeout: 30s }\n";

#[tokio::test(flavor = "multi_thread")]
async fn req_edg_036_a_device_that_does_not_answer_a_command_holds_back_no_command_to_another() {
    let (slow, other) = (device(), device());
    slow.lock().unwrap().hang_writes = true;
    let files =
        [("config/tags/site.yaml", TWO_TAGS), ("config/commands/site.yaml", TWO_COMMANDS), ("config/connections.yaml", TWO_CONNECTIONS)];
    let Site { mut sender, _edge, .. } = site_of(&project(&files), over(&[("slow", &slow), ("other", &other)])).await;
    polled(&slow, 1).await;
    polled(&other, 1).await;
    sender.send(command("to-slow", "site.slow", START, false)).unwrap();
    sender.send(command("to-other", "site.other", START, false)).unwrap();
    let ended = results(&mut sender, "to-slow", CommandState::Failed).await;
    let ended: Vec<(&str, Option<&str>)> =
        ended.iter().filter(|r| r.state != CommandState::Delivered).map(|r| (r.id.as_str(), r.reason.as_deref())).collect();
    assert_eq!(ended, [("to-other", None), ("to-slow", Some("outcome_unknown"))]);
}

const RARELY_READ: &str =
    "site:\n  position: { source: \"modbus://plc/holding/0x000E\", type: float32, unit: \"%\", range: [0, 100], scan_rate: 10m }\n";
const SET: &str = "site:\n  set: { target: \"modbus://plc/holding/0x0010\", type: float32, unit: \"%\", limits: [0, 100], feedback_tag: site.position, feedback_timeout: 300ms }\n";

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_033_a_value_read_before_the_command_was_written_does_not_confirm_it() {
    let plc = device();
    let forty = iron_testkit::modbus::encode(iron_domain::TagType::Float32, iron_domain::decode::ByteOrder::Abcd, 40.0);
    plc.lock().unwrap().holding[0x0E..0x10].copy_from_slice(&forty);
    let files = [("config/tags/site.yaml", RARELY_READ), ("config/commands/site.yaml", SET)];
    let Site { mut sender, _edge, .. } = site_of(&project(&files), over(&[("plc", &plc)])).await;
    polled(&plc, 1).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    plc.lock().unwrap().holding[0x0E..0x10].fill(0);
    sender.send(command("set", "site.set", START, true)).unwrap();
    let states: Vec<(CommandState, Option<String>)> =
        results(&mut sender, "set", CommandState::Failed).await.into_iter().map(|r| (r.state, r.reason)).collect();
    let timed_out = (CommandState::Failed, Some("feedback_timeout".to_string()));
    assert_eq!(states, [(CommandState::Delivered, None), (CommandState::Executed, None), timed_out]);
}

const LAMP_TAGS: &str = "site:\n  lamp: { source: \"mqtt://broker/lamp/state?true=ON&false=OFF\", type: bool }\n  shown: { derived: \"site.lamp\", type: bool }\n";
const LAMP: &str =
    "site:\n  lamp: { target: \"mqtt://broker/lamp/set?true=ON&false=OFF\", type: bool, feedback_tag: site.shown, feedback_timeout: 2s }\n";

#[tokio::test(flavor = "multi_thread")]
async fn req_drv_072_a_state_said_before_the_command_does_not_confirm_it_and_one_said_after_does() {
    let broker = Broker::start().await;
    let mut lamp = Device::connect(broker.port, "lamp", None).await;
    lamp.listens("lamp/set").await;
    let connections = format!("broker: {{ host: 127.0.0.1, port: {} }}\n", broker.port);
    let files = [("config/tags/site.yaml", LAMP_TAGS), ("config/commands/site.yaml", LAMP), ("config/connections.yaml", &connections)];
    let open = |c: &ConnectionPlan| {
        let site = iron_drivers::Site { data_dir: std::path::PathBuf::new(), secret: |_| None };
        iron_drivers::open(&c.alias, &c.connection, &c.points, &site)
    };
    let Site { mut sender, _edge, .. } = site_of(&project(&files), open).await;
    while broker.subscribed().is_empty() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let on = |id: &str| Command { value: Value::Bool(true), ..command(id, "site.lamp", START, true) };
    lamp.says("lamp/state", "ON").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    sender.send(on("before")).unwrap();
    assert_eq!(&lamp.hears().await.payload[..], b"ON");
    let states: Vec<CommandState> = results(&mut sender, "before", CommandState::Failed).await.iter().map(|r| r.state).collect();
    assert_eq!(states, [CommandState::Delivered, CommandState::Executed, CommandState::Failed]);
    sender.send(on("after")).unwrap();
    lamp.hears().await;
    results(&mut sender, "after", CommandState::Executed).await;
    lamp.says("lamp/state", "ON").await;
    results(&mut sender, "after", CommandState::Confirmed).await;
}
