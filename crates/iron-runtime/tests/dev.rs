mod common;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{connections, eventually, fixture, get, known, now_ms, plant_alarms, post, Fixture, TAGS};
use futures_util::{SinkExt, StreamExt};
use std::sync::atomic::{AtomicUsize, Ordering};

use iron_domain::alarm_state::{Action, Change};
use iron_domain::auth::{Actor, Role};
use iron_domain::history::{InForce, Item, Retention};
use iron_domain::path::TagPath;
use iron_domain::transport::{AlarmTransition, DataMessage, SampleMessage};
use iron_domain::{Quality, Value as DomainValue};
use iron_edge::buffer::Changes;
use iron_edge::store::{Batch, Store};
use iron_historian::{SqliteHistorian, Storage};
use iron_runtime::dev::{self, Debounce, Dev, Event, Events, Launch};
use iron_runtime::Options;
use iron_server::{AlarmJournal, Entry, Record};
use iron_testkit::repo;
use iron_testkit::time::{at, ms};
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
    options.clock_check = || None;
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
    get(address, "/api/v1/dev").await.json_or_dropped()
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
            Some(Message::Text(text)) => {
                let message: Value = serde_json::from_str(text.as_str()).unwrap();
                if message["type"] != "alive" {
                    return message;
                }
            }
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
    plant_alarms(&get(address, "/api/v1/alarms").await.json())[0]["state"].as_str().unwrap_or_default().to_string()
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
async fn req_cli_011_every_tag_of_every_site_template_is_live_under_dev() {
    for name in ["greenhouse", "pump_station", "boiler"] {
        let files = iron_config::load(&repo::path(&format!("examples/{name}"))).unwrap();
        let declared = iron_config::validate(&files).tags;
        let copied: Vec<(&str, &str)> = files.iter().map(|(path, text)| (path.as_str(), text.as_str())).collect();
        let f = fixture(&format!("dev-template-{name}"), &copied);
        let (dev, _) = start(&f).await;
        let listed = get(dev.address, "/api/v1/tags").await.json();
        let paths: Vec<&str> = listed["tags"].as_array().unwrap().iter().map(|t| t["path"].as_str().unwrap()).collect();
        assert_eq!(paths.len(), declared, "{name}: {paths:?}");
        for path in paths {
            let sample = known(dev.address, path).await;
            assert!(sample["quality"] == "GOOD" && !sample["value"].is_null(), "{name}: {path} {sample}");
        }
        dev.shutdown().await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cli_008_req_cfg_001_a_valid_save_is_applied_in_process_once_per_burst_and_history_is_kept() {
    for _ in 0..BURST_ATTEMPTS {
        if a_burst_is_one_reload().await {
            return;
        }
    }
    panic!("this machine never wrote three small files within {:?}", dev::POLL);
}

const BURST_ATTEMPTS: usize = 20;

async fn a_burst_is_one_reload() -> bool {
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

    let burst = Instant::now();
    for step in ["Draft one", "Draft two", "Edited live"] {
        write(&f, &described(TAGS, step));
    }
    if burst.elapsed() >= dev::POLL {
        dev.shutdown().await.unwrap();
        return false;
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
    true
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cli_008_drafts_saved_at_any_pace_end_with_the_files_being_served() {
    let f = fixture("dev-drafts", &[("config/tags/plant.yaml", TAGS), ("config/connections.yaml", &connections(9))]);
    let (dev, _) = start(&f).await;
    for round in 0..4 {
        for (draft, pause) in [0, 130, 270, 260, 20].into_iter().enumerate() {
            write(&f, &described(TAGS, &format!("Draft {round}.{draft}")));
            tokio::time::sleep(Duration::from_millis(pause)).await;
        }
        let last = format!("Saved {round}");
        write(&f, &described(TAGS, &last));
        let described = |tags: Value| tags["tags"].as_array().is_some_and(|tags| tags.iter().any(|t| t["description"] == last.as_str()));
        eventually("the last save is served", || async {
            described(get(dev.address, "/api/v1/tags").await.json_or_dropped()).then_some(())
        })
        .await;
    }
    dev.shutdown().await.unwrap();
}

#[test]
fn req_cli_008_a_snapshot_is_acted_on_only_when_a_full_poll_interval_separates_two_reads_that_agree() {
    let origin = Instant::now();
    let at = |ms: u64| origin + Duration::from_millis(ms);
    let mut debounce = Debounce::settled_on("generation 1");
    assert!(!debounce.settles(&"draft one", at(0), at(5)), "a changed snapshot is a change, not a settled one");
    assert!(
        !debounce.settles(&"draft one", at(60), at(65)),
        "a late tick that reads again 55 ms after the last read has not seen the files quiet for a poll interval"
    );
    assert!(!debounce.settles(&"draft two", at(200), at(205)), "the editor was still writing");
    assert!(!debounce.settles(&"draft two", at(450), at(455)), "245 ms of quiet is less than a poll interval");
    assert!(debounce.settles(&"draft two", at(460), at(470)), "the snapshot read after 255 ms of quiet is acted on");
    assert!(!debounce.settles(&"draft two", at(720), at(725)), "a settled snapshot is acted on once");
    assert!(!debounce.settles(&"draft three", at(980), at(985)));
    assert!(debounce.settles(&"draft three", at(1_240), at(1_245)));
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

fn unchanged(seen: &Arc<Mutex<Vec<Event>>>) -> usize {
    seen.lock().unwrap().iter().filter(|e| matches!(e, Event::Unchanged)).count()
}

async fn unchanged_until(seen: &Arc<Mutex<Vec<Event>>>, what: &str, count: usize) {
    eventually(what, || async { (unchanged(seen) >= count).then_some(()) }).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cfg_014_015_a_comment_or_scenario_save_keeps_the_running_configuration_without_a_reload() {
    let f = fixture("dev-comment", &[("config/tags/plant.yaml", TAGS), ("config/connections.yaml", &connections(9))]);
    let (dev, seen) = start(&f).await;
    let a = dev.address;
    known(a, "plant.temperature").await;
    write(&f, &format!("# reviewed on site\n{}", TAGS.replace("limit: 80", "limit: 80   # tuned")));
    unchanged_until(&seen, "the comment-only save", 1).await;
    let scenario = f.project.join("test/sim/scenarios/hot_day.yaml");
    std::fs::create_dir_all(scenario.parent().unwrap()).unwrap();
    std::fs::write(scenario, "name: hot day\n").unwrap();
    unchanged_until(&seen, "the scenario save", 2).await;
    assert_eq!(status(a).await["generation"], 1, "neither a comment nor a scenario is a new configuration");
    assert_eq!(applied(&seen), 0, "{:?}", seen.lock().unwrap());
    write(&f, &TAGS.replace("limit: 80", "limit: 85"));
    status_until(a, "the meaningful save", |s| s["generation"] == 2).await;
    assert_eq!(applied(&seen), 1, "only the changed limit reloads: {:?}", seen.lock().unwrap());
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

fn failing_from(call: usize, until: usize, f: &Fixture) -> (Launch, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    let blocked = f.root.join("not-a-directory");
    std::fs::write(&blocked, "a file where a directory is needed").unwrap();
    let real = dev::site_launcher();
    let launch: Launch = Arc::new(move |mut options: Options, prepared, listener, status| {
        let n = counted.fetch_add(1, Ordering::SeqCst) + 1;
        if (call..=until).contains(&n) {
            options.data_dir = Some(blocked.join("data"));
        }
        real(options, prepared, listener, status)
    });
    (launch, calls)
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cli_008_a_save_that_validates_but_does_not_start_brings_the_last_valid_configuration_back() {
    let f = fixture("dev-launch-fails", &[("config/tags/plant.yaml", TAGS), ("config/connections.yaml", &connections(9))]);
    let (launch, calls) = failing_from(2, 2, &f);
    let (events, seen) = recorder();
    let dev = dev::start_with(options(&f), events, launch).await.unwrap();
    let a = dev.address;
    known(a, "plant.temperature").await;

    write(&f, &described(TAGS, "Never started"));
    let refused = status_until(a, "the refusal", |s| s["status"] == "refused").await;
    assert_eq!(refused["generation"], 1, "the running generation is the last valid one");
    let message = refused["message"].as_str().unwrap();
    assert!(message.contains("did not start") && message.contains("started again") && message.contains("hint:"), "{message}");
    assert_eq!(calls.load(Ordering::SeqCst), 3, "the initial start, the failed one, and the relaunch");
    assert!(seen.lock().unwrap().iter().any(|e| matches!(e, Event::Rejected(iron_runtime::Rejected::Refused(_)))));
    known(a, "plant.temperature").await;
    let tags = get(a, "/api/v1/tags").await.json();
    let temperature = tags["tags"].as_array().unwrap().iter().find(|t| t["path"] == "plant.temperature").unwrap().clone();
    assert_eq!(temperature["description"], "Reactor temperature", "the last valid configuration serves on the same address");

    write(&f, &described(TAGS, "Started at last"));
    let applied_now = status_until(a, "the next save", |s| s["generation"] == 2).await;
    assert_eq!(applied_now["status"], "ok");
    dev.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cli_008_when_the_last_valid_configuration_cannot_start_again_iron_dev_exits_with_the_error() {
    let f = fixture("dev-relaunch-fails", &[("config/tags/plant.yaml", TAGS), ("config/connections.yaml", &connections(9))]);
    let (launch, _) = failing_from(2, usize::MAX, &f);
    let (events, _) = recorder();
    let dev = dev::start_with(options(&f), events, launch).await.unwrap();
    known(dev.address, "plant.temperature").await;
    write(&f, &described(TAGS, "Never started"));
    let ended = tokio::time::timeout(Duration::from_secs(20), dev.until(std::future::pending())).await.expect("iron dev ends");
    let error = ended.expect_err("iron dev exits with the error");
    assert_eq!(error.exit_code(), 2);
    assert!(error.to_string().contains("starting the last valid one again failed"), "{error}");
}

fn journal(f: &Fixture) -> Vec<Entry> {
    let files = iron_config::load(&f.project).unwrap();
    let project = iron_config::check(&files).project;
    AlarmJournal::open(&f.data.join(iron_runtime::JOURNAL_FILE), &project).unwrap().entries(0, 10_000).unwrap()
}

fn events_of(entries: &[Entry], wanted: AlarmTransition) -> usize {
    entries
        .iter()
        .filter(|e| matches!(&e.record, Record::Alarm { change: Change::Event { transition, .. }, .. } if *transition == wanted))
        .count()
}

async fn view(a: SocketAddr) -> Value {
    plant_alarms(&get(a, "/api/v1/alarms").await.json())[0].clone()
}

async fn until_view(a: SocketAddr, what: &str, wanted: impl Fn(&Value) -> bool) -> Value {
    eventually(what, || async {
        let now = view(a).await;
        wanted(&now).then_some(now)
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cfg_011_req_edg_034_a_shelved_alarm_stays_shelved_and_unannunciated_across_reloads_then_returns_to_normal() {
    let f = fixture("dev-shelved", &[("config/tags/plant.yaml", STANDING), ("config/connections.yaml", &connections(9))]);
    let (dev, _) = start(&f).await;
    let a = dev.address;
    acknowledged_active(a).await;
    let answer = post(a, "/api/v1/alarms/plant.level/high/shelve", r#"{"duration_ms": 600000, "reason": "tuning"}"#).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    let shelved = view(a).await["shelved_until"].clone();
    assert!(shelved.is_i64());

    reload(&f, a, &STANDING.replace("unit: \"°C\"", "unit: \"K\""), 2).await;
    let kept = view(a).await;
    assert_eq!((kept["state"].clone(), kept["shelved_until"].clone()), (json!("ACK_ACTIVE"), shelved.clone()));

    reload(&f, a, &STANDING.replace("limit: 80", "limit: 95"), 3).await;
    let cleared = until_view(a, "RTN while shelved", |v| v["active"] == false).await;
    assert_eq!((cleared["state"].clone(), cleared["shelved_until"].clone()), (json!("NORMAL"), shelved));
    dev.shutdown().await.unwrap();
    let entries = journal(&f);
    assert_eq!((events_of(&entries, AlarmTransition::Active), events_of(&entries, AlarmTransition::Rtn)), (1, 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cfg_011_req_edg_034_an_out_of_service_alarm_stays_out_of_service_across_a_restart_and_reloads() {
    let f = fixture("dev-oos", &[("config/tags/plant.yaml", STANDING), ("config/connections.yaml", &connections(9))]);
    let (dev, _) = start(&f).await;
    acknowledged_active(dev.address).await;
    dev.shutdown().await.unwrap();
    {
        let files = iron_config::load(&f.project).unwrap();
        let project = iron_config::check(&files).project;
        let mut journal = AlarmJournal::open(&f.data.join(iron_runtime::JOURNAL_FILE), &project).unwrap();
        let engineer = Actor { identity: "test".to_string(), role: Role::Engineer };
        let action = Action::RemoveFromService { reason: "sensor replaced".to_string() };
        journal.act(&TagPath::parse("plant.level").unwrap(), "high", &action, &engineer, at(now_ms())).unwrap();
    }

    let (dev, _) = start(&f).await;
    let a = dev.address;
    known(a, "plant.level").await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    let restarted = view(a).await;
    assert_eq!((restarted["state"].clone(), restarted["out_of_service"].clone()), (json!("ACK_ACTIVE"), json!(true)));

    reload(&f, a, &STANDING.replace("unit: \"°C\"", "unit: \"K\""), 2).await;
    let kept = view(a).await;
    assert_eq!((kept["state"].clone(), kept["out_of_service"].clone()), (json!("ACK_ACTIVE"), json!(true)));

    reload(&f, a, &STANDING.replace("limit: 80", "limit: 95"), 3).await;
    let cleared = until_view(a, "RTN while out of service", |v| v["active"] == false).await;
    assert_eq!((cleared["state"].clone(), cleared["out_of_service"].clone()), (json!("NORMAL"), json!(true)));
    dev.shutdown().await.unwrap();
    let entries = journal(&f);
    assert_eq!((events_of(&entries, AlarmTransition::Active), events_of(&entries, AlarmTransition::Rtn)), (1, 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cfg_003_req_cfg_011_an_acknowledged_active_alarm_is_never_annunciated_again_across_reloads() {
    let f = fixture("dev-ack", &[("config/tags/plant.yaml", STANDING), ("config/connections.yaml", &connections(9))]);
    let (dev, _) = start(&f).await;
    let a = dev.address;
    acknowledged_active(a).await;
    reload(&f, a, &STANDING.replace("unit: \"°C\"", "unit: \"K\""), 2).await;
    reload(&f, a, &STANDING.replace("limit: 80", "limit: 85"), 3).await;
    let kept = view(a).await;
    assert_eq!((kept["state"].clone(), kept["unacknowledged"].clone()), (json!("ACK_ACTIVE"), json!(false)));
    dev.shutdown().await.unwrap();
    let entries = journal(&f);
    assert_eq!((events_of(&entries, AlarmTransition::Active), events_of(&entries, AlarmTransition::Rtn)), (1, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cfg_011_an_unacknowledged_returned_alarm_keeps_waiting_for_its_acknowledgment_across_a_reload() {
    let returning = STANDING.replace("simulate: \"step:90:90:1s\"", "simulate: \"step:90:10:500ms\"");
    let f = fixture("dev-unack-rtn", &[("config/tags/plant.yaml", &returning), ("config/connections.yaml", &connections(9))]);
    let (dev, _) = start(&f).await;
    let a = dev.address;
    until_view(a, "UNACK_RTN", |v| v["state"] == "UNACK_RTN").await;

    let quiet = returning.replace("simulate: \"step:90:10:500ms\"", "simulate: \"step:10:10:1s\"");
    reload(&f, a, &quiet, 2).await;
    let kept = view(a).await;
    assert_eq!((kept["state"].clone(), kept["active"].clone()), (json!("UNACK_RTN"), json!(false)));
    let answer = post(a, "/api/v1/alarms/plant.level/high/acknowledge", "{}").await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert_eq!(view(a).await["state"], "NORMAL", "acknowledging a returned alarm closes it");
    dev.shutdown().await.unwrap();
    let entries = journal(&f);
    assert_eq!((events_of(&entries, AlarmTransition::Active), events_of(&entries, AlarmTransition::Rtn)), (1, 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn req_edg_021_a_replayed_sample_of_a_tag_the_reload_removed_is_history_under_its_old_name_and_not_live() {
    let f = fixture("dev-replay", &[("config/tags/plant.yaml", TAGS), ("config/connections.yaml", &connections(9))]);
    std::fs::create_dir_all(&f.data).unwrap();
    let ts = now_ms() - 3_000;
    let sample = |tag: &str| {
        DataMessage::Sample(SampleMessage {
            tag: TagPath::parse(tag).unwrap(),
            value: Some(DomainValue::Number(7.0)),
            quality: Quality::Good,
            ts: at(ts),
            clock_suspect: false,
        })
    };
    {
        let mut store = Store::open(&f.data.join(iron_runtime::BUFFER_FILE), at(ts)).unwrap().store;
        let puts = [(1, sample("plant.gone")), (2, sample("old.gone"))].into_iter().collect();
        let batch = Batch { changes: Changes { puts, removes: Default::default() }, pending_gap: None, covered_until: at(ts), clean: true };
        store.write(&batch).unwrap();
    }
    let (dev, _) = start(&f).await;
    let a = dev.address;
    known(a, "plant.temperature").await;
    assert_eq!(get(a, "/api/v1/current?tag=plant.gone").await.status, 404, "a removed tag is not live");
    let refused = eventually("the refusal counted", || async {
        let now = current_system(a, "_iron.local.link.refused").await;
        now.filter(|v| v.as_f64().unwrap_or(0.0) >= 1.0)
    })
    .await;
    assert_eq!(refused, json!(1.0), "a sample of an area the configuration no longer has is refused and counted");
    dev.shutdown().await.unwrap();
    let reader = SqliteHistorian::open(
        &f.data.join(iron_runtime::HISTORIAN_FILE),
        Retention::default(),
        InForce { default: ms(120_000), tags: Default::default() },
    )
    .unwrap();
    let kept = reader.raw(&TagPath::parse("plant.gone").unwrap(), at(ts - 1), at(ts + 1)).unwrap();
    assert!(
        matches!(kept.as_slice(), [Item::Value { sample, .. }] if sample.value == Some(7.0)),
        "the replayed sample is history under its old name: {kept:?}"
    );
    assert!(reader.raw(&TagPath::parse("old.gone").unwrap(), at(ts - 1), at(ts + 1)).unwrap().is_empty(), "a refused sample is not stored");
}

async fn current_system(a: SocketAddr, tag: &str) -> Option<Value> {
    let answer = get(a, &format!("/api/v1/current?tag={tag}")).await;
    (answer.status == 200).then(|| answer.json()["tags"][tag]["value"].clone()).filter(|v| !v.is_null())
}

#[test]
fn req_drv_039_set_takes_no_process_generator() {
    let files = iron_config::load(&repo::path("examples/pump_station")).unwrap();
    let mut project = iron_config::check(&files).project;
    let refused = iron_runtime::simulate(&mut project, &["station.flow=follow:pump_1.running:5s".to_string()]).unwrap_err();
    assert!(refused.contains("follow, integrate, and calc"), "{refused}");
    assert!(iron_runtime::simulate(&mut project, &["station.flow=sine:0:100:1m".to_string()]).is_ok());
}

const COUPLED: &str = r#"
plant:
  run:
    source: sim://step:false:true:1s
    type: bool
    scan_rate: 100ms
  flow:
    source: sim://follow:if(plant.run, 100, 0):300ms
    type: float64
    unit: m3/h
    scan_rate: 100ms
    range: [0, 120]
  level:
    source: sim://integrate:(10 - plant.flow):50:0:100
    type: float64
    unit: pct
    scan_rate: 100ms
    range: [0, 100]
  dry:
    source: sim://calc:plant.run && plant.level < 5
    type: bool
    scan_rate: 100ms
"#;

#[tokio::test(flavor = "multi_thread")]
async fn req_drv_035_under_dev_a_running_pump_draws_the_tank_down_until_it_trips_dry() {
    let f = fixture("dev-coupled", &[("config/tags/plant.yaml", COUPLED)]);
    let (dev, _) = start(&f).await;
    let a = dev.address;
    assert_eq!(known(a, "plant.dry").await["value"], json!(false));
    let tripped =
        eventually("the dry-run trip", || async { Some(known(a, "plant.dry").await).filter(|s| s["value"] == json!(true)) }).await;
    assert_eq!(tripped["quality"], json!("GOOD"));
    assert!(known(a, "plant.flow").await["value"].as_f64().unwrap() > 90.0);
    assert!(known(a, "plant.level").await["value"].as_f64().unwrap() < 5.0);
    dev.shutdown().await.unwrap();
}

fn write_mimic(f: &Fixture, text: &str) {
    std::fs::create_dir_all(f.project.join("config/mimics")).unwrap();
    std::fs::write(f.project.join("config/mimics/overview.svg"), text).unwrap();
}

fn drawing(inner: &str) -> String {
    format!("<svg xmlns=\"http://www.w3.org/2000/svg\"><title>{inner}</title></svg>")
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_024_dev_reloads_a_saved_mimic_and_keeps_the_last_valid_one_while_a_save_is_invalid() {
    let f = fixture("dev-mimic", &[("config/tags/plant.yaml", TAGS), ("config/connections.yaml", &connections(9))]);
    write_mimic(&f, &drawing("First"));
    let (dev, _) = start(&f).await;
    let a = dev.address;
    let title = |a: SocketAddr| async move { get(a, "/api/v1/mimics").await.json()["mimics"][0]["title"].clone() };
    assert_eq!(title(a).await, "First");

    write_mimic(&f, &drawing("Second"));
    status_until(a, "generation 2", |s| s["generation"] == 2).await;
    assert_eq!(title(a).await, "Second");

    write_mimic(&f, "<svg xmlns=\"http://www.w3.org/2000/svg\"><script/></svg>");
    let now = status_until(a, "the invalid mimic reported", |s| s["status"] == "invalid").await;
    assert_eq!(now["diagnostics"][0]["code"], "IRON-E111");
    assert_eq!((now["generation"].clone(), title(a).await), (json!(2), json!("Second")));
    dev.shutdown().await.unwrap();
}

fn swapped(seen: &Arc<Mutex<Vec<Event>>>) -> Vec<u64> {
    seen.lock().unwrap().iter().filter_map(|e| if let Event::Swapped { generation } = e { Some(*generation) } else { None }).collect()
}

async fn subscribed(a: SocketAddr) -> Socket {
    let mut ws = connect(a).await;
    assert_eq!(message(&mut ws).await["type"], "hello");
    assert_eq!(message(&mut ws).await["generation"], 1);
    ws.send(Message::text(json!({ "type": "subscribe", "tags": ["plant.temperature"], "alarms": true }).to_string())).await.unwrap();
    assert_eq!(message(&mut ws).await["type"], "snapshot");
    ws
}

async fn messages_until(ws: &mut Socket, deadline: tokio::time::Instant, last: impl Fn(&Value) -> bool) -> Vec<Value> {
    let mut seen = Vec::new();
    while let Ok(frame) = tokio::time::timeout_at(deadline, ws.next()).await {
        match frame.and_then(Result::ok) {
            Some(Message::Text(text)) => {
                let received: Value = serde_json::from_str(text.as_str()).unwrap();
                let done = last(&received);
                seen.push(received);
                if done {
                    break;
                }
            }
            Some(Message::Ping(_) | Message::Pong(_)) => {}
            other => panic!("the socket stays open across an in-place apply, got {other:?}"),
        }
    }
    seen
}

fn of_type<'a>(messages: &'a [Value], kind: &str) -> Vec<&'a Value> {
    messages.iter().filter(|m| m["type"] == kind).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cli_018_req_cfg_003_a_mimic_only_save_is_swapped_in_place_and_the_site_keeps_running_with_its_state() {
    let f = fixture("dev-in-place", &[("config/tags/plant.yaml", STANDING), ("config/connections.yaml", &connections(9))]);
    write_mimic(&f, &drawing("First"));
    let (dev, seen) = start(&f).await;
    let a = dev.address;
    acknowledged_active(a).await;
    let mut ws = subscribed(a).await;
    let before = status(a).await;
    let entries = journal(&f).len();

    write_mimic(&f, &drawing("Second"));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let received = messages_until(&mut ws, deadline, |m| m["type"] == "dev").await;
    let dev_message = *of_type(&received, "dev").first().expect("a dev message on the open socket");
    assert_eq!((dev_message["generation"].clone(), dev_message["status"].clone()), (json!(2), json!("ok")));
    assert_ne!(dev_message["config"], before["config"], "the config hash covers mimics");
    assert_eq!(get(a, "/api/v1/mimics").await.json()["mimics"][0]["title"], "Second");
    let after = messages_until(&mut ws, tokio::time::Instant::now() + Duration::from_secs(10), |m| m["type"] == "tag").await;
    assert_eq!(of_type(&after, "tag").len(), 1, "the same socket keeps receiving values");

    assert_eq!((swapped(&seen), applied(&seen)), (vec![2], 0), "{:?}", seen.lock().unwrap());
    assert_eq!(alarm_state(a).await, "ACK_ACTIVE", "alarm state is untouched");
    assert_eq!(journal(&f).len(), entries, "nothing was journaled: no stop, no start, no annunciation");
    dev.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_vis_040_a_saved_dashboard_is_swapped_in_place_and_an_invalid_one_keeps_the_last() {
    let screen = |title: &str, tag: &str| format!("title: {title}\nwidgets: [{{ type: trend, tags: [{tag}] }}]\n");
    let file = "config/dashboards/overall.yaml";
    let files = [("config/tags/plant.yaml", TAGS), ("config/connections.yaml", &connections(9))];
    let f = fixture("dev-dashboard", &[files[0], files[1], (file, &screen("First", "plant.temperature"))]);
    let (dev, seen) = start(&f).await;
    let a = dev.address;
    let title = |a: SocketAddr| async move { get(a, "/api/v1/dashboards").await.json()["dashboards"][0]["title"].clone() };
    assert_eq!(title(a).await, "First");

    std::fs::write(f.project.join(file), screen("Second", "plant.temperature")).unwrap();
    status_until(a, "generation 2", |s| s["generation"] == 2).await;
    assert_eq!(title(a).await, "Second");
    assert_eq!((swapped(&seen), applied(&seen)), (vec![2], 0), "{:?}", seen.lock().unwrap());

    std::fs::write(f.project.join(file), screen("Third", "plant.nothing")).unwrap();
    let now = status_until(a, "the invalid dashboard reported", |s| s["status"] == "invalid").await;
    assert_eq!(now["diagnostics"][0]["code"], "IRON-E161");
    assert_eq!(title(a).await, "Second");
    dev.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cli_018_a_tag_file_and_a_mimic_saved_together_restart_the_site() {
    let f = fixture("dev-both", &[("config/tags/plant.yaml", TAGS), ("config/connections.yaml", &connections(9))]);
    write_mimic(&f, &drawing("First"));
    let (dev, seen) = start(&f).await;
    let a = dev.address;
    let mut ws = subscribed(a).await;

    write(&f, &described(TAGS, "Both changed"));
    write_mimic(&f, &drawing("Second"));
    let closed = tokio::time::timeout(Duration::from_secs(10), close_code(&mut ws)).await;
    assert_eq!(closed, Ok(1012), "a change beyond mimics restarts the site");
    status_until(a, "generation 2", |s| s["generation"] == 2).await;
    assert_eq!(get(a, "/api/v1/mimics").await.json()["mimics"][0]["title"], "Second");
    let tags = get(a, "/api/v1/tags").await.json();
    assert!(tags.to_string().contains("Both changed"), "{tags}");
    assert_eq!((swapped(&seen), applied(&seen)), (vec![], 1), "{:?}", seen.lock().unwrap());
    dev.shutdown().await.unwrap();
}

const MIMIC_FILE: &str = "config/mimics/overview.svg";

fn whole_file(_: &iron_config::Files, edits: &[Value]) -> Result<iron_config::Files, iron_config::diag::Report> {
    let text = edits[0]["text"].as_str().unwrap_or_default().to_string();
    Ok(iron_config::Files::from([(MIMIC_FILE.to_string(), text)]))
}

fn replacing(base: &str, text: &str) -> String {
    json!({ "file": MIMIC_FILE, "base": iron_config::file_hash(base), "edits": [{ "op": "set", "file": MIMIC_FILE, "text": text }] })
        .to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_027_a_written_mimic_is_applied_before_its_answer_and_the_watcher_never_applies_it_again() {
    let f = fixture("dev-editor-apply", &[("config/tags/plant.yaml", TAGS), ("config/connections.yaml", &connections(9))]);
    let (first, second) = (drawing("First"), drawing("Second"));
    write_mimic(&f, &first);
    let (events, seen) = recorder();
    let mut options = options(&f);
    options.edit_files = Some(whole_file);
    let dev = dev::start(options, events).await.unwrap();
    let a = dev.address;
    let mut ws = subscribed(a).await;

    let answer = post(a, "/api/v1/dev/edits", &replacing(&first, &second)).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    let now = status(a).await;
    assert_eq!(now["generation"], 2, "applied before the answer, not at the watcher's next poll");
    let served = json!({ "generation": 2, "config": now["config"] });
    let expected =
        json!({ "written": true, "hash": iron_config::file_hash(&second), "text": second, "applied": "in_place", "served": served });
    assert_eq!(answer.json(), expected);
    assert_eq!(get(a, "/api/v1/mimics").await.json()["mimics"][0]["title"], "Second");

    let watched = tokio::time::Instant::now() + 4 * dev::POLL;
    let received = messages_until(&mut ws, watched, |_| false).await;
    let generations: Vec<&Value> = of_type(&received, "dev").iter().map(|m| &m["generation"]).collect();
    assert_eq!(generations, [&json!(2)], "one write is one dev message");
    assert_eq!(seen.lock().unwrap().clone(), [Event::Swapped { generation: 2 }], "the watcher saw the written files as applied");
    assert_eq!(status(a).await["generation"], 2);
    dev.shutdown().await.unwrap();
}
