#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use iron_core::model::Project;
use iron_core::validate::{check, Files};
use iron_domain::alarm_state::Role;
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage, GapMarker, SampleMessage};
use iron_domain::{Quality, Value};
use iron_server::{Actor, AlarmJournal, AlarmView, Entry, Notifier, Server, Store, TagState};
use iron_transport::{in_process, Bus, Config, Delivery, EdgeSession, Hello, Lane, ManualClock, PROTOCOL_VERSION};

pub const T0: i64 = 1_700_000_000_000;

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

pub fn ownership() -> Vec<(String, Vec<String>)> {
    vec![("edge_1".into(), vec!["zone_1".into()]), ("edge_2".into(), vec!["zone_2".into()])]
}

pub fn sample(tag: &str, value: f64, ts: i64) -> DataMessage {
    DataMessage::Sample(SampleMessage {
        tag: tag.into(),
        value: Some(Value::Number(value)),
        quality: Quality::Good,
        ts,
        clock_suspect: false,
    })
}

pub fn flag(tag: &str, value: bool, ts: i64) -> DataMessage {
    DataMessage::Sample(SampleMessage {
        tag: tag.into(),
        value: Some(Value::Bool(value)),
        quality: Quality::Good,
        ts,
        clock_suspect: false,
    })
}

pub fn bad(tag: &str, ts: i64) -> DataMessage {
    DataMessage::Sample(SampleMessage { tag: tag.into(), value: None, quality: Quality::Bad, ts, clock_suspect: false })
}

pub fn suspect(tag: &str, value: f64, ts: i64) -> DataMessage {
    DataMessage::Sample(SampleMessage {
        tag: tag.into(),
        value: Some(Value::Number(value)),
        quality: Quality::Good,
        ts,
        clock_suspect: true,
    })
}

pub fn alarm(tag: &str, name: &str, transition: AlarmTransition, ts: i64) -> DataMessage {
    DataMessage::Alarm(AlarmEvent { tag: tag.into(), alarm: name.into(), transition, ts })
}

pub fn gap(edge: &str, areas: &[&str], from: i64, to: i64, alarm_events_lost: bool) -> DataMessage {
    DataMessage::Gap(GapMarker { edge: edge.into(), areas: areas.iter().map(|a| (*a).to_string()).collect(), from, to, alarm_events_lost })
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
    pub fail: Arc<Mutex<bool>>,
}

impl Store for MemoryStore {
    fn write(&mut self, messages: &[DataMessage]) -> Result<(), String> {
        if *self.fail.lock().unwrap() {
            return Err("disk full".into());
        }
        self.written.lock().unwrap().extend_from_slice(messages);
        Ok(())
    }
}

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> TempDir {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
        let name = format!("iron-server-{}-{}-{nanos}", std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst));
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }

    pub fn path(&self) -> &std::path::Path {
        &self.0
    }

    pub fn db(&self) -> PathBuf {
        self.0.join("alarms.db")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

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
        let clock = Arc::new(ManualClock::new(T0));
        let bus = in_process(Config::new("site", "hash", ownership()), clock.clone()).unwrap();
        let server = Server::new(project, &ownership(), 60_000, journal, clock.clone());
        let recorder = Recorder::default();
        let store = MemoryStore::default();
        server.add_notifier(Box::new(recorder.clone()));
        server.add_store(Box::new(store.clone()));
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
            let hello = Hello { edge: edge.into(), protocol_version: PROTOCOL_VERSION, config_hash: "hash".into() };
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
