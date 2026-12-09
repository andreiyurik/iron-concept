#![allow(dead_code, unused_imports)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iron_core::model::Project;
use iron_domain::alarm_state::{Action, Role};
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage, GapMarker};
use iron_domain::{Quality, Value};
use iron_notify::{Channel, Dispatch, Hook, Ping, Settings, Telegram, Timeouts};
use iron_server::{Actor, AlarmJournal, Entry, Notifier, TagState};

pub const T0: i64 = 1_700_000_000_000;
pub const SECOND: i64 = 1_000;
pub const MINUTE: i64 = 60_000;
pub const HOUR: i64 = 3_600_000;
pub const TOKEN: &str = "123456789:AAHsecret-token-VALUE_xyz";

pub const TAGS: &str = "zone_1:
  temp:
    source: \"modbus://10.0.0.5/holding/0\"
    type: float32
    range: [0, 200]
    alarms:
      high: { limit: 180, priority: 1, message: \"Too hot: <b>vent</b> & \\\"cool\\\" now\" }
      low: { limit: 5, priority: 2, message: \"Too cold\" }
      low_low: { limit: 2, priority: 3, message: \"Freezing\" }
";

pub const NOTIFICATIONS: &str = "recipients:
  op:
    telegram: 42
  boss:
    telegram: -100777
policies:
  critical:
    - notify: [op]
    - after: 5m
      notify: [boss]
  high:
    - notify: [op]
    - after: 10m
      notify: [boss]
";

pub fn project(notifications: &str) -> Project {
    let mut files = iron_core::Files::new();
    files.insert("config/tags/zone_1.yaml".into(), TAGS.into());
    files.insert("config/notifications.yaml".into(), notifications.into());
    let checked = iron_core::check(&files);
    assert!(checked.report.is_valid(), "{:#?}", checked.report.diagnostics);
    checked.project
}

static DIRS: AtomicU64 = AtomicU64::new(0);

pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(name: &str) -> TempDir {
        let n = DIRS.fetch_add(1, Ordering::SeqCst);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or_default();
        let dir = std::env::temp_dir().join(format!("iron-notify-{name}-{}-{n}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    pub fn db(&self) -> PathBuf {
        self.0.join("notify.db")
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut all = Vec::new();
        for entry in std::fs::read_dir(&self.0).unwrap() {
            all.extend(std::fs::read(entry.unwrap().path()).unwrap_or_default());
        }
        all
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub use iron_testkit::telegram::{closed_port, FakeTelegram, Reply, Request};

pub fn timeouts() -> Timeouts {
    Timeouts { connect: Duration::from_secs(2), total: Duration::from_millis(300) }
}

pub fn telegram(base: &str) -> Box<dyn Channel> {
    Box::new(Telegram::new(base, Some(TOKEN.to_string()), timeouts(), false))
}

#[derive(Clone, Default)]
pub struct CountingPing {
    pub calls: Arc<Mutex<Vec<bool>>>,
    pub fail: Arc<AtomicBool>,
}

impl Ping for CountingPing {
    fn ping(&mut self) -> Result<(), String> {
        let fail = self.fail.load(Ordering::SeqCst);
        self.calls.lock().unwrap().push(!fail);
        if fail {
            Err("HTTP 503".into())
        } else {
            Ok(())
        }
    }
}

pub fn actor(identity: &str) -> Actor {
    Actor { identity: identity.into(), role: Role::Operator }
}

pub struct Site {
    pub dir: TempDir,
    pub project: Project,
    pub journal: AlarmJournal,
    pub dispatch: Dispatch,
    pub hook: Hook,
    pub settings: Settings,
}

impl Site {
    pub fn new(name: &str, notifications: &str, channel: Box<dyn Channel>, settings: Settings) -> Site {
        Site::with_ping(name, notifications, channel, None, settings)
    }

    pub fn with_ping(name: &str, notifications: &str, channel: Box<dyn Channel>, ping: Option<Box<dyn Ping>>, settings: Settings) -> Site {
        let dir = TempDir::new(name);
        let project = project(notifications);
        let journal = AlarmJournal::open(&dir.0.join("journal.db"), &project).unwrap();
        let dispatch = Dispatch::open(&dir.db(), &project, vec![channel], ping, settings).unwrap();
        let hook = dispatch.hook();
        Site { dir, project, journal, dispatch, hook, settings }
    }

    pub fn reopen(&mut self, channel: Box<dyn Channel>) {
        self.dispatch = Dispatch::open(&self.dir.db(), &self.project, vec![channel], None, self.settings).unwrap();
        self.hook = self.dispatch.hook();
    }

    pub fn tell(&mut self, entries: &[Entry], value: Option<f64>) {
        let state = value.map(|v| TagState { value: Some(Value::Number(v)), quality: Quality::Good, ts: T0, clock_suspect: false });
        for entry in entries {
            self.hook.notify(entry, None, state.as_ref());
        }
    }

    pub fn event(&mut self, alarm: &str, transition: AlarmTransition, ts: i64, now: i64, value: Option<f64>) -> Vec<Entry> {
        let message = DataMessage::Alarm(AlarmEvent { tag: "zone_1.temp".into(), alarm: alarm.into(), transition, ts });
        let entries = self.journal.apply(&[message], &[], now).unwrap();
        self.tell(&entries, value);
        entries
    }

    pub fn active(&mut self, alarm: &str, now: i64) -> Vec<Entry> {
        self.event(alarm, AlarmTransition::Active, now, now, Some(181.5))
    }

    pub fn rtn(&mut self, alarm: &str, now: i64) -> Vec<Entry> {
        self.event(alarm, AlarmTransition::Rtn, now, now, Some(170.0))
    }

    pub fn act(&mut self, alarm: &str, action: Action, now: i64) -> Vec<Entry> {
        let entries = self.journal.act("zone_1.temp", alarm, &action, &actor("ana"), now).unwrap();
        self.tell(&entries, None);
        entries
    }

    pub fn lost(&mut self, now: i64) -> Vec<Entry> {
        let gap =
            GapMarker { edge: "edge_1".into(), areas: vec!["zone_1".into()], from: now - MINUTE, to: now - 1, alarm_events_lost: true };
        let entries = self.journal.apply(&[DataMessage::Gap(gap)], &[], now).unwrap();
        self.tell(&entries, None);
        entries
    }

    pub fn pump(&mut self, now: i64) {
        self.dispatch.pump(now).unwrap();
    }
}

pub fn at_path(path: &Path) -> String {
    path.display().to_string()
}
