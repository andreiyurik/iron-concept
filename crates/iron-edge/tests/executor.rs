mod common;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use common::{areas, edge_id, modbus_over, project, InMemory};
use iron_domain::path::CommandPath;
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::{Command, CommandResult, CommandState, Issuer, Ownership};
use iron_domain::Value;
use iron_edge::{Commands, ConnectionPlan, EdgeConfig, Plan};
use iron_testkit::modbus::{device, writes, Shared};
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
const COMMANDS: &str = "site:\n  set: { target: \"modbus://plc/holding/0x0010\", type: float32, unit: \"%\", limits: [0, 100], feedback_tag: site.position, feedback_timeout: 300ms }\n  plain: { target: \"modbus://plc/holding/0x0020\", type: float32, unit: \"%\", limits: [0, 100] }\n";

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
        let next = tokio::time::timeout(Duration::from_secs(5), sender.next_result()).await.expect("a result").expect("open");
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
    let project = project(&[("config/tags/site.yaml", TAGS), ("config/commands/site.yaml", COMMANDS)]);
    let clock = Arc::new(ManualClock::new(START));
    let mut bus = Config::new("site", "h", vec![Ownership { edge: edge_id(), areas: areas(&["site".to_string()]) }]);
    bus.longest_command_window = Millis::from_secs(1);
    bus.result_retention = Millis::from_secs(1);
    let Bus { commands: sender, edges, sessions, .. } = in_process(bus, clock.clone()).unwrap();
    let config = EdgeConfig::new(&edge_id(), areas(&["site".to_string()]), "h");
    let plan = Plan::new(&project, &config).unwrap();
    let commands = Commands::from_project(&project, &config, false);
    let dial = {
        let plc = plc.clone();
        move |m: &ConnectionPlan| modbus_over(m, InMemory(plc.clone()))
    };
    let edge = iron_edge::start_commanding(plan, config, &project, &commands, clock.clone(), dial, edges).unwrap();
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
    tokio::time::sleep(Duration::from_millis(800)).await;
    let lines = CAPTURE.lines.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert!(
        lines.iter().any(|l| l.contains("command result refused by the transport") && l.contains("id=c-2") && l.contains("state=FAILED")),
        "the feedback timeout the transport no longer accepts leaves a trace: {lines:#?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_001_a_command_that_waits_for_the_device_past_its_ttl_expires_and_is_not_written() {
    let plc = device();
    plc.lock().unwrap().delay = Duration::from_millis(400);
    let Site { mut sender, _edge, .. } = site(&plc).await;
    let device_is_answering_a_poll = async {
        while plc.lock().unwrap().requests.is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), device_is_answering_a_poll).await.expect("the connection opens");
    let brief = Command { ttl: Millis::from_ms(100), ..command("late", "site.plain", START, false) };
    sender.send(brief).unwrap();
    let last = results(&mut sender, "late", CommandState::Expired).await.pop().unwrap();
    assert_eq!(last.reason.as_deref(), Some("ttl"));
    assert!(writes(&plc).is_empty());
}
