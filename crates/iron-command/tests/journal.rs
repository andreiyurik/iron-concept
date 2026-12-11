use std::sync::Arc;
use std::time::Duration;

use iron_command::journal::NewCommand;
use iron_command::{Journal, Running, Settings, SubmitError, SubmitRequest, Submitted};
use iron_domain::auth::Actor;
use iron_domain::command::CommandDef;
use iron_domain::path::{AreaName, CommandPath, EdgeId};
use iron_domain::rule::NamedRule;
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::{Hello, Ownership, PROTOCOL_VERSION};
use iron_domain::{TagType, Value};
use iron_testkit::dir::TempDir;
use iron_transport::{in_process, Bus, CommandSender, Config, SystemClock};

fn new_command(request_id: &str) -> NewCommand {
    NewCommand {
        request_id: request_id.to_string(),
        command: "site.vent_setpoint".to_string(),
        value: Value::Number(40.0),
        previous: Some(Value::Number(0.0)),
        issued_at: Timestamp::from_epoch_ms(1_000),
        ttl: Millis::from_secs(10),
        deadline: Timestamp::from_epoch_ms(30_000),
        awaits_feedback: true,
        config_hash: "h".to_string(),
        identity: "local".to_string(),
        role: "operator".to_string(),
        confirmed: true,
    }
}

fn vent_service(rules: Vec<NamedRule>, journal: &std::path::Path, commands: CommandSender) -> Running {
    let mut def = CommandDef::new(TagType::Float32);
    def.limits = Some((0.0, 100.0));
    let definition = iron_command::Definition { rules, ..iron_command::Definition::new(def, Millis::from_secs(9)) };
    let definitions = [(CommandPath::parse("site.vent_setpoint").unwrap(), definition)].into_iter().collect();
    let settings = Settings { config_hash: "h".into(), retention: Millis::from_mins(10) };
    let feedback: iron_command::FeedbackSource = Arc::new(|_: &str| None);
    let notice: iron_command::CorrectionNotice = Arc::new(|_: &iron_command::Entry| {});
    iron_command::start(definitions, Journal::open(journal).unwrap(), commands, Arc::new(SystemClock), feedback, notice, settings).unwrap()
}

#[test]
fn req_cmd_014_the_store_itself_refuses_to_change_or_delete_a_record() {
    let dir = TempDir::new("command-journal-append-only");
    let path = dir.join("commands.db");
    let mut journal = Journal::open(&path).unwrap();
    let id = journal.issue(&new_command("r-1")).unwrap();
    drop(journal);
    let raw = rusqlite::Connection::open(&path).unwrap();
    for sql in [
        "UPDATE commands SET value = '100' WHERE id = ?1",
        "DELETE FROM commands WHERE id = ?1",
        "UPDATE events SET state = 'CONFIRMED' WHERE id = ?1",
        "DELETE FROM events WHERE id = ?1",
        "INSERT OR REPLACE INTO commands SELECT seq, id, request_id, command, '100', previous, issued_at, ttl, deadline, awaits_feedback, config_hash, identity, role, confirmed FROM commands WHERE id = ?1",
        "INSERT OR REPLACE INTO events SELECT seq, id, 'CONFIRMED', kind, reason, observed, detail, ts FROM events WHERE id = ?1",
    ] {
        let error = raw.execute(sql, [&id]).unwrap_err().to_string();
        assert!(error.contains("append-only"), "{sql}: {error}");
    }
    let journal = Journal::open(&path).unwrap();
    let entry = journal.entry(&id).unwrap().unwrap();
    assert_eq!((entry.request.value, entry.state()), (Value::Number(40.0), "ISSUED".to_string()));
}

