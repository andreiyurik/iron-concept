mod common;

use std::net::SocketAddr;
use std::time::Duration;

use common::{add_user, eventually, fixture, get, get_as, login, options, post, post_as, Fixture};
use iron_command::journal::{Event, NewCommand};
use iron_command::ManualChange;
use iron_domain::auth::Role;
use iron_domain::time::{Millis, Timestamp};
use serde_json::Value;

const TAGS: &str = r#"
site:
  temperature:
    source: modbus://plc_01/holding/0x0000
    simulate: "step:20:35:1s"
    type: float32
    unit: "C"
    scan_rate: 100ms
    range: [-10, 60]
  vent_position:
    source: modbus://plc_01/holding/0x000E
    simulate: "step:10:10:1s"
    type: float32
    unit: "%"
    scan_rate: 100ms
    range: [0, 100]
"#;

fn vent_setpoint(rule: &str) -> String {
    format!(
        r#"
site:
  vent_setpoint:
    protection: "end-stops"
    target: modbus://plc_01/holding/0x0010
    type: float32
    unit: "%"
    limits: [0, 100]
    max_step: 50
    feedback_tag: site.vent_position
    feedback_timeout: 2s
    rules:
      {rule}
"#
    )
}

fn commands(on_delay: &str) -> String {
    let hot =
        format!(r#"hot: {{ when: "site.temperature > 28", until: "site.temperature < 26", on_delay: {on_delay}, value: 40, release: 0 }}"#);
    format!(
        r#"{}  vent_far:
    target: modbus://plc_01/holding/0x0012
    type: float32
    unit: "%"
    limits: [0, 100]
    max_step: 50
    feedback_tag: site.vent_position
    protection: "end-stops"
    rules:
      hot: {{ when: "site.temperature > 28", on_delay: {on_delay}, value: 100 }}
"#,
        vent_setpoint(&hot)
    )
}

fn project(what: &str, commands: &str) -> Fixture {
    let connections = common::connections(9);
    fixture(what, &[("config/tags/site.yaml", TAGS), ("config/commands/vent.yaml", commands), ("config/connections.yaml", &connections)])
}

fn site(what: &str, on_delay: &str) -> Fixture {
    project(what, &commands(on_delay))
}

async fn sent_by_rules(address: SocketAddr) -> Vec<Value> {
    let listed = get(address, "/api/v1/commands").await.json();
    let records = listed["commands"].as_array().cloned().unwrap_or_default();
    records.into_iter().filter(|r| r["identity"].as_str().is_some_and(|i| i.starts_with("rule:"))).collect()
}

fn manual(scope: &str, on: bool) -> String {
    format!(r#"{{"scope":"{scope}","manual":{on},"reason":"maintenance"}}"#)
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_020_021_a_rule_sends_once_per_change_as_its_own_identity_and_a_refusal_is_not_retried() {
    let f = site("automation-edges", "0s");
    let site = iron_runtime::start(options(&f)).await.unwrap();
    let a = site.address;
    let first = eventually("both rules sent", || async { Some(sent_by_rules(a).await).filter(|s| s.len() >= 2) }).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let sent = sent_by_rules(a).await;
    assert_eq!(sent.len(), 2, "a rule that stays active sends nothing more, and a refusal is not retried: {sent:#?}");
    assert_eq!(first.len(), 2);
    let by = |command: &str| sent.iter().find(|r| r["command"] == command).cloned().unwrap();
    let (vent, far) = (by("site.vent_setpoint"), by("site.vent_far"));
    assert_eq!((vent["identity"].as_str(), vent["role"].as_str()), (Some("rule:site.vent_setpoint.hot"), Some("operator")));
    assert_eq!((vent["value"].as_f64(), vent["confirmed"].as_bool()), (Some(40.0), Some(false)));
    assert_ne!(vent["state"], "REJECTED", "{vent:#?}");
    assert_eq!((far["state"].as_str(), far["reason"].as_str()), (Some("REJECTED"), Some("max_step")), "{far:#?}");
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_023_api_021_a_rule_in_manual_sends_nothing_and_manual_survives_a_restart() {
    let f = site("automation-manual", "2s");
    add_user(&f, "bo", Role::Viewer);
    let first = iron_runtime::start(options(&f)).await.unwrap();
    let a = first.address;
    let held = post(a, "/api/v1/manual", &manual("site.vent_setpoint.hot", true)).await;
    assert_eq!(held.status, 200, "{}", held.body);
    assert_eq!(held.json()["manual"][0]["scope"], "site.vent_setpoint.hot");
    let area = post(a, "/api/v1/manual", &manual("site", true)).await;
    assert_eq!(area.json()["manual"].as_array().map(Vec::len), Some(2), "{}", area.body);
    let unknown = post(a, "/api/v1/manual", &manual("site.nothing", true)).await;
    assert_eq!((unknown.status, unknown.json()["error"]["code"].clone()), (404, Value::from("unknown_scope")));
    let bad = post(a, "/api/v1/manual", r#"{"scope":"site","manual":"yes"}"#).await;
    assert_eq!((bad.status, bad.json()["error"]["code"].clone()), (400, Value::from("bad_body")));
    let bo = login(a, "bo").await;
    let viewer = post_as(a, &bo, "/api/v1/manual", &manual("site", false)).await;
    assert_eq!((viewer.status, viewer.json()["error"]["code"].clone()), (409, Value::from("role")));
    assert_eq!(get_as(a, &bo, "/api/v1/commands").await.json()["manual_allowed"], false, "a viewer is offered no manual control");
    assert_eq!(get(a, "/api/v1/commands").await.json()["manual_allowed"], true);
    let back = post(a, "/api/v1/manual", &manual("site", false)).await;
    assert_eq!(back.json()["manual"].as_array().map(Vec::len), Some(1), "{}", back.body);
    first.shutdown().await.unwrap();

    let second = iron_runtime::start(options(&f)).await.unwrap();
    let a = second.address;
    let listed = get(a, "/api/v1/commands").await.json();
    assert_eq!(listed["manual"][0]["scope"], "site.vent_setpoint.hot", "manual mode survives a restart: {listed:#?}");
    let vent = listed["definitions"].as_array().unwrap().iter().find(|d| d["command"] == "site.vent_setpoint").cloned().unwrap();
    assert_eq!((vent["rules"][0]["rule"].as_str(), vent["rules"][0]["manual"].as_bool()), (Some("site.vent_setpoint.hot"), Some(true)));
    assert_eq!(vent["protection"], "end-stops");
    tokio::time::sleep(Duration::from_millis(3500)).await;
    let held_rule = |sent: &[Value]| sent.iter().filter(|r| r["command"] == "site.vent_setpoint").count();
    assert_eq!(held_rule(&sent_by_rules(a).await), 0, "the rule in manual sent nothing");
    assert!(sent_by_rules(a).await.iter().any(|r| r["identity"] == "rule:site.vent_far.hot"), "the other rule did act");
    let released = post(a, "/api/v1/manual", &manual("site.vent_setpoint.hot", false)).await;
    assert_eq!(released.json()["manual"], Value::Array(Vec::new()));
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert_eq!(held_rule(&sent_by_rules(a).await), 0, "leaving manual sends nothing; the rule acts at its next change");
    second.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_021_023_025_api_022_a_schedule_reasserts_its_window_once_at_start_as_its_rule_and_manual_holds_it() {
    let f = project("automation-schedule", &vent_setpoint(r#"all_day: { from: "00:00", to: "24:00", value: 40, release: 0 }"#));
    let first = iron_runtime::start(options(&f)).await.unwrap();
    let a = first.address;
    eventually("the schedule sent", || async { Some(sent_by_rules(a).await).filter(|s| !s.is_empty()) }).await;
    tokio::time::sleep(Duration::from_millis(1000)).await;
    let sent = sent_by_rules(a).await;
    assert_eq!(sent.len(), 1, "a window re-asserts its value once at start, then sends nothing while it stays open: {sent:#?}");
    assert_eq!((sent[0]["identity"].as_str(), sent[0]["value"].as_f64()), (Some("rule:site.vent_setpoint.all_day"), Some(40.0)));
    let listed = get(a, "/api/v1/commands").await.json();
    let rule = listed["definitions"][0]["rules"][0].clone();
    assert_eq!(
        (rule["from"].as_str(), rule["to"].as_str(), rule["when"].clone()),
        (Some("00:00"), Some("24:00"), Value::Null),
        "{rule:#?}"
    );
    assert_eq!(rule["days"].as_array().map(Vec::len), Some(7), "{rule:#?}");
    let held = post(a, "/api/v1/manual", &manual("site.vent_setpoint.all_day", true)).await;
    assert_eq!(held.status, 200, "{}", held.body);
    first.shutdown().await.unwrap();

    let second = iron_runtime::start(options(&f)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(sent_by_rules(second.address).await.len(), 1, "a schedule in manual sends nothing at start");
    second.shutdown().await.unwrap();
}

const FAR_ALARM: &str = "/api/v1/alarms/_iron.server.rules.site.vent_far.hot/failed";

fn command_journal(f: &Fixture) -> iron_command::Journal {
    std::fs::create_dir_all(&f.data).unwrap();
    iron_command::Journal::open(&f.data.join(iron_runtime::commands::COMMAND_JOURNAL_FILE)).unwrap()
}

fn far_command(request_id: &str) -> NewCommand {
    let now = common::now_ms();
    NewCommand {
        request_id: request_id.into(),
        command: "site.vent_far".into(),
        value: iron_domain::Value::Number(40.0),
        previous: None,
        issued_at: Timestamp::from_epoch_ms(now),
        ttl: Millis::from_secs(10),
        deadline: Timestamp::from_epoch_ms(now + 60_000),
        awaits_feedback: true,
        config_hash: "old".into(),
        identity: "rule:site.vent_far.hot".into(),
        role: "operator".into(),
        confirmed: false,
    }
}

async fn rule_alarm(address: SocketAddr, rule: &str) -> Value {
    let tag = format!("_iron.server.rules.{rule}");
    let listed = get(address, "/api/v1/alarms").await.json();
    listed["alarms"].as_array().unwrap().iter().find(|a| a["tag"] == tag && a["alarm"] == "failed").cloned().unwrap()
}

async fn rule_alarm_becomes(address: SocketAddr, rule: &str, state: &str) -> Value {
    eventually(&format!("{rule} {state}"), || async { Some(rule_alarm(address, rule).await).filter(|a| a["state"] == state) }).await
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_028_029_a_refused_rule_raises_its_alarm_which_outlives_a_restart_and_clears_when_the_rule_succeeds() {
    let f = site("automation-alarm", "0s");
    let first = iron_runtime::start(options(&f)).await.unwrap();
    let a = first.address;
    let raised = rule_alarm_becomes(a, "site.vent_far.hot", "UNACK_ACTIVE").await;
    assert_eq!(raised["priority"], 1, "{raised:#}");
    let ack = post(a, &format!("{FAR_ALARM}/acknowledge"), "{}").await;
    assert_eq!(ack.status, 200, "{}", ack.body);
    eventually("the other rule confirmed", || async {
        sent_by_rules(a).await.iter().any(|r| r["command"] == "site.vent_setpoint" && r["state"] == "CONFIRMED").then_some(())
    })
    .await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(rule_alarm(a, "site.vent_setpoint.hot").await["state"], "NORMAL", "a rule that succeeded has no alarm");
    assert_eq!(rule_alarm(a, "site.vent_far.hot").await["state"], "ACK_ACTIVE", "one refusal is announced once");
    first.shutdown().await.unwrap();

    let commands_file = f.project.join("config/commands/vent.yaml");
    std::fs::write(&commands_file, commands("1h")).unwrap();
    let second = iron_runtime::start(options(&f)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(rule_alarm(second.address, "site.vent_far.hot").await["state"], "ACK_ACTIVE", "a restart announces nothing again");
    second.shutdown().await.unwrap();

    std::fs::write(&commands_file, commands("0s").replace("max_step: 50", "max_step: 100").replace("value: 40", "value: 100")).unwrap();
    let third = iron_runtime::start(options(&f)).await.unwrap();
    rule_alarm_becomes(third.address, "site.vent_far.hot", "NORMAL").await;
    third.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_029_putting_a_rule_in_manual_clears_its_alarm() {
    let f = site("automation-alarm-manual", "0s");
    let site = iron_runtime::start(options(&f)).await.unwrap();
    let a = site.address;
    rule_alarm_becomes(a, "site.vent_far.hot", "UNACK_ACTIVE").await;
    assert_eq!(post(a, "/api/v1/manual", &manual("site", true)).await.status, 200);
    rule_alarm_becomes(a, "site.vent_far.hot", "UNACK_RTN").await;
    assert_eq!(post(a, "/api/v1/manual", &manual("site", false)).await.status, 200);
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(rule_alarm(a, "site.vent_far.hot").await["state"], "UNACK_RTN", "leaving manual raises nothing");
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_028_a_command_whose_feedback_never_comes_raises_the_alarm_of_its_rule() {
    let tags =
        format!("{TAGS}  stuck:\n    derived: \"site.vent_position * 0\"\n    type: float32\n    unit: \"%\"\n    range: [0, 100]\n");
    let command = vent_setpoint(r#"hot: { when: "site.temperature > 28", value: 40 }"#)
        .replace("feedback_tag: site.vent_position", "feedback_tag: site.stuck");
    let connections = common::connections(9);
    let files =
        [("config/tags/site.yaml", tags.as_str()), ("config/commands/vent.yaml", &command), ("config/connections.yaml", &connections)];
    let f = fixture("automation-alarm-feedback", &files);
    let site = iron_runtime::start(options(&f)).await.unwrap();
    rule_alarm_becomes(site.address, "site.vent_setpoint.hot", "UNACK_ACTIVE").await;
    let sent = sent_by_rules(site.address).await;
    assert_eq!((sent[0]["state"].as_str(), sent[0]["reason"].as_str()), (Some("FAILED"), Some("feedback_timeout")), "{sent:#?}");
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_028_a_rules_command_cut_off_by_a_crash_raises_the_alarm_at_the_next_start() {
    let f = site("automation-alarm-crash", "1h");
    command_journal(&f).issue(&far_command("before-crash")).unwrap();
    let site = iron_runtime::start(options(&f)).await.unwrap();
    rule_alarm_becomes(site.address, "site.vent_far.hot", "UNACK_ACTIVE").await;
    assert_eq!(rule_alarm(site.address, "site.vent_setpoint.hot").await["state"], "NORMAL");
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_029_a_command_sent_before_manual_raises_nothing_at_a_start_after_manual_was_left() {
    let f = site("automation-alarm-before-manual", "1h");
    let mut journal = command_journal(&f);
    let sent = far_command("before-manual");
    journal.issue(&sent).unwrap();
    for (manual, after) in [(true, 1), (false, 2)] {
        let ts = sent.issued_at.saturating_add(Millis::from_ms(after));
        let change =
            ManualChange { scope: "site.vent_far".into(), manual, identity: "bo".into(), role: "operator".into(), reason: None, ts };
        journal.change_manual(&change).unwrap();
    }
    drop(journal);
    let site = iron_runtime::start(options(&f)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert_eq!(rule_alarm(site.address, "site.vent_far.hot").await["state"], "NORMAL");
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_028_a_command_that_could_not_be_journaled_raises_the_alarm_of_its_rule() {
    let f = site("automation-alarm-unjournaled", "0s");
    let full = "CREATE TRIGGER full BEFORE INSERT ON commands BEGIN SELECT RAISE(ABORT, 'no room'); END;";
    command_journal(&f).raw().execute_batch(full).unwrap();
    let site = iron_runtime::start(options(&f)).await.unwrap();
    rule_alarm_becomes(site.address, "site.vent_far.hot", "UNACK_ACTIVE").await;
    assert!(sent_by_rules(site.address).await.is_empty());
    site.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_029_a_success_recorded_as_the_server_stopped_clears_the_alarm_at_the_next_start() {
    let f = site("automation-alarm-success", "0s");
    let first = iron_runtime::start(options(&f)).await.unwrap();
    rule_alarm_becomes(first.address, "site.vent_far.hot", "UNACK_ACTIVE").await;
    first.shutdown().await.unwrap();
    let mut journal = command_journal(&f);
    let sent = far_command("as-it-stopped");
    let id = journal.issue(&sent).unwrap();
    let confirmed = Event {
        state: "CONFIRMED".into(),
        kind: "final".into(),
        reason: None,
        observed: None,
        detail: None,
        ts: sent.issued_at.saturating_add(Millis::ONE),
    };
    journal.append(&id, &confirmed).unwrap();
    drop(journal);
    std::fs::write(f.project.join("config/commands/vent.yaml"), commands("1h")).unwrap();
    let second = iron_runtime::start(options(&f)).await.unwrap();
    rule_alarm_becomes(second.address, "site.vent_far.hot", "UNACK_RTN").await;
    second.shutdown().await.unwrap();
}
