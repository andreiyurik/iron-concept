#![allow(dead_code, unused_imports)]

use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use iron_config::model::Project;
use iron_config::{check, Files};
use iron_domain::path::{AreaName, EdgeId};
use iron_domain::time::Timestamp;
use iron_domain::transport::{DataMessage, GapMarker, Ownership, SampleMessage};
use iron_domain::{Quality, Value};
use iron_drivers::modbus::{Connector, ModbusDriver};
use iron_drivers::Driver;
use iron_edge::{ConnectionPlan, EdgeConfig, Plan, Running, Uplink};
use iron_testkit::modbus::{connect_in_memory, Shared};
use iron_transport::{
    in_process, AlarmEvent, Bus, Clock, Config, DataReceiver, EdgeCommands, EdgeConnector, EdgeSession, Hello, Lane, SessionError,
    Sessions, Trust, PROTOCOL_VERSION,
};
use tokio::io::DuplexStream;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

pub const EDGE: &str = "edge_01";
pub use iron_testkit::time::{at, ms, T0};

pub fn edge_id() -> EdgeId {
    EdgeId::parse(EDGE).unwrap()
}

pub fn areas(names: &[String]) -> Vec<AreaName> {
    names.iter().map(|a| AreaName::parse(a).unwrap()).collect()
}

pub struct PausedClock {
    epoch: i64,
    start: Instant,
    step: AtomicI64,
    pub trust: Trust,
}

impl PausedClock {
    pub fn new() -> Arc<PausedClock> {
        Arc::new(PausedClock { epoch: T0, start: Instant::now(), step: AtomicI64::new(0), trust: Trust::default() })
    }

    pub fn step(&self, ms: i64) {
        self.step.fetch_add(ms, Ordering::SeqCst);
    }
}

impl Clock for PausedClock {
    fn now(&self) -> Timestamp {
        at(self.epoch + i64::try_from((Instant::now() - self.start).as_millis()).unwrap() + self.step.load(Ordering::SeqCst))
    }

    fn trusted(&self) -> Option<bool> {
        self.trust.get()
    }
}

pub fn project(files: &[(&str, &str)]) -> Project {
    let files: Files = files.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect();
    let checked = check(&files);
    assert!(checked.report.is_valid(), "{:?}", checked.report.diagnostics);
    checked.project
}

pub fn modbus_over<C: Connector + Clone>(plan: &ConnectionPlan, connector: C) -> Box<dyn Driver> {
    let settings = plan.connection.settings.modbus().expect("a Modbus connection");
    Box::new(ModbusDriver::new(&plan.alias, &plan.connection, settings, &plan.points, connector))
}

#[derive(Clone)]
pub struct InMemory(pub Shared);

impl Connector for InMemory {
    type Stream = DuplexStream;

