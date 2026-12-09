#![allow(dead_code)]

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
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
use serde_json::Value as Json;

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

#[derive(Debug, Clone)]
pub enum Reply {
    Ok,
    Status(u16, String),
    Hang,
    Close,
}

#[derive(Debug, Clone)]
pub struct Request {
    pub path: String,
    pub body: Json,
}

impl Request {
    pub fn chat(&self) -> String {
        match &self.body["chat_id"] {
            Json::String(s) => s.clone(),
            other => other.to_string(),
        }
    }

    pub fn text(&self) -> String {
        self.body["text"].as_str().unwrap_or_default().to_string()
    }
}

pub struct FakeTelegram {
    pub addr: SocketAddr,
    requests: Arc<Mutex<Vec<Request>>>,
    script: Arc<Mutex<VecDeque<Reply>>>,
    reject: Arc<Mutex<Option<String>>>,
    stop: Arc<AtomicBool>,
}

impl FakeTelegram {
    pub fn start() -> FakeTelegram {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let script = Arc::new(Mutex::new(VecDeque::new()));
        let reject = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let (r, s, rj, st) = (requests.clone(), script.clone(), reject.clone(), stop.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if st.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                let (r, s, rj, st) = (r.clone(), s.clone(), rj.clone(), st.clone());
                std::thread::spawn(move || serve(stream, &r, &s, &rj, &st));
            }
        });
        FakeTelegram { addr, requests, script, reject, stop }
    }

    pub fn base(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn reply(&self, reply: Reply) {
        self.script.lock().unwrap().push_back(reply);
    }

    pub fn reject_containing(&self, text: &str) {
        *self.reject.lock().unwrap() = Some(text.to_string());
    }

    pub fn clear(&self) {
        self.script.lock().unwrap().clear();
    }

    pub fn take(&self) -> Vec<Request> {
        std::mem::take(&mut *self.requests.lock().unwrap())
    }

    pub fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

impl Drop for FakeTelegram {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
    }
}

fn serve(
    stream: TcpStream,
    requests: &Mutex<Vec<Request>>,
    script: &Mutex<VecDeque<Reply>>,
    reject: &Mutex<Option<String>>,
    stop: &AtomicBool,
) {
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);
    loop {
        let mut start = String::new();
        if reader.read_line(&mut start).unwrap_or(0) == 0 {
            return;
        }
        let path = start.split_whitespace().nth(1).unwrap_or_default().to_string();
        let mut length = 0usize;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse().unwrap_or(0);
                }
            }
        }
        let mut body = vec![0; length];
        if reader.read_exact(&mut body).is_err() {
            return;
        }
        let body: Json = serde_json::from_slice(&body).unwrap_or(Json::Null);
        let rejected = reject.lock().unwrap().as_ref().is_some_and(|r| body["text"].as_str().unwrap_or_default().contains(r.as_str()));
        requests.lock().unwrap().push(Request { path: path.clone(), body });
        let reply = if rejected {
            Reply::Status(400, "{\"ok\":false,\"error_code\":400,\"description\":\"Bad Request: message is too long\"}".into())
        } else {
            script.lock().unwrap().pop_front().unwrap_or(Reply::Ok)
        };
        let (status, text) = match reply {
            Reply::Ok => (200, r#"{"ok":true,"result":{"message_id":1}}"#.to_string()),
            Reply::Status(status, text) => (status, text),
            Reply::Hang => {
                while !stop.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(20));
                }
                return;
            }
            Reply::Close => return,
        };
        let response = format!(
            "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{text}",
            text.len()
        );
        if writer.write_all(response.as_bytes()).is_err() {
            return;
        }
    }
}

pub fn closed_port() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    format!("http://{addr}")
}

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
