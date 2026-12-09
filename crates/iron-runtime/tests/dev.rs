mod common;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{connections, eventually, fixture, get, known, now_ms, post, Fixture, TAGS};
use futures_util::{SinkExt, StreamExt};
use iron_runtime::dev::{self, Dev, Event, Events};
use iron_runtime::Options;
use serde_json::{json, Value};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

type Socket = WebSocketStream<TcpStream>;

const STANDING: &str = r#"
plant:
  level:
    source: modbus://plc_01/holding/0
    simulate: "step:90:90:1s"
    type: float64
    unit: "%"
    scan_rate: 100ms
    range: [0, 100]
    alarms:
      high:
        limit: 80
        priority: 2
        message: "Level high"
  temperature:
    source: sim://sine:0:100:4s
    type: float64
    unit: "°C"
    scan_rate: 100ms
    range: [0, 100]
"#;

fn recorder() -> (Events, Arc<Mutex<Vec<Event>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    (Arc::new(move |event: &Event| kept.lock().unwrap().push(event.clone())), seen)
}

fn options(f: &Fixture) -> Options {
    let mut options = Options::new(&f.project);
    options.listen = "127.0.0.1:0".parse().unwrap();
    options.data_dir = Some(f.data.clone());
    options
}

async fn start(f: &Fixture) -> (Dev, Arc<Mutex<Vec<Event>>>) {
    let (events, seen) = recorder();
    (dev::start(options(f), events).await.unwrap(), seen)
}

fn write(f: &Fixture, text: &str) {
    std::fs::write(f.project.join("config/tags/plant.yaml"), text).unwrap();
}

fn applied(seen: &Arc<Mutex<Vec<Event>>>) -> usize {
    seen.lock().unwrap().iter().filter(|e| matches!(e, Event::Applied { .. })).count()
}

async fn status(address: SocketAddr) -> Value {
    get(address, "/api/v1/dev").await.json()
}

async fn status_until(address: SocketAddr, what: &str, wanted: impl Fn(&Value) -> bool) -> Value {
    eventually(what, || async {
        let now = status(address).await;
        wanted(&now).then_some(now)
    })
    .await
}

async fn connect(address: SocketAddr) -> Socket {
    let stream = TcpStream::connect(address).await.unwrap();
    tokio_tungstenite::client_async(format!("ws://{address}/api/v1/ws"), stream).await.unwrap().0
}

async fn next(ws: &mut Socket) -> Option<Message> {
    tokio::time::timeout(Duration::from_secs(10), ws.next()).await.expect("a frame within 10 s").and_then(Result::ok)
}

async fn message(ws: &mut Socket) -> Value {
    loop {
        match next(ws).await {
            Some(Message::Text(text)) => return serde_json::from_str(text.as_str()).unwrap(),
            Some(Message::Ping(_) | Message::Pong(_)) => {}
            other => panic!("expected a JSON message, got {other:?}"),
        }
    }
}

async fn close_code(ws: &mut Socket) -> u16 {
    loop {
        match next(ws).await {
            Some(Message::Close(Some(frame))) => return u16::from(frame.code),
            Some(Message::Close(None)) | None => return 0,
            Some(_) => {}
        }
    }
}

async fn alarm_state(address: SocketAddr) -> String {
    get(address, "/api/v1/alarms").await.json()["alarms"][0]["state"].as_str().unwrap_or_default().to_string()
}

