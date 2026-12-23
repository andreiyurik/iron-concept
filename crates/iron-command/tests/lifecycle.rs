use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iron_command::journal::RESTART_DETAIL;
use iron_command::{Commander, CorrectionNotice, Definition, Entry, Journal, Settings, SubmitError, SubmitRequest, Submitted};
use iron_config::model::Project;
use iron_config::{check, Files};
use iron_domain::auth::{Actor, Role};
use iron_domain::command::CommandDef;
use iron_domain::decode::{encode, ByteOrder};
use iron_domain::path::{AreaName, CommandPath, EdgeId};
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::{CommandResult, CommandState, Hello, Ownership, PROTOCOL_VERSION};
use iron_domain::{TagType, Value};
use iron_drivers::modbus::{Connector, ModbusDriver};
use iron_drivers::Driver;
use iron_edge::{Commands, ConnectionPlan, EdgeConfig, Plan};
use iron_testkit::dir::TempDir;
use iron_testkit::modbus::{connect_in_memory, device, writes, Shared};
use iron_testkit::repo::vector;
use iron_transport::{in_process, Bus, Clock, CommandSender, Config, EdgeConnector, EdgeSession, ResultError};
use serde_json::Value as J;
use tokio::io::DuplexStream;
use tokio::task::JoinHandle;
use tokio::time::Instant;

const EDGE: &str = "edge_01";
const HASH: &str = "h";
const T0: i64 = 1_700_000_000_000;
const COMMAND: &str = "site.vent_setpoint";
const RAW_COMMAND: &str = "site.vent_raw";
const FEEDBACK_TIMEOUT: Millis = Millis::from_secs(5);

struct PausedClock {
    start: Instant,
    step: AtomicI64,
}

impl Clock for PausedClock {
    fn now(&self) -> Timestamp {
        let elapsed = i64::try_from((Instant::now() - self.start).as_millis()).unwrap();
        Timestamp::from_epoch_ms(T0 + elapsed + self.step.load(Ordering::SeqCst))
    }
}

struct InMemory(Shared);

impl Clone for InMemory {
    fn clone(&self) -> InMemory {
        InMemory(self.0.clone())
    }
}

impl Connector for InMemory {
    type Stream = DuplexStream;

    async fn connect(&self) -> io::Result<DuplexStream> {
        connect_in_memory(&self.0).await
    }
}

fn edge_id() -> EdgeId {
    EdgeId::parse(EDGE).unwrap()
}

fn hello() -> Hello {
    Hello { edge: edge_id(), protocol_version: PROTOCOL_VERSION, config_hash: HASH.to_string() }
}

fn ownership() -> Vec<Ownership> {
    vec![Ownership { edge: edge_id(), areas: vec![AreaName::parse("site").unwrap()] }]
}

const PROJECT_TAGS: &str =
    "site:\n  vent_position: { source: \"modbus://plc/holding/0x000E\", type: float32, unit: \"%\", range: [0, 100], scan_rate: 1s }\n";
const PROJECT_COMMANDS: &str = "site:\n  vent_setpoint:\n    target: modbus://plc/holding/0x0010\n    type: float32\n    unit: \"%\"\n    limits: [0, 100]\n    feedback_tag: site.vent_position\n    feedback_timeout: 5s\n  vent_raw:\n    target: modbus://plc/holding/0x0020\n    type: float32\n    limits: [0, 100]\n";
const PROJECT_CONNECTIONS: &str = "plc:\n  host: 127.0.0.1\n  timeout: 1s\n  retries: 1\n";

fn project() -> Project {
    let files: Files = [
        ("config/tags/site.yaml", PROJECT_TAGS),
        ("config/commands/site.yaml", PROJECT_COMMANDS),
        ("config/connections.yaml", PROJECT_CONNECTIONS),
    ]
    .iter()
    .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
    .collect();
    let checked = check(&files);
    assert!(checked.report.is_valid(), "{:?}", checked.report.diagnostics);
    checked.project
}

#[derive(Clone, Copy)]
struct Timing {
    ttl: Millis,
    grace: Millis,
}

fn definitions(project: &Project, timing: Timing) -> BTreeMap<CommandPath, Definition> {
    project
        .commands
        .iter()
        .map(|(path, c)| {
            let mut def: CommandDef = c.def.clone();
            def.ttl = timing.ttl;
            (path.clone(), Definition::new(def, timing.grace))
        })
        .collect()
}

struct Scripted {
    session: Option<EdgeSession>,
    beating: Option<JoinHandle<()>>,
    received: Vec<String>,
}

enum Edge {
    Scripted(Scripted),
    Real { device: Shared, _running: iron_edge::Running },
}

