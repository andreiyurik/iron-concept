#![allow(dead_code, unused_imports)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use iron_config::model::Project;
use iron_config::{check, Files};
use iron_domain::auth::{Actor, Role};
use iron_domain::path::{AreaName, EdgeId, TagPath};
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage, GapMarker, Ownership, SampleMessage};
use iron_domain::{Quality, Value};
use iron_server::{AlarmJournal, AlarmView, Entry, Notifier, Server, Store, StoreError, TagState};
use iron_transport::{in_process, Bus, Config, Delivery, EdgeSession, Hello, Lane, ManualClock, PROTOCOL_VERSION};

pub const TAGS: &str = r#"
zone_1:
  temp:
    source: modbus://plc_1/holding/0
    type: float32
    range: [0, 100]
    alarms:
      high:
        limit: 80
        priority: 2
        message: "Zone 1 hot"
        cause: "Vent stuck closed"
        consequence: "Crop stress above 85"
        operator_action: "Open the vent by hand"
      high_high:
        limit: 95
        priority: 1
        message: "Zone 1 very hot"
  flow:
    source: modbus://plc_1/holding/2
    type: float32
    range: [0, 50]
    alarms:
      low:
        limit: 5
        priority: 3
        message: "Low flow"
        suppressed_when: "zone_1.pump_running == false"
  pump_running:
    source: modbus://plc_1/coil/0
    type: bool
  local_sum:
    derived: "zone_1.temp + zone_1.flow"
    type: float64
    range: [0, 200]
  spread:
    derived: "zone_1.temp - zone_2.temp"
    type: float64
    deadband: 1
    range: [-50, 50]
    alarms:
      high:
        limit: 10
        priority: 2
        message: "Zones diverge"
  spread_doubled:
    derived: "zone_1.spread * 2"
    type: float64
    range: [-100, 100]
zone_2:
  temp:
    source: modbus://plc_2/holding/0
    type: float32
    range: [0, 100]
"#;

pub fn project_of(tags: &str) -> Project {
    let files: Files = [("config/tags/site.yaml".to_string(), tags.to_string())].into_iter().collect();
    let checked = check(&files);
    assert!(checked.report.is_valid(), "{:?}", checked.report.diagnostics);
    checked.project
}

pub fn project() -> Project {
    project_of(TAGS)
}

pub fn path(tag: &str) -> TagPath {
    TagPath::parse(tag).unwrap()
}

pub fn edge_id(edge: &str) -> EdgeId {
    EdgeId::parse(edge).unwrap()
}

pub fn area(area: &str) -> AreaName {
    AreaName::parse(area).unwrap()
}

pub fn ownership() -> Vec<Ownership> {
    vec![
        Ownership { edge: edge_id("edge_1"), areas: vec![area("zone_1")] },
        Ownership { edge: edge_id("edge_2"), areas: vec![area("zone_2")] },
    ]
}

pub fn sample(tag: &str, value: f64, ts: i64) -> DataMessage {
    DataMessage::Sample(SampleMessage {
        tag: path(tag),
        value: Some(Value::Number(value)),
        quality: Quality::Good,
        ts: at(ts),
        clock_suspect: false,
    })
}

pub fn flag(tag: &str, value: bool, ts: i64) -> DataMessage {
    DataMessage::Sample(SampleMessage {
        tag: path(tag),
        value: Some(Value::Bool(value)),
        quality: Quality::Good,
        ts: at(ts),
        clock_suspect: false,
    })
}

pub fn bad(tag: &str, ts: i64) -> DataMessage {
    DataMessage::Sample(SampleMessage { tag: path(tag), value: None, quality: Quality::Bad, ts: at(ts), clock_suspect: false })
}

pub fn suspect(tag: &str, value: f64, ts: i64) -> DataMessage {
    DataMessage::Sample(SampleMessage {
        tag: path(tag),
        value: Some(Value::Number(value)),
        quality: Quality::Good,
        ts: at(ts),
        clock_suspect: true,
    })
}

pub fn alarm(tag: &str, name: &str, transition: AlarmTransition, ts: i64) -> DataMessage {
    DataMessage::Alarm(AlarmEvent { tag: path(tag), alarm: name.into(), transition, ts: at(ts) })
}

pub fn gap(edge: &str, areas: &[&str], from: i64, to: i64, alarm_events_lost: bool) -> DataMessage {
    DataMessage::Gap(GapMarker {
        edge: edge_id(edge),
        areas: areas.iter().map(|a| area(a)).collect(),
        from: at(from),
        to: at(to),
        alarm_events_lost,
    })
}

