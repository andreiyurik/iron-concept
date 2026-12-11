#![allow(dead_code, unused_imports)]

use std::future::Future;
use std::io::Write;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use iron_domain::auth::Role;
use iron_runtime::process_log::{self, LevelFilter, Output};
use iron_runtime::{Options, Site};
use iron_testkit::dir::TempDir;
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;

pub const NOTIFY_TAGS: &str = r#"
plant:
  level:
    source: sim://step:10:90:300ms
    type: float64
    unit: "%"
    scan_rate: 100ms
    range: [0, 100]
    alarms:
      high: { limit: 80, priority: 1, message: "Level high" }
"#;

pub const NOTIFICATIONS: &str = "recipients:
  op:
    telegram: 42
policies:
  critical:
    - notify: [op]
";

pub const TAGS: &str = r#"
plant:
  temperature:
    source: sim://sine:0:100:4s
    type: float64
    unit: "°C"
    description: "Reactor temperature"
    scan_rate: 100ms
    range: [0, 100]
  level:
    source: sim://step:10:90:300ms
    type: float64
    unit: "%"
    scan_rate: 100ms
    range: [0, 100]
    alarms:
      high:
        limit: 80
        priority: 2
        message: "Level high"
  doubled:
    derived: "plant.temperature * 2"
    type: float64
    unit: "°C"
    range: [0, 200]
  pump:
    source: modbus://plc_01/coil/0
    type: bool
"#;

pub fn connections(port: u16) -> String {
    format!("plc_01:\n  host: 127.0.0.1\n  port: {port}\n  timeout: 200ms\n")
}

pub struct Fixture {
    pub root: TempDir,
    pub project: PathBuf,
    pub data: PathBuf,
}

pub fn fixture(what: &str, files: &[(&str, &str)]) -> Fixture {
    let root = TempDir::new(&format!("runtime-{what}"));
    let project = root.join("plant");
    for (rel, text) in files {
        let path = project.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    Fixture { data: root.join("data"), project, root }
}

pub fn plant(what: &str) -> Fixture {
    fixture(what, &[("config/tags/plant.yaml", TAGS), ("config/connections.yaml", &connections(9))])
}

pub fn options(f: &Fixture) -> Options {
    let mut options = Options::new(&f.project);
    options.listen = "127.0.0.1:0".parse().unwrap();
    options.data_dir = Some(f.data.clone());
    options.sim = true;
    options.clock_check = || None;
    options.site_zone = || jiff::tz::TimeZone::posix("UTC0").ok();
    options
}

pub async fn start(f: &Fixture) -> Site {
    iron_runtime::start(options(f)).await.unwrap()
}

pub struct Answer {
    pub status: u16,
    pub head: String,
    pub body: String,
}

impl Answer {
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|e| panic!("not JSON ({e}): {}", self.body))
    }

    pub fn json_or_dropped(&self) -> Value {
        if self.status == 0 && self.body.is_empty() {
            return Value::Null;
        }
        self.json()
    }

    pub fn header(&self, name: &str) -> Option<String> {
        self.head.lines().find_map(|line| {
            let (k, v) = line.split_once(':')?;
            k.trim().eq_ignore_ascii_case(name).then(|| v.trim().to_string())
        })
    }
}

pub fn http_text(host: &str, method: &str, path: &str, headers: &[(&str, &str)], body: Option<&str>) -> String {
    let mut text = format!("{method} {path} HTTP/1.1\r\n");
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("connection")) {
        text.push_str("Connection: close\r\n");
    }
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
        text.push_str(&format!("Host: {host}\r\n"));
    }
    for (k, v) in headers {
        text.push_str(&format!("{k}: {v}\r\n"));
    }
    let body = body.unwrap_or_default();
    text.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
    text
}

pub async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(mut stream: S, text: &str) -> Answer {
    let _ = stream.write_all(text.as_bytes()).await;
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw).await;
    let raw = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    Answer { status, head: head.to_string(), body: body.to_string() }
}

pub async fn request(address: SocketAddr, method: &str, path: &str, headers: &[(&str, &str)], body: Option<&str>) -> Answer {
    let stream = TcpStream::connect(address).await.unwrap();
    exchange(stream, &http_text(&address.to_string(), method, path, headers, body)).await
}

pub async fn get(address: SocketAddr, path: &str) -> Answer {
    request(address, "GET", path, &[], None).await
}

pub async fn post(address: SocketAddr, path: &str, body: &str) -> Answer {
    request(address, "POST", path, &[("Content-Type", "application/json")], Some(body)).await
}

pub async fn eventually<T, F, Fut>(what: &str, mut probe: F) -> T
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Option<T>>,
{
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(found) = probe().await {
            return found;
        }
        assert!(tokio::time::Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

pub async fn current(address: SocketAddr, tag: &str) -> Value {
    get(address, &format!("/api/v1/current?tag={tag}")).await.json_or_dropped()["tags"][tag].clone()
}

pub async fn known(address: SocketAddr, tag: &str) -> Value {
    eventually(tag, || async { Some(current(address, tag).await).filter(|s| !s.is_null()) }).await
}

pub fn exists(path: &Path) -> bool {
    path.exists()
}

pub fn now_ms() -> i64 {
    i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis()).unwrap()
}

#[derive(Clone, Default)]
pub struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Captured {
    pub fn install(secrets: Vec<String>) -> Captured {
        let captured = Captured::default();
        process_log::install(LevelFilter::Trace, Output::Writer(Box::new(captured.clone())), secrets).unwrap();
        captured
    }

    pub fn text(&self) -> String {
        process_log::flush();
        String::from_utf8_lossy(&self.0.lock().unwrap_or_else(PoisonError::into_inner)).into_owned()
    }
}

pub const PASSWORD: &str = "tractor-silo-47";

pub fn add_user(f: &Fixture, name: &str, role: Role) {
    if !f.data.exists() {
        std::fs::create_dir_all(&f.data).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&f.data, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
    }
    iron_auth::Store::open(&f.data.join(iron_auth::AUTH_FILE)).unwrap().add(name, role, PASSWORD).unwrap();
}

pub fn credentials(name: &str, password: &str) -> String {
    format!(r#"{{"user":"{name}","password":"{password}"}}"#)
}

pub fn cookie_of(answer: &Answer) -> String {
    answer
        .header("set-cookie")
        .unwrap_or_else(|| panic!("no cookie: {} {}", answer.head, answer.body))
        .split(';')
        .next()
        .unwrap()
        .to_string()
}

pub async fn login(address: SocketAddr, name: &str) -> String {
    let answer = post(address, "/api/v1/login", &credentials(name, PASSWORD)).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    cookie_of(&answer)
}

pub async fn get_as(address: SocketAddr, cookie: &str, path: &str) -> Answer {
    request(address, "GET", path, &[("Cookie", cookie)], None).await
}

pub async fn post_as(address: SocketAddr, cookie: &str, path: &str, body: &str) -> Answer {
    request(address, "POST", path, &[("Content-Type", "application/json"), ("Cookie", cookie)], Some(body)).await
}

pub fn plant_alarms(listed: &Value) -> Value {
    let configured =
        listed["alarms"].as_array().into_iter().flatten().filter(|a| !a["tag"].as_str().is_some_and(|t| t.starts_with("_iron.")));
    Value::Array(configured.cloned().collect())
}
