mod common;

use common::{add_user, eventually, fixture, get, get_as, login, options, post, post_as, request, Fixture};
use iron_domain::auth::Role;
use iron_domain::time::Timestamp;
use iron_transport::{ManualClock, Mark, SystemClock};
use serde_json::Value;
use tokio::io::AsyncWriteExt;

const TAGS: &str = r#"
site:
  vent_position:
    source: modbus://plc_01/holding/0x000E
    simulate: "step:10:10:1s"
    type: float32
    unit: "%"
    scan_rate: 200ms
    range: [0, 100]
  tank_level:
    source: sim://step:50:95:300ms
    type: float64
    unit: "%"
    scan_rate: 100ms
    range: [0, 100]
    alarms:
      high:
        limit: 80
        priority: 2
        message: "Tank high"
"#;

const COMMANDS: &str = r#"
site:
  vent_setpoint:
    target: modbus://plc_01/holding/0x0010
    type: float32
    unit: "%"
    limits: [0, 100]
    max_step: 50
    feedback_tag: site.vent_position
    feedback_timeout: 2s
"#;

fn site(what: &str) -> Fixture {
    let connections = common::connections(9);
    fixture(what, &[("config/tags/site.yaml", TAGS), ("config/commands/vent.yaml", COMMANDS), ("config/connections.yaml", &connections)])
}