struct Site {
    dir: TempDir,
    clock: Arc<PausedClock>,
    project: Project,
    timing: Timing,
    commander: Commander,
    task: JoinHandle<()>,
    edges: EdgeConnector,
    edge: Edge,
    notices: Arc<Mutex<Vec<String>>>,
    refused_to_edge: Vec<String>,
    recovered: Vec<String>,
    received_after_restart: usize,
}

fn settings() -> Settings {
    Settings { config_hash: HASH.to_string(), retention: Millis::from_mins(10) }
}

fn bus(clock: Arc<PausedClock>, timing: Timing) -> Bus {
    let mut config = Config::new("site", HASH, ownership());
    config.longest_command_window = timing.ttl.saturating_add(timing.grace).saturating_add(FEEDBACK_TIMEOUT);
    in_process(config, clock).unwrap()
}

fn service(
    dir: &TempDir,
    project: &Project,
    timing: Timing,
    sender: CommandSender,
    clock: Arc<PausedClock>,
    notices: Arc<Mutex<Vec<String>>>,
) -> (Commander, JoinHandle<()>, Vec<String>) {
    let journal = Journal::open(&dir.join("commands.db")).unwrap();
    let notice: CorrectionNotice = Arc::new(move |entry: &Entry| notices.lock().unwrap().push(entry.id.clone()));
    let running =
        iron_command::start(definitions(project, timing), journal, sender, clock, Arc::new(|_: &str| None), notice, settings()).unwrap();
    (running.commander, running.task, running.recovered)
}

fn beat(session: &EdgeSession) -> JoinHandle<()> {
    let heartbeat = session.heartbeat.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if heartbeat.beat().is_err() {
                return;
            }
        }
    })
}

impl Scripted {
    fn connect(edges: &EdgeConnector) -> Scripted {
        let session = edges.connect(hello()).unwrap();
        let beating = Some(beat(&session));
        Scripted { session: Some(session), beating, received: Vec::new() }
    }

    fn drain(&mut self) -> usize {
        let Some(session) = &mut self.session else { return 0 };
        let mut n = 0;
        while let Some(command) = session.commands.try_recv() {
            self.received.push(command.id);
            n += 1;
        }
        n
    }

    fn drop_session(&mut self) {
        if let Some(beating) = self.beating.take() {
            beating.abort();
        }
        self.session = None;
    }
}

fn uses_device(events: &[J]) -> bool {
    events.iter().any(|e| ["write", "read_back", "feedback", "wait_feedback_timeout"].iter().any(|k| !e[*k].is_null()))
}

fn prepare_device(device: &Shared, events: &[J]) {
    let mut d = device.lock().unwrap();
    for e in events {
        match (&e["write"], &e["read_back"]) {
            (J::String(s), _) if s == "timeout" => d.hang_writes = true,
            (J::String(s), _) if s == "connection_closed" => d.close_on_write = true,
            (_, J::String(s)) if s == "failed" => d.fail_read_back = true,
            (_, J::Number(n)) if events.iter().any(|w| w["write"].as_f64().is_some_and(|v| v != n.as_f64().unwrap())) => {
                d.discard_writes = true;
            }
            _ => {}
        }
    }
}

impl Site {
    async fn start(case: &J) -> Site {
        let c = &case["command"];
        let timing = Timing {
            ttl: Millis::from_ms((c["ttl"].as_f64().unwrap_or(10.0) * 1000.0) as i64),
            grace: Millis::from_ms((c["grace"].as_f64().unwrap_or(9.0) * 1000.0) as i64),
        };
        let dir = TempDir::new("command-lifecycle");
        let clock = Arc::new(PausedClock { start: Instant::now(), step: AtomicI64::new(0) });
        let project = project();
        let Bus { commands: sender, edges, .. } = bus(clock.clone(), timing);
        let notices = Arc::new(Mutex::new(Vec::new()));
        let (commander, task, recovered) = service(&dir, &project, timing, sender, clock.clone(), notices.clone());
        let events = case["events"].as_array().unwrap();
        let edge = if uses_device(events) {
            let device = device();
            prepare_device(&device, events);
            let config = EdgeConfig::new(&edge_id(), vec![AreaName::parse("site").unwrap()], HASH);
            let plan = Plan::new(&project, &config).unwrap();
            let commands = Commands::from_project(&project, &config, false);
            let shared = device.clone();
            let dial = move |c: &ConnectionPlan| -> Box<dyn Driver> {
                let settings = c.connection.settings.modbus().expect("a Modbus connection");
                Box::new(ModbusDriver::new(&c.alias, &c.connection, settings, &c.points, InMemory(shared.clone())))
            };
            let running = iron_edge::start_commanding(plan, config, &project, &commands, clock.clone(), dial, edges.clone()).unwrap();
            tokio::time::sleep(Duration::from_millis(1_500)).await;
            Edge::Real { device, _running: running }
        } else {
            Edge::Scripted(Scripted::connect(&edges))
        };
        Site {
            dir,
            clock,
            project,
            timing,
            commander,
            task,
            edges,
            edge,
            notices,
            refused_to_edge: Vec::new(),
            recovered,
            received_after_restart: 0,
        }
    }