pub fn actor(identity: &str, role: Role) -> Actor {
    Actor { identity: identity.into(), role }
}

pub type Notified = (Entry, Option<AlarmView>, Option<TagState>);

#[derive(Clone, Default)]
pub struct Recorder {
    pub entries: Arc<Mutex<Vec<Notified>>>,
}

impl Notifier for Recorder {
    fn notify(&mut self, entry: &Entry, alarm: Option<&AlarmView>, value: Option<&TagState>) {
        self.entries.lock().unwrap().push((entry.clone(), alarm.cloned(), value.copied()));
    }
}

impl Recorder {
    pub fn take(&self) -> Vec<Notified> {
        std::mem::take(&mut *self.entries.lock().unwrap())
    }
}

#[derive(Clone, Default)]
pub struct MemoryStore {
    pub written: Arc<Mutex<Vec<DataMessage>>>,
    pub fail: Arc<Mutex<Option<StoreError>>>,
    pub open: Arc<Mutex<Vec<GapMarker>>>,
    pub fail_open_gaps: Arc<Mutex<Option<StoreError>>>,
}

impl MemoryStore {
    pub fn fail_with(&self, error: Option<StoreError>) {
        *self.fail.lock().unwrap() = error;
    }
}

impl Store for MemoryStore {
    fn write(&mut self, messages: &[DataMessage]) -> Result<(), StoreError> {
        if let Some(error) = self.fail.lock().unwrap().clone() {
            return Err(error);
        }
        self.written.lock().unwrap().extend_from_slice(messages);
        self.open.lock().unwrap().clear();
        Ok(())
    }

    fn open_gaps(&self) -> Result<Vec<GapMarker>, StoreError> {
        Ok(self.open.lock().unwrap().clone())
    }

    fn store_open_gaps(&mut self, gaps: &[GapMarker]) -> Result<(), StoreError> {
        if let Some(error) = self.fail_open_gaps.lock().unwrap().clone() {
            return Err(error);
        }
        self.open.lock().unwrap().extend_from_slice(gaps);
        Ok(())
    }
}

pub use iron_testkit::dir::TempDir;
pub use iron_testkit::time::{at, ms, T0};

pub const DB: &str = "alarms.db";

pub struct Harness {
    pub clock: Arc<ManualClock>,
    pub server: Server,
    pub bus: Bus,
    pub sessions: BTreeMap<String, EdgeSession>,
    pub recorder: Recorder,
    pub store: MemoryStore,
}

impl Harness {
    pub fn new(project: &Project, journal: AlarmJournal) -> Harness {
        let clock = Arc::new(ManualClock::new(at(T0)));
        let bus = in_process(Config::new("site", "hash", ownership()), clock.clone()).unwrap();
        let server = Server::new(project, &ownership(), ms(60_000), journal, clock.clone());
        let recorder = Recorder::default();
        let store = MemoryStore::default();
        server.add_notifier(Box::new(recorder.clone()));
        server.add_store(Box::new(store.clone())).unwrap();
        Harness { clock, server, bus, sessions: BTreeMap::new(), recorder, store }
    }

    pub fn in_memory() -> Harness {
        let project = project();
        let journal = AlarmJournal::open_in_memory(&project).unwrap();
        Harness::new(&project, journal)
    }

    pub fn deliver(&mut self, edge: &str, messages: Vec<DataMessage>) -> Vec<Delivery> {
        let live = self.sessions.get(edge).is_some_and(|s| s.heartbeat.beat().is_ok());
        if !live {
            let hello = Hello { edge: edge_id(edge), protocol_version: PROTOCOL_VERSION, config_hash: "hash".into() };
            self.sessions.insert(edge.into(), self.bus.edges.connect(hello).unwrap());
        }
        let session = &self.sessions[edge];
        for m in messages {
            session.data.try_send(Lane::Live, m).unwrap();
        }
        std::iter::from_fn(|| self.bus.data.try_recv()).collect()
    }

    pub fn ingest(&mut self, edge: &str, messages: Vec<DataMessage>) {
        let batch = self.deliver(edge, messages);
        self.server.ingest(&batch).unwrap();
    }

    pub fn acks(&mut self, edge: &str) -> Vec<u64> {
        let session = self.sessions.get_mut(edge).unwrap();
        std::iter::from_fn(|| session.data.try_ack()).collect()
    }
}
