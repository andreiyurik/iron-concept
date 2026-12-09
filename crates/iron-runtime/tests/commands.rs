mod common;

use common::{eventually, fixture, get, options, post, request, Fixture};
use serde_json::Value;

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

#[tokio::test(flavor = "multi_thread")]
async fn req_sec_004_without_sim_every_command_is_refused_and_no_write_path_exists() {
    let f = site("commands-refused");
    let mut o = options(&f);
    o.sim = false;
    let site = iron_runtime::start(o).await.unwrap();
    let answer = post(site.address, "/api/v1/commands", &body("40", "p-1")).await;
    assert_eq!(answer.status, 403, "{}", answer.body);
    assert_eq!(answer.json()["error"]["code"], "commands_disabled");
    let listed = get(site.address, "/api/v1/commands").await.json();
    assert_eq!(listed["enabled"], false);
    assert!(listed["reason"].as_str().unwrap().contains("authentication"));
    assert_eq!(listed["definitions"][0]["command"], "site.vent_setpoint");
    assert!(!f.data.join(iron_runtime::commands::COMMAND_JOURNAL_FILE).exists(), "no Command Service, no journal");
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
    let position = common::current(address, "site.vent_position").await["value"].as_f64().unwrap();
    assert!((position - 40.0).abs() <= 1.0, "the simulated vent moved to the setpoint: {position}");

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