    fn command(case: &J) -> &'static str {
        let feedback_event =
            case["events"].as_array().unwrap().iter().any(|e| !e["feedback"].is_null() || !e["wait_feedback_timeout"].is_null());
        if case["command"]["awaits_feedback"].as_bool() == Some(true) || feedback_event {
            COMMAND
        } else {
            RAW_COMMAND
        }
    }

    async fn submit(&self, command: &str, value: f64, request_id: &str) -> Result<Submitted, SubmitError> {
        let request = SubmitRequest {
            command: command.to_string(),
            value: Value::Number(value),
            request_id: request_id.to_string(),
            confirmed: true,
            mark: None,
        };
        self.commander.submit(request, Actor { identity: "anna".to_string(), role: Role::Operator }).await
    }

    fn scripted(&mut self) -> &mut Scripted {
        match &mut self.edge {
            Edge::Scripted(s) => s,
            Edge::Real { .. } => panic!("a scripted event in a case that runs the real edge"),
        }
    }

    async fn result(&mut self, id: &str, state: CommandState, reason: Option<String>) {
        let ts = self.clock.now();
        let edges = self.edges.clone();
        let scripted = self.scripted();
        scripted.drain();
        let send = |s: &Scripted| {
            let result = CommandResult { id: id.to_string(), state, observed: None, reason: reason.clone(), ts };
            s.session.as_ref().map(|session| session.commands.send_result(result))
        };
        let outcome = match send(scripted) {
            Some(Err(ResultError::SessionEnded(_))) | None => {
                *scripted = Scripted::connect(&edges);
                send(scripted)
            }
            other => other,
        };
        match outcome {
            Some(Ok(())) => {}
            Some(Err(ResultError::NotOutstanding(r) | ResultError::StateNotAllowed(r))) => {
                self.refused_to_edge.push(r.state.name().to_string())
            }
            other => panic!("result {state:?} not handed over: {other:?}"),
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }

    async fn restart(&mut self) {
        self.task.abort();
        let _ = (&mut self.task).await;
        if let Edge::Scripted(s) = &mut self.edge {
            s.drain();
            s.drop_session();
        }
        let Bus { commands: sender, edges, .. } = bus(self.clock.clone(), self.timing);
        let (commander, task, recovered) = service(&self.dir, &self.project, self.timing, sender, self.clock.clone(), self.notices.clone());
        self.commander = commander;
        self.task = task;
        self.recovered = recovered;
        self.edges = edges;
        let mut fresh = Scripted::connect(&self.edges);
        tokio::time::sleep(Duration::from_millis(500)).await;
        self.received_after_restart = fresh.drain();
        self.edge = Edge::Scripted(fresh);
    }

    async fn entry(&self, id: &str) -> Entry {
        self.commander.entry(id).await.unwrap().unwrap()
    }

    fn protocol_writes(&mut self) -> usize {
        match &mut self.edge {
            Edge::Real { device, .. } => writes(device).len(),
            Edge::Scripted(s) => {
                s.drain();
                s.received.len()
            }
        }
    }
}

fn names(events: &[&iron_command::journal::Event]) -> Vec<String> {
    events.iter().map(|e| e.state.clone()).collect()
}