fn described(text: &str, description: &str) -> String {
    text.replace("\"Reactor temperature\"", &format!("\"{description}\""))
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cli_007_req_drv_031_dev_is_the_sim_site_reading_simulate_with_set_first_and_no_device_dialed() {
    let device = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = device.local_addr().unwrap().port();
    let tags =
        TAGS.replace("    source: modbus://plc_01/coil/0\n", "    source: modbus://plc_01/coil/0\n    simulate: \"step:true:true:1s\"\n");
    let tags = format!("{tags}  valve:\n    source: modbus://plc_01/coil/1\n    simulate: \"step:true:true:1s\"\n    type: bool\n");
    let f = fixture("dev-sim", &[("config/tags/plant.yaml", &tags), ("config/connections.yaml", &connections(port))]);
    let mut o = options(&f);
    o.data_dir = None;
    o.sets = vec!["plant.valve=step:false:false:1s".to_string()];
    let (events, _) = recorder();
    let dev = dev::start(o, events).await.unwrap();
    let a = dev.address;
    assert_eq!(known(a, "plant.pump").await["value"], json!(true), "the device tag reads its simulate generator");
    assert_eq!(known(a, "plant.valve").await["value"], json!(false), "--set takes precedence over simulate");
    let dialed = tokio::time::timeout(Duration::from_secs(2), device.accept()).await.is_ok();
    assert!(!dialed, "iron dev opened a device connection");
    assert_eq!(dev.data_dir, f.project.join(".iron"), "the data directory defaults to .iron/ in the project");
    assert_eq!(std::fs::read_to_string(f.project.join(".iron/.gitignore")).unwrap(), "*\n");
    assert!(f.project.join(".iron").join(iron_runtime::HISTORIAN_FILE).exists());
    dev.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cli_008_req_cfg_001_a_valid_save_is_applied_in_process_once_per_burst_and_history_is_kept() {
    let f = fixture("dev-apply", &[("config/tags/plant.yaml", TAGS), ("config/connections.yaml", &connections(9))]);
    let (dev, seen) = start(&f).await;
    let a = dev.address;
    known(a, "plant.temperature").await;
    let (before, stored_before) = eventually("stored samples", || async {
        let before = now_ms();
        let items = get(a, &format!("/api/v1/history?tag=plant.temperature&from={}&to={before}", before - 60_000)).await.json()["items"]
            .as_array()
            .map_or(0, Vec::len);
        (items >= 3).then_some((before, items))
    })
    .await;
    let mut ws = connect(a).await;
    assert_eq!(message(&mut ws).await["type"], "hello");
    let first = message(&mut ws).await;
    assert_eq!((first["type"].clone(), first["generation"].clone(), first["status"].clone()), (json!("dev"), json!(1), json!("ok")));

    for step in ["Draft one", "Draft two", "Edited live"] {
        write(&f, &described(TAGS, step));
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(close_code(&mut ws).await, 1012, "a reload closes the live feed with 1012");
    let now = status_until(a, "generation 2", |s| s["generation"] == 2).await;
    assert_eq!(now["status"], "ok");
    let tags = get(a, "/api/v1/tags").await.json();
    let temperature = tags["tags"].as_array().unwrap().iter().find(|t| t["path"] == "plant.temperature").unwrap().clone();
    assert_eq!(temperature["description"], "Edited live", "the same address serves the new configuration");
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(applied(&seen), 1, "a burst of saves is one reload: {:?}", seen.lock().unwrap());
    assert_eq!(status(a).await["generation"], 2);

    let after = get(a, &format!("/api/v1/history?tag=plant.temperature&from={}&to={before}", before - 60_000)).await.json();
    assert!(after["items"].as_array().unwrap().len() >= stored_before, "history stored before the reload is kept");
    known(a, "plant.temperature").await;
    let mut ws = connect(a).await;
    assert_eq!(message(&mut ws).await["type"], "hello");
    assert_eq!(message(&mut ws).await["generation"], 2, "a new client sees the running generation");
    dev.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cli_009_an_invalid_save_is_not_applied_and_its_diagnostics_are_published_until_fixed() {
    let f = fixture("dev-invalid", &[("config/tags/plant.yaml", TAGS), ("config/connections.yaml", &connections(9))]);
    let mut o = options(&f);
    o.sets = vec!["plant.pump=cycle:200ms:true:false".to_string()];
    let (events, seen) = recorder();
    let dev = dev::start(o, events).await.unwrap();
    let a = dev.address;
    known(a, "plant.temperature").await;
    let mut ws = connect(a).await;
    assert_eq!(message(&mut ws).await["type"], "hello");
    assert_eq!(message(&mut ws).await["status"], "ok");

    write(&f, &TAGS.replace("limit: 80", "limit: 180"));
    let pushed = loop {
        let m = message(&mut ws).await;
        if m["type"] == "dev" {
            break m;
        }
    };
    assert_eq!((pushed["status"].clone(), pushed["generation"].clone()), (json!("invalid"), json!(1)));
    let diagnostic = &pushed["diagnostics"][0];
    assert_eq!(diagnostic["code"], "IRON-E042");
    assert_eq!(diagnostic["location"]["file"], "config/tags/plant.yaml");
    assert!(diagnostic["location"]["line"].as_u64().unwrap() > 0);
    assert!(!diagnostic["hint"].as_str().unwrap().is_empty());
    assert_eq!(status(a).await, {
        let mut s = pushed.clone();
        s.as_object_mut().unwrap().remove("type");
        s
    });
    let level = get(a, "/api/v1/tags").await.json();
    let alarm = level["tags"].as_array().unwrap().iter().find(|t| t["path"] == "plant.level").unwrap()["alarms"].clone();
    assert_eq!(alarm.as_array().unwrap().len(), 1, "the running configuration is untouched");
    known(a, "plant.temperature").await;

    write(&f, &TAGS.replace("  pump:\n    source: modbus://plc_01/coil/0\n    type: bool\n", ""));
    let refused = status_until(a, "a refusal", |s| s["status"] == "refused").await;
    assert!(refused["message"].as_str().unwrap().contains("--set plant.pump"), "{refused}");
    assert_eq!(refused["generation"], 1);

    write(&f, TAGS);
    let fixed = status_until(a, "the fix", |s| s["status"] == "ok").await;
    assert_eq!(fixed["generation"], 1, "restoring the running files needs no reload");
    assert_eq!(applied(&seen), 0);
    assert!(seen.lock().unwrap().contains(&Event::Restored));
    dev.shutdown().await.unwrap();
}

async fn acknowledged_active(a: SocketAddr) {
    eventually("the level alarm", || async { (alarm_state(a).await == "UNACK_ACTIVE").then_some(()) }).await;
    let answer = post(a, "/api/v1/alarms/plant.level/high/acknowledge", "{}").await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert_eq!(alarm_state(a).await, "ACK_ACTIVE");
}

async fn reload(f: &Fixture, a: SocketAddr, text: &str, generation: u64) {
    write(f, text);
    status_until(a, "the reload", |s| s["generation"] == generation).await;
    known(a, "plant.level").await;
    tokio::time::sleep(Duration::from_millis(600)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cfg_003_req_cfg_011_req_edg_034_alarm_state_survives_a_reload_and_follows_the_new_definition() {
    let f = fixture("dev-alarm", &[("config/tags/plant.yaml", STANDING), ("config/connections.yaml", &connections(9))]);
    let (dev, _) = start(&f).await;
    let a = dev.address;
    acknowledged_active(a).await;

    reload(&f, a, &STANDING.replace("unit: \"°C\"", "unit: \"K\""), 2).await;
    assert_eq!(alarm_state(a).await, "ACK_ACTIVE", "an unchanged alarm keeps its state and is not annunciated again");

    reload(&f, a, &STANDING.replace("limit: 80", "limit: 85"), 3).await;
    assert_eq!(alarm_state(a).await, "ACK_ACTIVE", "a changed alarm whose condition still holds keeps its acknowledgment");

    reload(&f, a, &STANDING.replace("limit: 80", "limit: 95"), 4).await;
    let cleared = eventually("RTN", || async { Some(alarm_state(a).await).filter(|s| s == "NORMAL") }).await;
    assert_eq!(cleared, "NORMAL", "a changed alarm whose condition no longer holds returns to normal");
    dev.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cli_009_a_project_with_errors_at_start_is_refused_like_iron_server() {
    let f = fixture("dev-broken", &[("config/tags/plant.yaml", &TAGS.replace("limit: 80", "limit: 180"))]);
    let (events, _) = recorder();
    match dev::start(options(&f), events).await {
        Err(e) => assert_eq!(e.exit_code(), 1, "{e}"),
        Ok(_) => panic!("an invalid project started"),
    }
    assert!(!Path::new(&f.data).exists(), "nothing was created");
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_015_the_dev_status_is_served_under_iron_dev_only() {
    let f = fixture("dev-api", &[("config/tags/plant.yaml", TAGS), ("config/connections.yaml", &connections(9))]);
    let site = common::start(&f).await;
    let answer = get(site.address, "/api/v1/dev").await;
    assert_eq!((answer.status, answer.json()["error"]["code"].clone()), (404, json!("not_found")));
    let mut ws = connect(site.address).await;
    assert_eq!(message(&mut ws).await["type"], "hello");
    ws.send(Message::text(json!({ "type": "subscribe", "tags": ["plant.temperature"] }).to_string())).await.unwrap();
    assert_eq!(message(&mut ws).await["type"], "snapshot", "iron server sends no dev message");
    site.shutdown().await.unwrap();

    let (dev, _) = start(&f).await;
    let answer = get(dev.address, "/api/v1/dev").await;
    assert_eq!(answer.status, 200);
    let body = answer.json();
    let keys: Vec<&String> = body.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["config", "diagnostics", "generation", "message", "status"]);
    assert_eq!(body["config"].as_str().unwrap(), dev.status().config);
    dev.shutdown().await.unwrap();
}
