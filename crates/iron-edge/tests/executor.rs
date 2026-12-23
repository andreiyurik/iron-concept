mod common;
#[allow(dead_code)]
#[path = "../../iron-drivers/tests/opcua/servers.rs"]
mod servers;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use common::{areas, edge_id, modbus_over, project, InMemory};
use iron_config::model::Project;
use iron_config::protocol::Address;
use iron_domain::command::Execution;
use iron_domain::path::CommandPath;
use iron_domain::poll::Outcome;
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::{Command, CommandResult, CommandState, Issuer, Ownership};
use iron_domain::TagType;
use iron_domain::Value;
use iron_drivers::{Connection, Driver, Event, Executing, ReadAgain, Target, WriteHandle};
use iron_edge::{Commands, ConnectionPlan, EdgeConfig, Plan};
use iron_testkit::modbus::{device, writes, Shared};
use iron_testkit::mqtt::{Broker, Device};
use iron_transport::{in_process, Bus, CommandSender, Config, ManualClock, SessionStatus};
use log::{LevelFilter, Log, Metadata, Record};
use servers::SourceClock;
use tokio::sync::{mpsc, Notify};
use tokio::time::Instant;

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

#[tokio::test(start_paused = true)]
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

#[tokio::test(start_paused = true)]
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

#[tokio::test(start_paused = true)]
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