fn body(value: &str, request_id: &str) -> String {
    format!(r#"{{"command":"site.vent_setpoint","value":{value},"request_id":"{request_id}","confirmed":true}}"#)
}

const DEVICE_TAGS: &str = r#"
site:
  speed:
    source: modbus://plc_01/holding/0
    type: uint16
    scan_rate: 100ms
    range: [0, 100]
"#;

const DEVICE_COMMANDS: &str = r#"
site:
  speed_setpoint:
    target: modbus://plc_01/holding/1
    type: uint16
    limits: [0, 100]
"#;

fn speed(value: u16, request_id: &str) -> String {
    format!(r#"{{"command":"site.speed_setpoint","value":{value},"request_id":"{request_id}"}}"#)
}

#[tokio::test(flavor = "multi_thread")]
async fn req_sec_005_018_020_outside_sim_a_command_reaches_the_device_only_through_a_permitted_login() {
    let device = iron_testkit::modbus::device();
    let port = iron_testkit::modbus::listen(device.clone()).await.port();
    let f = fixture(
        "commands-device",
        &[
            ("config/tags/site.yaml", DEVICE_TAGS),
            ("config/commands/speed.yaml", DEVICE_COMMANDS),
            ("config/connections.yaml", &common::connections(port)),
        ],
    );
    add_user(&f, "anna", Role::Operator);
    add_user(&f, "bo", Role::Viewer);
    let mut o = options(&f);
    o.sim = false;
    let site = iron_runtime::start(o).await.unwrap();
    let a = site.address;
    let anonymous = post(a, "/api/v1/commands", &speed(40, "d-0")).await;
    assert_eq!(anonymous.status, 401, "outside simulation a device is commanded only through a login: {}", anonymous.body);
    let (anna, bo) = (login(a, "anna").await, login(a, "bo").await);
    let listed = get_as(a, &bo, "/api/v1/commands").await.json();
    assert_eq!((listed["enabled"].clone(), listed["definitions"][0]["allowed"].clone()), (Value::Bool(true), Value::Bool(false)));
    let viewer = post_as(a, &bo, "/api/v1/commands", &speed(40, "d-1")).await;
    assert_eq!((viewer.status, viewer.json()["error"]["code"].clone()), (422, Value::from("role")), "{}", viewer.body);
    assert_eq!(viewer.json()["command"]["identity"], "bo");
    assert_eq!(get_as(a, &anna, "/api/v1/commands").await.json()["definitions"][0]["allowed"], true);
    let issued = post_as(a, &anna, "/api/v1/commands", &speed(40, "d-2")).await;
    assert_eq!(issued.status, 202, "{}", issued.body);
    assert_eq!(
        (issued.json()["command"]["identity"].clone(), issued.json()["command"]["role"].clone()),
        (Value::from("anna"), Value::from("operator"))
    );
    let written = eventually("the write at the device", || async {
        iron_testkit::modbus::writes(&device).into_iter().find(|(_, start, _)| *start == 1)
    })
    .await;
    assert_eq!(written.2, vec![40]);
    assert_eq!(iron_testkit::modbus::writes(&device).len(), 1, "the viewer's request wrote nothing");
    site.shutdown().await.unwrap();
}

const PUMP_TAGS: &str = r#"
site:
  running:
    source: modbus://plc_01/coil/1
    type: bool
    scan_rate: 100ms
"#;

const PUMP_COMMANDS: &str = r#"
site:
  run:
    target: modbus://plc_01/coil/1
    type: bool
    cooldown: 1m
    feedback_tag: site.running
    feedback_timeout: 20s
"#;

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_004_req_edg_036_a_stop_inside_the_cooldown_reaches_a_slow_device_after_its_start_and_is_confirmed() {
    let device = iron_testkit::modbus::device();
    device.lock().unwrap().delay = std::time::Duration::from_millis(300);
    let port = iron_testkit::modbus::listen(device.clone()).await.port();
    let connections = format!("plc_01: {{ host: 127.0.0.1, port: {port}, timeout: 5s }}\n");
    let files =
        [("config/tags/site.yaml", PUMP_TAGS), ("config/commands/run.yaml", PUMP_COMMANDS), ("config/connections.yaml", &connections)];
    let f = fixture("commands-stop", &files);
    add_user(&f, "anna", Role::Operator);
    let mut o = options(&f);
    o.sim = false;
    let site = iron_runtime::start(o).await.unwrap();
    let a = site.address;
    let anna = login(a, "anna").await;
    eventually("the first poll", || async { (!iron_testkit::modbus::requests(&device).is_empty()).then_some(()) }).await;
    let run = |value: bool, id: &str| format!(r#"{{"command":"site.run","value":{value},"request_id":"{id}"}}"#);
    let started = post_as(a, &anna, "/api/v1/commands", &run(true, "r-1")).await;
    assert_eq!(started.status, 202, "{}", started.body);
    let stopped = post_as(a, &anna, "/api/v1/commands", &run(false, "r-2")).await;
    assert_eq!(stopped.status, 202, "{}", stopped.body);
    let again = post_as(a, &anna, "/api/v1/commands", &run(true, "r-3")).await;
    assert_eq!((again.status, again.json()["error"]["code"].clone()), (422, Value::from("cooldown")), "{}", again.body);
    let id = stopped.json()["command"]["id"].as_str().unwrap().to_string();
    let ended = eventually("the stop to end", || async {
        let state = get_as(a, &anna, &format!("/api/v1/commands/{id}")).await.json()["command"]["state"].clone();
        ["CONFIRMED", "FAILED", "EXPIRED", "REJECTED"].iter().any(|s| state == *s).then_some(state)
    })
    .await;
    assert_eq!(ended, "CONFIRMED");
    let written: Vec<Vec<u16>> = iron_testkit::modbus::writes(&device).into_iter().map(|(_, _, values)| values).collect();
    assert_eq!(written, [[1], [0]], "each is written once, the stop last");
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_sec_018_019_under_sim_a_session_acts_as_its_user_and_none_as_local_admin() {
    let f = site("commands-actors");
    add_user(&f, "bo", Role::Viewer);
    let site = iron_runtime::start(options(&f)).await.unwrap();
    let a = site.address;
    let bo = login(a, "bo").await;
    let viewer = post_as(a, &bo, "/api/v1/commands", &body("40", "s-1")).await;
    assert_eq!((viewer.status, viewer.json()["command"]["identity"].clone()), (422, Value::from("bo")), "{}", viewer.body);
    let local = post(a, "/api/v1/commands", &body("40", "s-2")).await;
    assert_eq!(local.status, 202, "{}", local.body);
    assert_eq!(
        (local.json()["command"]["identity"].clone(), local.json()["command"]["role"].clone()),
        (Value::from("local"), Value::from("admin"))
    );
    site.shutdown().await.unwrap();
}

async fn record(address: std::net::SocketAddr, id: &str) -> Value {
    get(address, &format!("/api/v1/commands/{id}")).await.json()["command"].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_017_req_api_016_017_req_cli_005_under_sim_a_command_reaches_the_simulator_and_its_feedback_confirms_it() {
    let f = site("commands-sim");
    let site = iron_runtime::start(options(&f)).await.unwrap();
    let address = site.address;
    eventually("vent_position", || async { Some(common::current(address, "site.vent_position").await).filter(|s| !s.is_null()) }).await;
    let issued = post(address, "/api/v1/commands", &body("40", "sim-1")).await;
    assert_eq!(issued.status, 202, "{}", issued.body);
    let id = issued.json()["command"]["id"].as_str().unwrap().to_string();
    assert_eq!(issued.json()["command"]["previous"], 10.0, "the feedback value when it was issued");
    let confirmed = eventually("CONFIRMED", || async {
        let r = record(address, &id).await;
        (r["final"] == true).then_some(r)
    })
    .await;
    assert_eq!(confirmed["state"], "CONFIRMED", "{confirmed:#}");
    let states: Vec<&str> = confirmed["events"].as_array().unwrap().iter().map(|e| e["state"].as_str().unwrap()).collect();
    assert_eq!(states, vec!["ISSUED", "DELIVERED", "EXECUTED", "CONFIRMED"]);
    eventually("the vent at its setpoint on the server", || async {
        let position = common::current(address, "site.vent_position").await["value"].as_f64().unwrap();
        ((position - 40.0).abs() <= 1.0).then_some(position)
    })
    .await;

    let again = post(address, "/api/v1/commands", &body("40", "sim-1")).await;
    assert_eq!((again.status, again.json()["duplicate"].clone()), (200, Value::Bool(true)));
    assert_eq!(again.json()["command"]["id"], id.as_str());
    let reused = post(address, "/api/v1/commands", &body("41", "sim-1")).await;
    assert_eq!((reused.status, reused.json()["error"]["code"].clone()), (409, Value::from("request_id_reused")));
    let out = post(address, "/api/v1/commands", &body("150", "sim-2")).await;
    assert_eq!((out.status, out.json()["error"]["code"].clone()), (422, Value::from("out_of_limits")));
    assert_eq!(out.json()["command"]["state"], "REJECTED");
    let step = post(address, "/api/v1/commands", &body("100", "sim-3")).await;
    assert_eq!((step.status, step.json()["error"]["code"].clone()), (422, Value::from("max_step")));
    let unknown = post(address, "/api/v1/commands", r#"{"command":"site.heater","value":1,"request_id":"sim-4"}"#).await;
    assert_eq!((unknown.status, unknown.json()["error"]["code"].clone()), (404, Value::from("unknown_command")));
    let bad = post(address, "/api/v1/commands", r#"{"command":"site.vent_setpoint","value":"40","request_id":"sim-5"}"#).await;
    assert_eq!((bad.status, bad.json()["error"]["code"].clone()), (400, Value::from("bad_body")));
    let foreign = request(
        address,
        "POST",
        "/api/v1/commands",
        &[("Content-Type", "application/json"), ("Origin", "http://evil.example")],
        Some(&body("45", "sim-6")),
    )
    .await;
    assert_eq!(foreign.status, 403, "{}", foreign.body);
    let form = request(address, "POST", "/api/v1/commands", &[("Content-Type", "text/plain")], Some(&body("45", "sim-7"))).await;
    assert_eq!(form.status, 415);

    let listed = get(address, "/api/v1/commands").await.json();
    assert_eq!(listed["enabled"], true);
    let commands = listed["commands"].as_array().unwrap();
    assert_eq!(commands.len(), 4, "issued, out of limits, max step, unknown: every request that parsed is journaled");
    assert_eq!(commands.last().unwrap()["id"], id.as_str(), "newest first");
    assert_eq!(get(address, "/api/v1/commands/cmd-999999").await.status, 404);
    let alarms = get(address, "/api/v1/alarms").await.json();
    let correction = alarms["alarms"].as_array().unwrap().iter().find(|a| a["tag"] == "_iron.server.commands.site.vent_setpoint");
    assert_eq!(correction.map(|a| a["alarm"].clone()), Some(Value::from("correction")), "the correction alarm is registered");
    assert!(f.data.join(iron_runtime::commands::COMMAND_JOURNAL_FILE).exists());
    site.shutdown().await.unwrap();
}

fn with_mark(request: &str, mark: &str) -> String {
    let mut request: Value = serde_json::from_str(request).unwrap();
    request["mark"] = mark.into();
    request.to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_033_034_035_a_late_request_is_answered_as_unsent_and_an_unreadable_record_as_unknown() {
    let f = site("commands-late");
    let site = iron_runtime::start(options(&f)).await.unwrap();
    let address = site.address;
    eventually("vent_position", || async { Some(common::current(address, "site.vent_position").await).filter(|s| !s.is_null()) }).await;
    let old = Mark::now(&ManualClock::new(Timestamp::from_epoch_ms(common::now_ms() - 11_000))).to_string();
    let fresh = || Mark::now(&SystemClock).to_string();
    let before = fresh();
    let refused = post(address, "/api/v1/commands", &with_mark(&body("40", "late-1"), &old)).await;
    assert_eq!((refused.status, refused.json()["error"]["code"].clone()), (409, Value::from("late")));
    assert!(refused.body.contains("nothing was sent"), "{}", refused.body);
    let manual = post(address, "/api/v1/manual", &with_mark(r#"{"scope":"site","manual":true}"#, &old)).await;
    assert_eq!((manual.status, manual.json()["error"]["code"].clone()), (409, Value::from("late")));
    assert!(manual.body.contains("nothing changed"), "{}", manual.body);
    assert_eq!(get(address, "/api/v1/commands").await.json()["commands"], Value::Array(Vec::new()));
    let again = post(address, "/api/v1/commands", &with_mark(&body("40", "late-1"), &fresh())).await;
    assert_eq!(again.status, 202, "{}", again.body);
    let next = post(address, "/api/v1/commands", &with_mark(&body("45", "next-1"), again.json()["mark"].as_str().unwrap())).await;
    assert_ne!(next.json()["error"]["code"], "superseded", "the answer's mark is newer than the issue: {}", next.body);
    let superseded = post(address, "/api/v1/commands", &with_mark(&body("50", "older-1"), &before)).await;
    assert_eq!((superseded.status, superseded.json()["error"]["code"].clone()), (409, Value::from("superseded")));
    assert!(superseded.json()["mark"].is_string());
    let asked = get(address, "/api/v1/requests/late-1").await;
    assert_eq!((asked.status, asked.json()["command"]["id"].clone()), (200, again.json()["command"]["id"].clone()));
    let never = get(address, "/api/v1/requests/older-1").await;
    assert_eq!((never.status, never.json()["error"]["code"].clone()), (404, Value::from("unknown_request_id")));

    let journal = iron_command::Journal::open(&f.data.join(iron_runtime::commands::COMMAND_JOURNAL_FILE)).unwrap();
    let unreadable = "CREATE TRIGGER unreadable AFTER INSERT ON commands
        BEGIN INSERT INTO events (id, state, kind, ts) VALUES (NEW.id, x'00', 'issued', 0); END";
    journal.raw().execute_batch(unreadable).unwrap();
    let unknown = post(address, "/api/v1/commands", &body("45", "unread-1")).await;
    assert_eq!((unknown.status, unknown.json()["error"]["code"].clone()), (503, Value::from("outcome_unknown")));
    assert_eq!(unknown.json()["request_id"], "unread-1");
    assert!(unknown.json()["id"].is_string(), "{}", unknown.body);
    assert!(!unknown.body.contains("not sent") && !unknown.body.contains("nothing was sent"), "{}", unknown.body);
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_rws_004_an_active_alarm_never_reaches_the_command_journal() {
    let f = site("commands-alarm");
    let site = iron_runtime::start(options(&f)).await.unwrap();
    let address = site.address;
    eventually("tank alarm active", || async {
        let alarms = get(address, "/api/v1/alarms").await.json();
        alarms["alarms"].as_array().unwrap().iter().any(|a| a["tag"] == "site.tank_level" && a["active"] == true).then_some(())
    })
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let listed = get(address, "/api/v1/commands").await.json();
    assert_eq!(listed["commands"].as_array().unwrap().len(), 0, "an alarm issued nothing: {listed:#}");
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_014_a_restarted_site_journals_a_command_in_flight_as_outcome_unknown() {
    let f = site("commands-restart");
    let mut o = options(&f);
    o.data_dir = Some(f.data.clone());
    std::fs::create_dir_all(&f.data).unwrap();
    {
        let mut journal = iron_command::Journal::open(&f.data.join(iron_runtime::commands::COMMAND_JOURNAL_FILE)).unwrap();
        let new = iron_command::journal::NewCommand {
            request_id: "before-crash".into(),
            command: "site.vent_setpoint".into(),
            value: iron_domain::Value::Number(40.0),
            previous: None,
            issued_at: iron_domain::time::Timestamp::from_epoch_ms(common::now_ms()),
            ttl: iron_domain::time::Millis::from_secs(10),
            deadline: iron_domain::time::Timestamp::from_epoch_ms(common::now_ms() + 60_000),
            awaits_feedback: true,
            config_hash: "old".into(),
            identity: "local".into(),
            role: "operator".into(),
            confirmed: true,
        };
        journal.issue(&new).unwrap();
    }
    let site = iron_runtime::start(o).await.unwrap();
    assert!(site.warnings.iter().any(|w| w.contains("outcome unknown") && w.contains("cmd-000001")), "{:?}", site.warnings);
    let r = record(site.address, "cmd-000001").await;
    assert_eq!(
        (r["state"].clone(), r["reason"].clone(), r["outcome_unknown"].clone()),
        (Value::from("FAILED"), Value::from("outcome_unknown"), Value::Bool(true))
    );
    site.shutdown().await.unwrap();
}

const RULED: &str = r#"
site:
  speed_setpoint:
    target: modbus://plc_01/holding/1
    type: uint16
    limits: [0, 100]
    rules:
      fast: { when: "site.speed > 90", value: 5 }
"#;

const ALARMED: &str = r#"
site:
  speed:
    source: modbus://plc_01/holding/0
    type: uint16
    scan_rate: 100ms
    range: [0, 100]
    alarms:
      high: { limit: 50, priority: 2, message: "Fast" }
"#;

#[tokio::test(flavor = "multi_thread")]
async fn req_sec_018_a_session_that_ends_or_loses_its_role_while_the_body_arrives_changes_nothing() {
    let device = iron_testkit::modbus::device();
    device.lock().unwrap().holding[0] = 60;
    let port = iron_testkit::modbus::listen(device.clone()).await.port();
    let files = [
        ("config/tags/site.yaml", ALARMED),
        ("config/commands/speed.yaml", RULED),
        ("config/connections.yaml", &common::connections(port)),
    ];
    let f = fixture("commands-ended-session", &files);
    add_user(&f, "keeper", Role::Admin);
    let mut o = options(&f);
    o.sim = false;
    let site = iron_runtime::start(o).await.unwrap();
    let a = site.address;
    let keeper = login(a, "keeper").await;
    let alarm = || async { common::plant_alarms(&get_as(a, &keeper, "/api/v1/alarms").await.json())[0].clone() };
    eventually("the alarm", || async { (alarm().await["state"] == "UNACK_ACTIVE").then_some(()) }).await;
    let command = speed(40, "begun-before");
    let requests = [
        ("/api/v1/commands", command.as_str(), 422),
        ("/api/v1/manual", r#"{"scope":"site","manual":true}"#, 409),
        ("/api/v1/alarms/site.speed/high/shelve", r#"{"duration_ms":600000,"reason":"work"}"#, 409),
        ("/api/v1/alarms/site.speed/high/acknowledge", r#"{ }"#, 409),
    ];
    type Change = fn(&mut iron_auth::Store);
    let changes: [(&str, Option<Change>); 4] = [
        ("logout", None),
        ("role", Some(|users| users.set_role("anna", Role::Viewer).unwrap())),
        ("passwd", Some(|users| users.set_password("anna", "a-new-long-phrase").unwrap())),
        ("remove", Some(|users| users.remove("anna").unwrap())),
    ];
    let mut users = iron_auth::Store::open(&f.data.join(iron_auth::AUTH_FILE)).unwrap();
    let stranger = tokio::net::TcpStream::connect(a).await.unwrap();
    let text = common::http_text(&a.to_string(), "POST", "/api/v1/commands", &[("Content-Type", "application/json")], Some(&command));
    let headers_only = text.strip_suffix(command.as_str()).unwrap();
    let unheard = tokio::time::timeout(iron_server::api::BODY_READ_TIMEOUT / 2, common::exchange(stranger, headers_only)).await;
    assert_eq!(unheard.expect("a stranger's body is not waited for").status, 401);
    let to_an_open_path = text.replacen("/api/v1/commands", "/api/v1/health", 1);
    let headers_only = to_an_open_path.strip_suffix(command.as_str()).unwrap();
    let stranger = tokio::net::TcpStream::connect(a).await.unwrap();
    let unheard = tokio::time::timeout(iron_server::api::BODY_READ_TIMEOUT / 2, common::exchange(stranger, headers_only)).await;
    assert_eq!(unheard.expect("nor on a path open to strangers").status, 405);
    let mut admitted = Vec::new();
    for (what, change) in changes {
        for (path, body, refused_to_a_viewer) in requests {
            let _ = users.remove("anna");
            users.add("anna", Role::Operator, common::PASSWORD).unwrap();
            let anna = login(a, "anna").await;
            let headers = [("Content-Type", "application/json"), ("Cookie", anna.as_str())];
            let text = common::http_text(&a.to_string(), "POST", path, &headers, Some(body));
            let (begun, rest) = text.split_at(text.len() - 1);
            let mut stream = tokio::net::TcpStream::connect(a).await.unwrap();
            stream.write_all(begun.as_bytes()).await.unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            match change {
                Some(change) => change(&mut users),
                None => assert_eq!(post_as(a, &anna, "/api/v1/logout", "{}").await.status, 200),
            }
            let answer = common::exchange(stream, rest).await;
            let expected = if what == "role" { refused_to_a_viewer } else { 401 };
            if answer.status != expected {
                admitted.push(format!("{what} during {path}: {} {}", answer.status, answer.body));
            }
        }
    }
    assert_eq!(admitted, Vec::<String>::new());
    let listed = get_as(a, &keeper, "/api/v1/commands").await.json();
    assert_eq!(listed["manual"], serde_json::json!([]));
    assert_eq!(alarm().await["state"], "UNACK_ACTIVE");
    assert!(iron_testkit::modbus::writes(&device).is_empty(), "nothing reached the device");
    let sent = post_as(a, &keeper, "/api/v1/commands", &speed(40, "of-a-session")).await;
    assert_eq!(sent.status, 202, "{}", sent.body);
    site.shutdown().await.unwrap();
}

const GUARDED: &str = r#"
site:
  speed_setpoint:
    target: modbus://plc_01/holding/1
    type: uint16
    limits: [0, 100]
    max_step: 50
    requires_confirm: true
    feedback_tag: site.speed
    feedback_timeout: 2s
"#;

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_013_an_unconfirmed_request_and_a_step_from_a_lapsed_feedback_write_nothing() {
    let device = iron_testkit::modbus::device();
    device.lock().unwrap().holding[0] = 20;
    let port = iron_testkit::modbus::listen(device.clone()).await.port();
    let files = [
        ("config/tags/site.yaml", DEVICE_TAGS),
        ("config/commands/speed.yaml", GUARDED),
        ("config/connections.yaml", &common::connections(port)),
    ];
    let f = fixture("commands-guarded", &files);
    add_user(&f, "anna", Role::Operator);
    let mut o = options(&f);
    o.sim = false;
    let site = iron_runtime::start(o).await.unwrap();
    let a = site.address;
    let anna = login(a, "anna").await;
    let feedback = || async { get_as(a, &anna, "/api/v1/current?tag=site.speed").await.json()["tags"]["site.speed"].clone() };
    let good = eventually("the feedback", || async { Some(feedback().await).filter(|s| s["quality"] == "GOOD") }).await;
    assert_eq!(good["value"], 20.0);
    let send = |value: u16, confirmed: Option<bool>, id: &'static str| {
        let mut request: Value = serde_json::from_str(&speed(value, id)).unwrap();
        if let Some(confirmed) = confirmed {
            request["confirmed"] = confirmed.into();
        }
        let anna = &anna;
        async move {
            let answer = post_as(a, anna, "/api/v1/commands", &request.to_string()).await;
            (answer.status, answer.json()["error"]["code"].as_str().map(str::to_string))
        }
    };
    let refused = |code: &str| (422, Some(code.to_string()));
    assert_eq!(send(40, None, "unsaid").await, refused("confirmation_required"));
    assert_eq!(send(40, Some(false), "denied").await, refused("confirmation_required"));
    assert_eq!(send(90, Some(true), "leap").await, refused("max_step"));
    device.lock().unwrap().hang = true;
    let lapsed = eventually("the feedback to lapse", || async { Some(feedback().await).filter(|s| s["quality"] != "GOOD") }).await;
    assert_eq!(lapsed["value"], 20.0, "the last value is still shown");
    assert_eq!(send(40, Some(true), "blind").await, refused("feedback_unknown"));
    assert!(iron_testkit::modbus::writes(&device).is_empty(), "nothing reached the device");
    device.lock().unwrap().hang = false;
    eventually("the feedback again", || async { Some(feedback().await).filter(|s| s["quality"] == "GOOD") }).await;
    assert_eq!(send(40, Some(true), "confirmed").await, (202, None));
    eventually("the write", || async { (!iron_testkit::modbus::writes(&device).is_empty()).then_some(()) }).await;
    site.shutdown().await.unwrap();
}
