use std::sync::Arc;
use std::time::Duration;

use iron_command::journal::NewCommand;
use iron_command::{Journal, Settings, SubmitError, SubmitRequest, Submitted};
use iron_domain::alarm_state::Role;
use iron_domain::command::CommandDef;
use iron_domain::path::{AreaName, CommandPath, EdgeId};
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::{Hello, Ownership, PROTOCOL_VERSION};
use iron_domain::{TagType, Value};
use iron_testkit::dir::TempDir;
use iron_transport::{in_process, Bus, Config, SystemClock};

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
    let mut def = CommandDef::new(TagType::Float32);
    def.limits = Some((0.0, 100.0));
    let definition = iron_command::Definition { def, grace: Millis::from_secs(9), unit: None, description: None };
    let definitions = [(CommandPath::parse("site.vent_setpoint").unwrap(), definition)].into_iter().collect();
    let settings = Settings { config_hash: "h".into(), identity: "local".into(), role: Role::Operator, retention: Millis::from_mins(10) };
    let running = iron_command::start(
        definitions,
        Journal::open(&path).unwrap(),
        commands,
        Arc::new(SystemClock),
        Arc::new(|_: &str| None),
        Arc::new(|_: &iron_command::Entry| {}),
        settings,
    )
    .unwrap();
    let request = |id: &str| SubmitRequest {
        command: "site.vent_setpoint".into(),
        value: Value::Number(40.0),
        request_id: id.into(),
        confirmed: true,
    };
    assert!(matches!(running.commander.submit(request("works")).await, Ok(Submitted::Issued(_))));
    assert!(session.commands.try_recv().is_some(), "a journaled command is handed over");
    let breaker = rusqlite::Connection::open(&path).unwrap();
    breaker.execute_batch("DROP TABLE events").unwrap();
    let refused = running.commander.submit(request("broken")).await;
    assert!(matches!(refused, Err(SubmitError::Journal(_))), "{refused:?}");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(session.commands.try_recv().is_none(), "nothing is sent that was not journaled first");
}
