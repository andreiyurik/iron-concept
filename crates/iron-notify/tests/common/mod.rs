#![allow(dead_code, unused_imports)]

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iron_config::model::Project;
use iron_domain::alarm_state::Action;
use iron_domain::auth::{Actor, Role};
use iron_domain::path::{AreaName, EdgeId, TagPath};
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage, GapMarker};
use iron_domain::{Quality, Value};
use iron_notify::{Channel, Dispatch, Hook, Ping, Settings, Telegram, Timeouts};
use iron_server::{AlarmJournal, Entry, Notifier, TagState};

pub use iron_testkit::time::{at, ms, HOUR, MINUTE, SECOND, T0};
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
    let mut files = iron_config::Files::new();
    files.insert("config/tags/zone_1.yaml".into(), TAGS.into());
    files.insert("config/notifications.yaml".into(), notifications.into());
    let checked = iron_config::check(&files);
    assert!(checked.report.is_valid(), "{:#?}", checked.report.diagnostics);
    checked.project
}

pub use iron_testkit::dir::TempDir;

pub const DB: &str = "notify.db";

pub use iron_testkit::telegram::{closed_port, FakeTelegram, Reply, Request};

pub fn timeouts() -> Timeouts {
    Timeouts { connect: Duration::from_secs(60), total: Duration::from_secs(60) }
}

pub fn telegram(base: &str) -> Box<dyn Channel> {
    Box::new(Telegram::new(base, Some(TOKEN.to_string()), timeouts(), false))
}

pub fn telegram_for_a_bot_that_hangs(base: &str) -> Box<dyn Channel> {
    let soon = Timeouts { total: Duration::from_secs(3), ..timeouts() };
    Box::new(Telegram::new(base, Some(TOKEN.to_string()), soon, false))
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
        let journal = AlarmJournal::open(&dir.join("journal.db"), &project).unwrap();
        let dispatch = Dispatch::open(&dir.join(DB), &project, vec![channel], ping, settings).unwrap();
        let hook = dispatch.hook();
        Site { dir, project, journal, dispatch, hook, settings }
    }

    pub fn reopen(&mut self, channel: Box<dyn Channel>) {
        self.dispatch = Dispatch::open(&self.dir.join(DB), &self.project, vec![channel], None, self.settings).unwrap();
        self.hook = self.dispatch.hook();
    }

    pub fn tell(&mut self, entries: &[Entry], value: Option<f64>) {
        let state = value.map(|v| TagState { value: Some(Value::Number(v)), quality: Quality::Good, ts: at(T0), clock_suspect: false });
        for entry in entries {
            self.hook.notify(entry, None, state.as_ref());
        }
    }

    pub fn event(&mut self, alarm: &str, transition: AlarmTransition, ts: i64, now: i64, value: Option<f64>) -> Vec<Entry> {
        let message = DataMessage::Alarm(AlarmEvent { tag: temp(), alarm: alarm.into(), transition, ts: at(ts) });
        let entries = self.journal.apply(&[message], &[], at(now)).unwrap();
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
        let entries = self.journal.act(&temp(), alarm, &action, &actor("ana"), at(now)).unwrap();
        self.tell(&entries, None);
        entries
    }

    pub fn lost(&mut self, now: i64) -> Vec<Entry> {
        let gap = GapMarker {
            edge: EdgeId::parse("edge_1").unwrap(),
            areas: vec![AreaName::parse("zone_1").unwrap()],
            from: at(now - MINUTE),
            to: at(now - 1),
            alarm_events_lost: true,
        };
        let entries = self.journal.apply(&[DataMessage::Gap(gap)], &[], at(now)).unwrap();
        self.tell(&entries, None);
        entries
    }

    pub fn pump(&mut self, now: i64) {
        self.dispatch.pump(at(now)).unwrap();
    }

    pub fn next_wake(&self, now: i64) -> Option<i64> {
        self.dispatch.next_wake(at(now)).map(|t| t.epoch_ms())
    }
}

pub fn temp() -> TagPath {
    TagPath::parse("zone_1.temp").unwrap()
}

pub fn at_path(path: &Path) -> String {
    path.display().to_string()
}