#[tokio::test(start_paused = true)]
async fn req_cmd_004_007_008_009_010_011_014_015_018_every_lifecycle_case_ends_as_the_vector_says() {
    let doc = vector("commands.yaml");
    let cases = doc["lifecycle"].as_array().unwrap();
    assert!(cases.len() >= 18);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let mut site = Site::start(case).await;
        let command = Site::command(case);
        let issued_value = case["command"]["value"].as_f64().unwrap_or(40.0);
        let mut id = String::new();
        let mut duplicate = None;
        let mut refused = None;
        let device_case = matches!(site.edge, Edge::Real { .. });
        for event in case["events"].as_array().unwrap() {
            if event.as_str() == Some("issue") {
                match site.submit(command, issued_value, "r-1").await.unwrap() {
                    Submitted::Issued(entry) => id = entry.id,
                    other => panic!("{name}: not issued: {other:?}"),
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            } else if let Some(s) = event["wait"].as_f64() {
                tokio::time::sleep(Duration::from_millis((s * 1000.0) as u64)).await;
            } else if let Some(edge) = event["edge"].as_str() {
                match edge {
                    "offline" => site.scripted().drop_session(),
                    "reconnect" => *site.scripted() = Scripted::connect(&site.edges.clone()),
                    other => panic!("{name}: edge {other}"),
                }
                tokio::time::sleep(Duration::from_millis(300)).await;
            } else if !event["transport_result"].is_null() {
                site.scripted().drop_session();
                tokio::time::sleep(Duration::from_millis(300)).await;
            } else if let Some(state) = event["result"].as_str() {
                let reason = event["reason"].as_str().map(str::to_string);
                site.result(&id, CommandState::parse(state).unwrap(), reason).await;
            } else if event["server"].as_str() == Some("restart") {
                site.restart().await;
            } else if let Some(how) = event["resubmit"].as_str() {
                let value = if how == "same" { issued_value } else { issued_value + 1.0 };
                match site.submit(command, value, "r-1").await {
                    Ok(Submitted::Duplicate(entry)) => {
                        assert_eq!(entry.id, id, "{name}");
                        duplicate = Some(true);
                    }
                    Err(SubmitError::RequestReused(_)) => refused = Some("request_id_reused"),
                    other => panic!("{name}: resubmit answered {other:?}"),
                }
            } else if event["feedback"].as_str() == Some("reached") {
                let Edge::Real { device, .. } = &site.edge else { panic!("{name}: feedback needs the device") };
                let words = encode(TagType::Float32, ByteOrder::Abcd, Value::Number(40.0)).unwrap();
                device.lock().unwrap().holding[0x0E..0x10].copy_from_slice(&words);
            } else if event["wait_feedback_timeout"].as_bool() == Some(true) {
                tokio::time::sleep(FEEDBACK_TIMEOUT.to_duration() + Duration::from_secs(1)).await;
            } else if !event["write"].is_null() || !event["read_back"].is_null() {
            } else {
                panic!("{name}: unknown event {event}");
            }
        }
        if device_case {
            for _ in 0..600 {
                if site.entry(&id).await.final_event().is_some() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
        let expect = &case["expect"];
        let corrections = expect["corrections"].as_array().map_or(0, Vec::len);
        let settled = |e: &Entry| e.state() == expect["state"].as_str().unwrap() && e.corrections().len() >= corrections;
        let mut entry = site.entry(&id).await;
        for _ in 0..50 {
            if settled(&entry) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
            tokio::time::sleep(Duration::from_millis(2)).await;
            entry = site.entry(&id).await;
        }
        assert_eq!(entry.state(), expect["state"].as_str().unwrap(), "{name}: {:#?}", entry.events);
        if let Some(verified) = expect["verified"].as_bool() {
            assert_eq!(entry.verified(), verified, "{name}");
        }
        if let Some(unknown) = expect["outcome_unknown"].as_bool() {
            assert_eq!(entry.outcome_unknown(), unknown, "{name}");
        }
        if let Some(reason) = expect["reason"].as_str() {
            assert_eq!(entry.final_event().and_then(|e| e.reason.as_deref()), Some(reason), "{name}");
        }
        if let Some(want) = expect["corrections"].as_array() {
            let want: Vec<String> = want.iter().map(|s| s.as_str().unwrap().to_string()).collect();
            assert_eq!(names(&entry.corrections()), want, "{name}");
        }
        if let Some(want) = expect["refused_to_edge"].as_array() {
            let want: Vec<String> = want.iter().map(|s| s.as_str().unwrap().to_string()).collect();
            assert_eq!(site.refused_to_edge, want, "{name}");
        }
        if let Some(alarm) = expect["system_alarm"].as_bool() {
            assert_eq!(!site.notices.lock().unwrap().is_empty(), alarm, "{name}: a correction raises the system alarm");
        }
        if let Some(n) = expect["protocol_writes"].as_u64() {
            assert_eq!(site.protocol_writes() as u64, n, "{name}");
        }
        if let Some(n) = expect["resent"].as_u64() {
            assert_eq!(site.received_after_restart as u64, n, "{name}");
            assert_eq!(site.recovered, vec![id.clone()], "{name}");
            assert_eq!(entry.final_event().and_then(|e| e.detail.as_deref()), Some(RESTART_DETAIL), "{name}");
        }
        if let Some(d) = expect["duplicate"].as_bool() {
            assert_eq!(duplicate, Some(d), "{name}");
        }
        if let Some(code) = expect["refused"].as_str() {
            assert_eq!(refused, Some(code), "{name}");
        }
        if let Some(n) = expect["sent"].as_u64() {
            assert_eq!(site.protocol_writes() as u64, n, "{name}");
        }
    }
}