    async fn connect(&self) -> io::Result<DuplexStream> {
        connect_in_memory(&self.0).await
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Received {
    pub at: i64,
    pub lane: Lane,
    pub session: u64,
    pub message: DataMessage,
}

#[derive(Clone)]
pub struct Server {
    pub log: Arc<Mutex<Vec<Received>>>,
    gate: Arc<watch::Sender<bool>>,
    acking: Arc<AtomicBool>,
}

impl Server {
    pub fn spawn(mut data: DataReceiver, clock: Arc<dyn Clock>, pace: std::time::Duration) -> Server {
        let log = Arc::new(Mutex::new(Vec::new()));
        let (gate, mut open) = watch::channel(true);
        let acking = Arc::new(AtomicBool::new(true));
        let server = Server { log: log.clone(), gate: Arc::new(gate), acking: acking.clone() };
        tokio::spawn(async move {
            loop {
                if open.wait_for(|o| *o).await.is_err() {
                    return;
                }
                let Some(d) = data.recv().await else { return };
                log.lock().unwrap().push(Received {
                    at: clock.now().epoch_ms(),
                    lane: d.lane,
                    session: d.session,
                    message: d.message.clone(),
                });
                if acking.load(Ordering::SeqCst) {
                    d.ack();
                }
                if !pace.is_zero() {
                    tokio::time::sleep(pace).await;
                }
            }
        });
        server
    }

    pub fn stop_reading(&self) {
        self.gate.send_replace(false);
    }

    pub fn resume_reading(&self) {
        self.gate.send_replace(true);
    }

    pub fn set_acking(&self, on: bool) {
        self.acking.store(on, Ordering::SeqCst);
    }

    pub fn received(&self) -> Vec<Received> {
        self.log.lock().unwrap().clone()
    }

    pub fn samples(&self, tag: &str) -> Vec<(i64, Option<Value>, Quality)> {
        let mut seen: BTreeMap<i64, (Option<Value>, Quality)> = BTreeMap::new();
        for r in self.received() {
            if let DataMessage::Sample(s) = r.message {
                if s.tag == tag {
                    seen.insert(s.ts.epoch_ms() - T0, (s.value, s.quality));
                }
            }
        }
        seen.into_iter().map(|(t, (v, q))| (t, v, q)).collect()
    }

    pub fn sample_messages(&self) -> Vec<SampleMessage> {
        self.received().into_iter().filter_map(|r| if let DataMessage::Sample(s) = r.message { Some(s) } else { None }).collect()
    }

    pub fn alarms(&self) -> Vec<AlarmEvent> {
        let mut out: Vec<AlarmEvent> = Vec::new();
        for r in self.received() {
            if let DataMessage::Alarm(a) = r.message {
                if !out.contains(&a) {
                    out.push(a);
                }
            }
        }
        out
    }

    pub fn gaps(&self) -> Vec<(Lane, GapMarker)> {
        self.received().into_iter().filter_map(|r| if let DataMessage::Gap(g) = r.message { Some((r.lane, g)) } else { None }).collect()
    }
}

#[derive(Clone)]
pub struct Switch {
    inner: EdgeConnector,
    down: Arc<AtomicBool>,
}

impl Switch {
    pub fn new(inner: EdgeConnector) -> Switch {
        Switch { inner, down: Arc::new(AtomicBool::new(false)) }
    }

    pub fn cut(&self) {
        self.down.store(true, Ordering::SeqCst);
        drop(self.inner.connect(hello()));
    }

    pub fn restore(&self) {
        self.down.store(false, Ordering::SeqCst);
    }
}

impl Uplink for Switch {
    fn connect(&self, hello: Hello) -> Result<EdgeSession, SessionError> {
        if self.down.load(Ordering::SeqCst) {
            return Err(SessionError::Ended { edge: hello.edge });
        }
        self.inner.connect(hello)
    }
}

pub fn hello() -> Hello {
    Hello { edge: edge_id(), protocol_version: PROTOCOL_VERSION, config_hash: "h".to_string() }
}

pub struct Site {
    pub server: Server,
    pub switch: Switch,
    pub sessions: Sessions,
    pub edge: Running,
    pub commands: mpsc::UnboundedReceiver<EdgeCommands>,
    pub clock: Arc<PausedClock>,
}

pub struct Options {
    pub areas: Vec<String>,
    pub config: Box<dyn Fn(&mut EdgeConfig)>,
    pub bus: Box<dyn Fn(&mut Config)>,
    pub devices: Vec<(String, Shared)>,
    pub server_pace: std::time::Duration,
    pub hand_off_commands: bool,
}

impl Options {
    pub fn new(areas: &[&str]) -> Options {
        Options {
            areas: areas.iter().map(|a| (*a).to_string()).collect(),
            config: Box::new(|_| {}),
            bus: Box::new(|_| {}),
            devices: Vec::new(),
            server_pace: std::time::Duration::ZERO,
            hand_off_commands: true,
        }
    }
}

pub fn site(project: &Project, options: Options) -> Site {
    let clock = PausedClock::new();
    let mut bus_config = Config::new("site", "h", vec![Ownership { edge: edge_id(), areas: areas(&options.areas) }]);
    (options.bus)(&mut bus_config);
    let Bus { data, edges, sessions, .. } = in_process(bus_config, clock.clone()).unwrap();
    let server = Server::spawn(data, clock.clone(), options.server_pace);
    let switch = Switch::new(edges);
    let mut config = EdgeConfig::new(&edge_id(), areas(&options.areas), "h");
    (options.config)(&mut config);
    let plan = Plan::new(project, &config).unwrap();
    let devices = options.devices;
    let dial = move |m: &ConnectionPlan| {
        let device = devices.iter().find(|(alias, _)| m.alias == alias.as_str()).unwrap_or_else(|| panic!("no device for {}", m.alias));
        modbus_over(m, InMemory(device.1.clone()))
    };
    let (tx, commands) = mpsc::unbounded_channel();
    let sink = options.hand_off_commands.then_some(tx);
    let edge = iron_edge::start(plan, config, clock.clone(), dial, switch.clone(), sink).unwrap();
    Site { server, switch, sessions, edge, commands, clock }
}

pub async fn run_for(ms: u64) {
    tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
}

pub fn start_edge(project: &Project, config: EdgeConfig, switch: &Switch, clock: Arc<PausedClock>) -> Running {
    let plan = Plan::new(project, &config).unwrap();
    let dial = |m: &ConnectionPlan| -> Box<dyn Driver> { panic!("no device for {}", m.alias) };
    iron_edge::start(plan, config, clock, dial, switch.clone(), None).unwrap()
}

pub use iron_testkit::dir::TempDir;