const BUSY_DRIVE: &str = "site:
  busy: { target: \"modbus://drive/holding/9\", type: uint16 }
  other: { target: \"modbus://drive/holding/10\", type: uint16 }
  control: { target: \"modbus://drive/holding/20\", type: uint16 }
  run: { target: \"modbus://drive/coil/30\", type: bool }
  jog: { target: \"modbus://same_drive/coil/30\", type: bool }
";

async fn written_after_waiting(waiting: &[(&str, Value)]) -> (Vec<(u16, u16)>, Vec<usize>) {
    let drive = device();
    let tags = "site:\n  speed: { source: \"modbus://drive/holding/1\", type: int16, range: [0, 100] }\n  same_speed: { source: \"modbus://same_drive/holding/1\", type: int16, range: [0, 100] }\n";
    let connections = "drive: { host: 10.0.0.1, timeout: 5s }\nsame_drive: { host: 10.0.0.1, timeout: 5s }\n";
    let files = [("config/tags/site.yaml", tags), ("config/commands/site.yaml", BUSY_DRIVE), ("config/connections.yaml", connections)];
    let Site { mut sender, _edge, .. } = site_of(&project(&files), over(&[("drive", &drive), ("same_drive", &drive)])).await;
    polled(&drive, 1).await;
    drive.lock().unwrap().delay = Duration::from_millis(400);
    sender.send(command("busy", "site.busy", START, false)).unwrap();
    results(&mut sender, "busy", CommandState::Delivered).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    for (i, (name, value)) in waiting.iter().enumerate() {
        sender.send(Command { value: *value, ..command(&i.to_string(), &format!("site.{name}"), START, false) }).unwrap();
    }
    let mut superseded = Vec::new();
    let mut unfinished = waiting.len() + 1;
    while unfinished > 0 {
        let result = tokio::time::timeout(Duration::from_secs(30), sender.next_result()).await.expect("a result").expect("open");
        match (result.state, result.reason.as_deref()) {
            (CommandState::Delivered, _) => continue,
            (CommandState::Failed, Some("superseded")) => superseded.push(result.id.parse().unwrap()),
            (CommandState::Executed, None) => {}
            _ => panic!("{result:?}"),
        }
        unfinished -= 1;
    }
    (writes(&drive).into_iter().skip(1).map(|(_, start, values)| (start, values[0])).collect(), superseded)
}

#[tokio::test(start_paused = true)]
async fn req_edg_036_a_stop_drops_every_waiting_start_of_the_same_command_and_overtakes_nothing() {
    let (on, off, number) = (Value::Bool(true), Value::Bool(false), Value::Number);
    let (written, superseded) = written_after_waiting(&[("run", on), ("other", number(5.0)), ("run", on), ("run", off)]).await;
    assert_eq!((written, superseded), (vec![(10, 5), (30, 0)], vec![0, 2]), "no start is left to run after the stop");
}

#[tokio::test(start_paused = true)]
async fn req_edg_036_a_waiting_stop_or_number_is_never_dropped_and_keeps_its_place() {
    let (on, off, number) = (Value::Bool(true), Value::Bool(false), Value::Number);
    let (written, superseded) = written_after_waiting(&[("control", number(2.0)), ("control", number(4.0))]).await;
    assert_eq!((written, superseded), (vec![(20, 2), (20, 4)], vec![]), "a control word that resets does not drop the one that stops");
    let (written, superseded) = written_after_waiting(&[("run", off), ("other", number(5.0)), ("run", off), ("run", on)]).await;
    assert_eq!((written, superseded), (vec![(30, 0), (10, 5), (30, 0), (30, 1)], vec![]), "a stop pressed again leaves the first in place");
}

#[tokio::test(start_paused = true)]
async fn req_edg_036_a_stop_stays_behind_another_command_to_the_same_coil_through_another_name_of_the_device() {
    let (on, off) = (Value::Bool(true), Value::Bool(false));
    let (written, superseded) = written_after_waiting(&[("run", on), ("jog", on), ("run", off)]).await;
    assert_eq!((written, superseded), (vec![(30, 1), (30, 0)], vec![0]), "the stop has the last word");
}

const RARELY_READ: &str =
    "site:\n  position: { source: \"modbus://plc/holding/0x000E\", type: float32, unit: \"%\", range: [0, 100], scan_rate: 10m }\n";
const SET: &str = "site:\n  set: { target: \"modbus://plc/holding/0x0010\", type: float32, unit: \"%\", limits: [0, 100], feedback_tag: site.position, feedback_timeout: 300ms }\n";

#[tokio::test(start_paused = true)]
async fn req_cmd_033_a_value_read_before_the_command_was_written_does_not_confirm_it() {
    let plc = device();
    let forty = iron_testkit::modbus::encode(TagType::Float32, iron_domain::decode::ByteOrder::Abcd, 40.0);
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

fn holding(register: u16, name: &str, alias: &str, scan_rate: &str) -> String {
    format!("  {name}: {{ source: \"modbus://{alias}/holding/{register}\", type: int16, range: [0, 100], scan_rate: {scan_rate} }}\n")
}

const CONFIRMED_BY_SHOWN: &str =
    "site:\n  set: { target: \"modbus://fast/holding/9\", type: int16, limits: [0, 100], feedback_tag: site.shown, feedback_timeout: 5s }\n";
const FAST_AND_SLOW: &str = "fast: { host: 10.0.0.1, timeout: 5s }\nslow: { host: 10.0.0.2, timeout: 5s }\n";

#[tokio::test(start_paused = true)]
async fn req_edg_036_two_names_for_one_device_share_one_queue() {
    let plc = device();
    let tags = format!("site:\n{}{}", holding(1, "busy", "a", "100ms"), holding(2, "idle", "b", "10m"));
    let commands = "site:\n  start: { target: \"modbus://a/holding/9\", type: int16, limits: [0, 100] }\n  stop: { target: \"modbus://b/holding/9\", type: int16, limits: [0, 100] }\n";
    let connections = "a: { host: PLC-1.plant, timeout: 5s }\nb: { host: plc-1.plant., timeout: 5s }\n";
    let files =
        [("config/tags/site.yaml", tags.as_str()), ("config/commands/site.yaml", commands), ("config/connections.yaml", connections)];
    let Site { mut sender, _edge, .. } = site_of(&project(&files), over(&[("a", &plc), ("b", &plc)])).await;
    polled(&plc, 5).await;
    plc.lock().unwrap().delay = Duration::from_millis(400);
    tokio::time::sleep(Duration::from_secs(1)).await;
    sender.send(Command { value: Value::Number(1.0), ..command("start", "site.start", START, false) }).unwrap();
    sender.send(Command { value: Value::Number(0.0), ..command("stop", "site.stop", START, false) }).unwrap();
    results(&mut sender, "stop", CommandState::Executed).await;
    let order: Vec<Vec<u16>> = writes(&plc).into_iter().map(|(_, _, values)| values).collect();
    assert_eq!(order, [[1], [0]], "the stop came last and is written last");
}

async fn states_of_a_command_confirmed_by(tags: &str, fast: &Shared, slow: &Shared, ready: impl AsyncFnOnce()) -> Vec<CommandState> {
    let files =
        [("config/tags/site.yaml", tags), ("config/commands/site.yaml", CONFIRMED_BY_SHOWN), ("config/connections.yaml", FAST_AND_SLOW)];
    let Site { mut sender, _edge, .. } = site_of(&project(&files), over(&[("fast", fast), ("slow", slow)])).await;
    ready().await;
    sender.send(command("set", "site.set", START, true)).unwrap();
    ended(&mut sender).await
}

async fn ended(sender: &mut CommandSender) -> Vec<CommandState> {
    let mut states = Vec::new();
    while !matches!(states.last(), Some(CommandState::Failed | CommandState::Confirmed)) {
        states.push(sender.next_result().await.expect("open").state);
    }
    states
}

const NEVER_CONFIRMED: [CommandState; 3] = [CommandState::Delivered, CommandState::Executed, CommandState::Failed];

#[tokio::test(start_paused = true)]
async fn req_cmd_033_an_answer_on_its_way_while_the_command_is_written_does_not_confirm_it() {
    let (fast, slow) = (device(), device());
    slow.lock().unwrap().holding[1] = 40;
    slow.lock().unwrap().delay = Duration::from_secs(2);
    let tags = format!("site:\n{}{}", holding(1, "polled", "fast", "1s"), holding(1, "shown", "slow", "10s"));
    let states = states_of_a_command_confirmed_by(&tags, &fast, &slow, async || {
        polled(&fast, 1).await;
        polled(&slow, 1).await;
        slow.lock().unwrap().holding[1] = 0;
    });
    assert_eq!(states.await, NEVER_CONFIRMED);
}

#[tokio::test(start_paused = true)]
async fn req_cmd_033_a_derived_feedback_is_as_old_as_its_oldest_input() {
    let (fast, slow) = (device(), device());
    slow.lock().unwrap().holding[1] = 40;
    let derived = "  shown: { derived: \"site.often + site.rarely\", type: int16, range: [0, 200] }\n";
    let tags = format!("site:\n{}{}{derived}", holding(1, "often", "fast", "100ms"), holding(1, "rarely", "slow", "10m"));
    let states = states_of_a_command_confirmed_by(&tags, &fast, &slow, async || {
        polled(&slow, 1).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        slow.lock().unwrap().holding[1] = 0;
    });
    assert_eq!(states.await, NEVER_CONFIRMED);
}

#[derive(Clone, Copy, PartialEq)]
enum AfterTheWrite {
    OffersTheHeldValue,
    DeliversASampleFromBefore,
    ReadsAgain,
}

#[derive(Clone)]
struct Subscribed {
    then: AfterTheWrite,
    asked: Arc<Notify>,
}

impl Driver for Subscribed {
    fn start(&self, events: mpsc::Sender<Event>) -> Result<Connection, String> {
        let Subscribed { then, asked } = self.clone();
        let says = move |sampled: Option<Instant>, value: f64| {
            let outcomes = vec![(0, Outcome::Value(Value::Number(value)))];
            let event = Event::Reading { connection: "fast".into(), at: Instant::now(), sampled, outcomes };
            let events = events.clone();
            async move { events.send(event).await.unwrap() }
        };
        let task = tokio::spawn(async move {
            let mut held = if then == AfterTheWrite::DeliversASampleFromBefore { 7.0 } else { 40.0 };
            says(Some(Instant::now()), held).await;
            loop {
                let sampled = tokio::select! {
                    () = asked.notified() => match then {
                        AfterTheWrite::OffersTheHeldValue => None,
                        AfterTheWrite::DeliversASampleFromBefore => Some(Instant::now() - Duration::from_millis(800)),
                        AfterTheWrite::ReadsAgain => Some(Instant::now()),
                    },
                    () = tokio::time::sleep(Duration::from_secs(1)) => None,
                };
                held = if sampled.is_some() { 40.0 } else { held };
                says(sampled, held).await;
            }
        });
        Ok(Connection::new(Arc::default(), task))
    }

    fn write_handle(&self) -> Box<dyn WriteHandle> {
        Box::new(self.clone())
    }
}

impl WriteHandle for Subscribed {
    fn target(&self, _: &Address, _: TagType) -> Result<Box<dyn Target>, String> {
        Ok(Box::new(self.clone()))
    }

    fn read_again(&self, _: &Address) -> Option<ReadAgain> {
        let asked = Arc::clone(&self.asked);
        Some(Arc::new(move || asked.notify_one()))
    }
}

impl Target for Subscribed {
    fn write(&self, observed: Value, _: Instant) -> Executing<'_> {
        Box::pin(async move { Execution::ReadBack { observed, matches: true } })
    }
}

#[tokio::test(start_paused = true)]
async fn req_cmd_033_only_a_value_sampled_after_the_write_confirms_not_one_held_or_delivered_late() {
    let tags = format!("site:\n{}", holding(1, "shown", "fast", "1s"));
    let files = [
        ("config/tags/site.yaml", tags.as_str()),
        ("config/commands/site.yaml", CONFIRMED_BY_SHOWN),
        ("config/connections.yaml", FAST_AND_SLOW),
    ];
    for (then, end) in [
        (AfterTheWrite::OffersTheHeldValue, CommandState::Failed),
        (AfterTheWrite::DeliversASampleFromBefore, CommandState::Failed),
        (AfterTheWrite::ReadsAgain, CommandState::Confirmed),
    ] {
        let driver = Subscribed { then, asked: Arc::default() };
        let Site { mut sender, _edge, .. } =
            site_of(&project(&files), |_: &ConnectionPlan| Box::new(driver.clone()) as Box<dyn Driver>).await;
        tokio::time::sleep(Duration::from_secs(3)).await;
        sender.send(command("set", "site.set", START, true)).unwrap();
        assert_eq!(ended(&mut sender).await, [CommandState::Delivered, CommandState::Executed, end]);
    }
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

const PUMP: &str = "site:\n  running: { source: \"opcua://plc/ns=2;s=Steady\", type: int16, range: [0, 100], scan_rate: 200ms }\n";
const RUN: &str = "site:\n  run: { target: \"opcua://plc/ns=2;s=Setpoint\", type: int16, limits: [0, 100], feedback_tag: site.running, feedback_timeout: 5s }\n";

const CLOCKS: [SourceClock; 4] =
    [SourceClock::AheadBySeconds(0), SourceClock::AheadBySeconds(600), SourceClock::AheadBySeconds(-600), SourceClock::Missing];

async fn after_a_start_over_opc_ua(clock: SourceClock, says: impl AsyncFn(&servers::Server)) -> Vec<CommandState> {
    let dir = iron_testkit::dir::TempDir::new("edge-opcua");
    let server = servers::start(&servers::Kind::InProcess, dir.path(), iron_testkit::port::free_port()).await;
    server.set("Steady", 0, clock);
    let connections = format!("plc: {{ host: 127.0.0.1, port: {}, path: /iron/test, security: none, timeout: 5s }}\n", server.port);
    let files = [("config/tags/site.yaml", PUMP), ("config/commands/site.yaml", RUN), ("config/connections.yaml", &connections)];
    let data_dir = dir.path().to_path_buf();
    let open = move |c: &ConnectionPlan| {
        let site = iron_drivers::Site { data_dir: data_dir.clone(), secret: |_| None };
        iron_drivers::open(&c.alias, &c.connection, &c.points, &site)
    };
    let Site { mut sender, _edge, .. } = site_of(&project(&files), open).await;
    let mut states = Vec::new();
    for attempt in 0..200 {
        sender.send(command(&format!("run-{attempt}"), "site.run", START, true)).unwrap();
        while !matches!(states.last(), Some(CommandState::Failed | CommandState::Executed)) {
            states.push(sender.next_result().await.expect("open").state);
        }
        if states.last() == Some(&CommandState::Executed) {
            break;
        }
        states.clear();
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    says(&server).await;
    states.extend(ended(&mut sender).await);
    server.stop().await;
    states
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_033_an_opc_ua_feedback_that_follows_the_write_confirms_whatever_the_clock_of_the_device_says() {
    for clock in CLOCKS {
        let states = after_a_start_over_opc_ua(clock, async |server| server.set("Steady", 40, clock)).await;
        assert_eq!(states, [CommandState::Delivered, CommandState::Executed, CommandState::Confirmed], "{clock:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_033_an_opc_ua_change_delivered_late_never_confirms_whatever_the_clock_of_the_device_says() {
    for clock in CLOCKS {
        let states = after_a_start_over_opc_ua(clock, async |server| server.deliver_late("Steady", 40, clock)).await;
        assert_eq!(states, NEVER_CONFIRMED, "{clock:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_033_a_pump_seen_stopped_between_two_samples_of_the_opc_ua_server_still_confirms_when_it_runs() {
    let states = after_a_start_over_opc_ua(SourceClock::AheadBySeconds(0), async |server| {
        server.deliver_late("Steady", 40, SourceClock::AheadBySeconds(0));
        tokio::time::sleep(Duration::from_secs(1)).await;
        server.set_between_samples("Steady", 40);
    });
    assert_eq!(states.await, [CommandState::Delivered, CommandState::Executed, CommandState::Confirmed]);
}