#[test]
fn req_cmd_015_a_request_id_is_unique_in_the_store_across_reopening() {
    let dir = TempDir::new("command-journal-request-id");
    let path = dir.join("commands.db");
    let mut journal = Journal::open(&path).unwrap();
    let first = journal.issue(&new_command("r-1")).unwrap();
    drop(journal);
    let mut journal = Journal::open(&path).unwrap();
    assert_eq!(journal.by_request("r-1").unwrap().unwrap().id, first);
    assert!(journal.issue(&new_command("r-1")).is_err(), "the store refuses a second command with the same request_id");
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_002_a_command_that_cannot_be_journaled_is_refused_and_never_sent() {
    let dir = TempDir::new("command-journal-failure");
    let path = dir.join("commands.db");
    let edge = EdgeId::parse("edge_01").unwrap();
    let ownership = vec![Ownership { edge: edge.clone(), areas: vec![AreaName::parse("site").unwrap()] }];
    let Bus { commands, edges, .. } = in_process(Config::new("site", "h", ownership), Arc::new(SystemClock)).unwrap();
    let mut session = edges.connect(Hello { edge, protocol_version: PROTOCOL_VERSION, config_hash: "h".into() }).unwrap();
    let running = vent_service(Vec::new(), &path, commands);
    let request = |id: &str| SubmitRequest {
        command: "site.vent_setpoint".into(),
        value: Value::Number(40.0),
        request_id: id.into(),
        confirmed: true,
    };
    assert!(matches!(running.commander.submit(request("works"), Actor::local()).await, Ok(Submitted::Issued(_))));
    assert!(session.commands.try_recv().is_some(), "a journaled command is handed over");
    let breaker = rusqlite::Connection::open(&path).unwrap();
    breaker.execute_batch("DROP TABLE events").unwrap();
    let refused = running.commander.submit(request("broken"), Actor::local()).await;
    assert!(matches!(refused, Err(SubmitError::Journal(_))), "{refused:?}");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(session.commands.try_recv().is_none(), "nothing is sent that was not journaled first");
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_023_the_command_service_refuses_a_rule_in_manual_and_the_journal_keeps_manual_across_reopening() {
    use iron_command::{ManualError, ManualRequest};
    use iron_domain::rule::{Condition, RuleDef, RulePath, Trigger};
    let dir = TempDir::new("command-journal-manual");
    let path = dir.join("commands.db");
    let Bus { commands, .. } = in_process(Config::new("site", "h", Vec::new()), Arc::new(SystemClock)).unwrap();
    let rule = RuleDef {
        trigger: Trigger::Condition { when: Condition::parse("site.temperature > 28").unwrap(), until: None },
        on_delay: Millis::ZERO,
        off_delay: Millis::ZERO,
        value: Value::Number(40.0),
        release: None,
    };
    let running = vent_service(vec![NamedRule { name: "hot".into(), def: rule }], &path, commands);
    let command = CommandPath::parse("site.vent_setpoint").unwrap();
    let rule = RulePath::new(&command, "hot");
    let manual = |scope: &str, manual: bool| ManualRequest { scope: scope.into(), manual, reason: Some("maintenance".into()) };
    let commander = &running.commander;
    let unknown = commander.change_manual(manual("site.other", true), &Actor::local()).await;
    assert_eq!(unknown, Err(ManualError::UnknownScope));
    let now = commander.change_manual(manual("site.vent_setpoint", true), &Actor::local()).await.unwrap();
    assert_eq!(now.iter().map(|c| c.scope.as_str()).collect::<Vec<_>>(), ["site.vent_setpoint"]);
    let request =
        |id: &str| SubmitRequest { command: command.to_string(), value: Value::Number(40.0), request_id: id.into(), confirmed: false };
    let Ok(Submitted::Refused { code, entry, .. }) = commander.submit(request("r-1"), rule.actor()).await else {
        panic!("a rule in manual must be refused")
    };
    let recorded = (code.as_str(), entry.request.identity.as_str(), entry.request.role.as_str());
    assert_eq!(recorded, ("manual", "rule:site.vent_setpoint.hot", "operator"));
    let person = commander.submit(request("r-2"), Actor::local()).await;
    assert!(!matches!(person, Ok(Submitted::Refused { .. })), "manual holds rules, not people: {person:?}");
    commander.change_manual(manual("site.vent_setpoint", false), &Actor::local()).await.unwrap();
    commander.change_manual(manual("site", true), &Actor::local()).await.unwrap();
    drop(running);
    let reopened = Journal::open(&path).unwrap().in_manual().unwrap();
    assert_eq!(reopened.iter().map(|c| (c.scope.as_str(), c.identity.as_str())).collect::<Vec<_>>(), [("site", "local")]);
    let Bus { commands, .. } = in_process(Config::new("site", "h", Vec::new()), Arc::new(SystemClock)).unwrap();
    let without_rules = vent_service(Vec::new(), &path, commands);
    let commander = &without_rules.commander;
    assert_eq!(commander.change_manual(manual("site", true), &Actor::local()).await, Err(ManualError::UnknownScope));
    let cleared = commander.change_manual(manual("site", false), &Actor::local()).await;
    assert_eq!(cleared, Ok(Vec::new()), "a scope left in manual by a removed rule can always be taken out of it");
    assert!(commander.in_manual().is_empty());
}
