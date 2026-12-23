use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use iron_command::journal::NewCommand;
use iron_command::{Journal, Running, Settings, SubmitError, SubmitRequest, Submitted};
use iron_domain::auth::Actor;
use iron_domain::command::CommandDef;
use iron_domain::path::{AreaName, CommandPath, EdgeId};
use iron_domain::rule::{NamedRule, RulePath};
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::{Hello, Ownership, PROTOCOL_VERSION};
use iron_domain::{TagType, Value};
use iron_testkit::dir::TempDir;
use iron_transport::{in_process, Bus, Clock, CommandSender, Config, EdgeSession, ManualClock, Mark, SystemClock};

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

fn vent() -> CommandDef {
    let mut def = CommandDef::new(TagType::Float32);
    def.limits = Some((0.0, 100.0));
    def
}

fn vent_service(rules: Vec<NamedRule>, journal: &std::path::Path, commands: CommandSender) -> Running {
    service_of(vent(), rules, journal, commands)
}

fn service_of(def: CommandDef, rules: Vec<NamedRule>, journal: &std::path::Path, commands: CommandSender) -> Running {
    let definition = iron_command::Definition { rules, ..iron_command::Definition::new(def, Millis::from_secs(9)) };
    let definitions = [(CommandPath::parse("site.vent_setpoint").unwrap(), definition)].into_iter().collect();
    let settings = Settings { config_hash: "h".into(), retention: Millis::from_mins(10) };
    let feedback: iron_command::FeedbackSource = Arc::new(|_: &str| None);
    let notice: iron_command::CorrectionNotice = Arc::new(|_: &iron_command::Entry| {});
    iron_command::start(definitions, Journal::open(journal).unwrap(), commands, Arc::new(SystemClock), feedback, notice, settings).unwrap()
}

fn vent_site(journal: &std::path::Path) -> (Running, EdgeSession) {
    site_with(vent(), Vec::new(), journal)
}

fn site_with(def: CommandDef, rules: Vec<NamedRule>, journal: &std::path::Path) -> (Running, EdgeSession) {
    let edge = EdgeId::parse("edge_01").unwrap();
    let ownership = vec![Ownership { edge: edge.clone(), areas: vec![AreaName::parse("site").unwrap()] }];
    let Bus { commands, edges, .. } = in_process(Config::new("site", "h", ownership), Arc::new(SystemClock)).unwrap();
    let session = edges.connect(Hello { edge, protocol_version: PROTOCOL_VERSION, config_hash: "h".into() }).unwrap();
    (service_of(def, rules, journal, commands), session)
}

fn to_vent(value: f64, request_id: &str, mark: Option<String>) -> SubmitRequest {
    SubmitRequest {
        command: "site.vent_setpoint".into(),
        value: Value::Number(value),
        request_id: request_id.into(),
        confirmed: true,
        mark,
    }
}

fn heard_ago(age: Millis) -> Option<String> {
    let then = ManualClock::new(Timestamp::from_epoch_ms(SystemClock.now().epoch_ms() - age.as_ms()));
    Some(Mark::now(&then).to_string())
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
    let (running, mut session) = vent_site(&path);
    let request = |id: &str| to_vent(40.0, id, None);
    assert!(matches!(running.commander.submit(request("works"), Actor::local()).await, Ok(Submitted::Issued(_))));
    assert!(session.commands.try_recv().is_some(), "a journaled command is handed over");
    let breaker = rusqlite::Connection::open(&path).unwrap();
    breaker.execute_batch("CREATE TRIGGER full BEFORE INSERT ON events BEGIN SELECT RAISE(ABORT, 'disk full'); END").unwrap();
    let refused = running.commander.submit(request("unwritten"), Actor::local()).await;
    assert!(matches!(&refused, Err(SubmitError::Journal(why)) if why.contains("disk full")), "{refused:?}");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(session.commands.try_recv().is_none(), "the record comes before the command");
    breaker.execute_batch("DROP TABLE events").unwrap();
    let refused = running.commander.submit(request("broken"), Actor::local()).await;
    assert!(matches!(refused, Err(SubmitError::Journal(_))), "{refused:?}");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(session.commands.try_recv().is_none(), "nothing is sent that was not journaled first");
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_023_the_command_service_refuses_a_rule_in_manual_and_the_journal_keeps_manual_across_reopening() {
    use iron_command::{ManualError, ManualRequest};
    use iron_domain::rule::{Condition, RuleDef, Trigger};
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
    let breaker = rusqlite::Connection::open(&path).unwrap();
    breaker
        .execute_batch(
            "CREATE TRIGGER unreadable AFTER INSERT ON manual
             BEGIN INSERT INTO manual (scope, manual, identity, role, ts) VALUES ('other', 1, x'00', '', 0); END",
        )
        .unwrap();
    let manual = |scope: &str, manual: bool| ManualRequest { scope: scope.into(), manual, reason: Some("maintenance".into()), mark: None };
    let commander = &running.commander;
    let unknown = commander.change_manual(manual("site.other", true), &Actor::local()).await;
    assert_eq!(unknown, Err(ManualError::UnknownScope));
    let now = commander.change_manual(manual("site.vent_setpoint", true), &Actor::local()).await;
    let now = now.expect("a change that is journaled is never reported as nothing changed, even when the list cannot be read back");
    breaker
        .execute_batch("DROP TRIGGER unreadable; DROP TRIGGER manual_append_only_delete; DELETE FROM manual WHERE scope = 'other'")
        .unwrap();
    assert_eq!(now.iter().map(|c| c.scope.as_str()).collect::<Vec<_>>(), ["site.vent_setpoint"]);
    let request = |id: &str| SubmitRequest {
        command: command.to_string(),
        value: Value::Number(40.0),
        request_id: id.into(),
        confirmed: false,
        mark: None,
    };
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

struct SetClock(AtomicI64);

impl Clock for SetClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_epoch_ms(self.0.load(Ordering::SeqCst))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_013_a_stop_passes_the_cooldown_for_a_person_and_a_rule_and_starts_stay_apart_across_a_restart() {
    let dir = TempDir::new("command-journal-cooldown");
    let path = dir.join("commands.db");
    let clock = Arc::new(SetClock(AtomicI64::new(1_000_000)));
    let start = || {
        let mut def = CommandDef::new(TagType::Bool);
        def.cooldown = Some(Millis::from_secs(10));
        let definition = iron_command::Definition::new(def, Millis::from_secs(9));
        let definitions = [(CommandPath::parse("pump_1.run").unwrap(), definition)].into_iter().collect();
        let Bus { commands, .. } = in_process(Config::new("site", "h", Vec::new()), clock.clone()).unwrap();
        let settings = Settings { config_hash: "h".into(), retention: Millis::from_mins(10) };
        let journal = Journal::open(&path).unwrap();
        iron_command::start(definitions, journal, commands, clock.clone(), Arc::new(|_: &str| None), Arc::new(|_| {}), settings).unwrap()
    };
    let rule = RulePath::parse("pump_1.run.demand").unwrap().actor();
    let mut running = start();
    let steps = [
        (0, true, Actor::local(), None),
        (1, false, Actor::local(), None),
        (2, false, rule.clone(), None),
        (3, true, Actor::local(), Some("cooldown")),
        (4, true, rule.clone(), Some("cooldown")),
        (5, false, Actor::local(), None),
        (10, true, rule.clone(), None),
        (11, false, rule, None),
        (19, true, Actor::local(), Some("cooldown")),
        (20, true, Actor::local(), None),
    ];
    for (second, value, actor, refused) in steps {
        if second == 4 {
            running.task.abort();
            let _ = running.task.await;
            running = start();
        }
        clock.0.store(1_000_000 + second * 1_000, Ordering::SeqCst);
        let request = SubmitRequest {
            command: "pump_1.run".into(),
            value: Value::Bool(value),
            request_id: format!("r-{second}"),
            confirmed: true,
            mark: None,
        };
        let code = match running.commander.submit(request, actor).await.unwrap() {
            Submitted::Issued(_) => None,
            Submitted::Refused { code, .. } => Some(code),
            other => panic!("second {second}: {other:?}"),
        };
        assert_eq!(code.as_deref(), refused, "second {second}, value {value}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_034_a_late_request_sends_nothing_leaves_no_record_and_its_id_can_be_used_again() {
    let dir = TempDir::new("command-journal-late");
    let (running, mut session) = vent_site(&dir.join("commands.db"));
    let commander = &running.commander;
    let stop = commander.submit(to_vent(0.0, "stop", heard_ago(Millis::ZERO)), Actor::local()).await;
    assert!(matches!(stop, Ok(Submitted::Issued(_))), "{stop:?}");
    assert!(session.commands.try_recv().is_some());
    let start = commander.submit(to_vent(100.0, "start", heard_ago(Millis::from_secs(11))), Actor::local()).await;
    assert_eq!(start, Err(SubmitError::Late));
    assert!(session.commands.try_recv().is_none(), "an old start never runs after a newer stop");
    assert_eq!(commander.recent(10).await.unwrap().len(), 1, "a late request leaves no record");
    let again = commander.submit(to_vent(100.0, "start", heard_ago(Millis::ZERO)), Actor::local()).await;
    assert!(matches!(again, Ok(Submitted::Issued(_))), "{again:?}");
    let repeated = commander.submit(to_vent(100.0, "start", heard_ago(Millis::from_secs(11))), Actor::local()).await;
    assert!(matches!(repeated, Ok(Submitted::Duplicate(_))), "a request already carried out is answered with its record: {repeated:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_034_a_request_confirmed_before_the_last_issue_of_its_command_sends_nothing() {
    let dir = TempDir::new("command-journal-superseded");
    let before = heard_ago(Millis::ZERO);
    let (running, mut session) = vent_site(&dir.join("commands.db"));
    let commander = &running.commander;
    assert_eq!(commander.submit(to_vent(100.0, "before", before), Actor::local()).await, Err(SubmitError::Superseded { restarted: true }));
    let (first_screen, second_screen) = (heard_ago(Millis::ZERO), heard_ago(Millis::ZERO));
    let stop = commander.submit(to_vent(0.0, "stop", first_screen), Actor::local()).await;
    assert!(matches!(stop, Ok(Submitted::Issued(_))), "{stop:?}");
    assert!(session.commands.try_recv().is_some());
    let start = commander.submit(to_vent(100.0, "start", second_screen), Actor::local()).await;
    assert_eq!(start, Err(SubmitError::Superseded { restarted: false }));
    assert!(session.commands.try_recv().is_none(), "an old start never runs after a newer stop");
    assert_eq!(commander.recent(10).await.unwrap().len(), 1, "it leaves no record");
    let again = commander.submit(to_vent(100.0, "start", Some(commander.mark())), Actor::local()).await;
    assert!(matches!(again, Ok(Submitted::Issued(_))), "{again:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_034_false_of_a_bool_command_is_never_held_back_by_a_newer_issue() {
    let dir = TempDir::new("command-journal-stop");
    let (running, mut session) = site_with(CommandDef::new(TagType::Bool), Vec::new(), &dir.join("commands.db"));
    let request = |on: bool, id: &str, mark: Option<String>| SubmitRequest { value: Value::Bool(on), ..to_vent(0.0, id, mark) };
    let commander = &running.commander;
    let (old, older) = (heard_ago(Millis::ZERO), heard_ago(Millis::ZERO));
    let start = commander.submit(request(true, "start", Some(commander.mark())), Actor::local()).await;
    assert!(matches!(start, Ok(Submitted::Issued(_))), "{start:?}");
    let stop = commander.submit(request(false, "stop", old), Actor::local()).await;
    assert!(matches!(stop, Ok(Submitted::Issued(_))), "{stop:?}");
    assert_eq!(
        commander.submit(request(true, "late start", older), Actor::local()).await,
        Err(SubmitError::Superseded { restarted: false })
    );
    let sent = [session.commands.try_recv(), session.commands.try_recv(), session.commands.try_recv()];
    assert_eq!(sent.map(|c| c.map(|c| c.value)), [Some(Value::Bool(true)), Some(Value::Bool(false)), None]);
}

#[tokio::test(flavor = "multi_thread")]
async fn req_cmd_035_a_command_whose_record_cannot_be_read_after_sending_is_unknown_not_unsent() {
    let dir = TempDir::new("command-journal-unreadable");
    let path = dir.join("commands.db");
    let (running, mut session) = vent_site(&path);
    let breaker = rusqlite::Connection::open(&path).unwrap();
    breaker
        .execute_batch(
            "CREATE TRIGGER unreadable AFTER INSERT ON commands
             BEGIN INSERT INTO events (id, state, kind, ts) VALUES (NEW.id, x'00', 'issued', 0); END",
        )
        .unwrap();
    let answer = running.commander.submit(to_vent(40.0, "r-1", None), Actor::local()).await;
    let sent = session.commands.try_recv().expect("the command was sent").id;
    assert_eq!(answer, Err(SubmitError::OutcomeUnknown { request_id: "r-1".into(), id: Some(sent) }));
    let again = running.commander.submit(to_vent(40.0, "r-1", None), Actor::local()).await;
    assert_eq!(again, Err(SubmitError::OutcomeUnknown { request_id: "r-1".into(), id: None }));
    assert!(session.commands.try_recv().is_none(), "a repeat never writes twice");
}

#[test]
fn req_cmd_036_every_reason_a_command_can_end_with_has_a_plain_sentence() {
    use iron_domain::auth::Role;
    use iron_domain::command::{explain, DeviceRefusal, Execution, Refusal};
    use iron_transport::UndeliveredReason;
    let executions = [
        Execution::ReadBack { observed: Value::Bool(true), matches: false },
        Execution::Exception(0x02),
        Execution::Exception(0x04),
        Execution::Refused(DeviceRefusal::UserAccessDenied),
        Execution::Down,
        Execution::Busy,
        Execution::Superseded,
        Execution::LineNoisy,
        Execution::Expired,
        Execution::Unknown,
        Execution::ReadBackFailed,
        Execution::Unencodable,
    ];
    let undelivered = [
        UndeliveredReason::NoOwner,
        UndeliveredReason::EdgeOffline,
        UndeliveredReason::ExecutorOffline,
        UndeliveredReason::EdgeBusy,
        UndeliveredReason::Ttl,
        UndeliveredReason::ConfigMismatch,
    ];
    let ty = TagType::Int16;
    let refusals = [
        Refusal::Role { required: Role::Admin, actual: Role::Viewer },
        Refusal::ConfirmationRequired,
        Refusal::Cooldown { ty: TagType::Bool, remaining: Millis::from_ms(7_963) },
        Refusal::Cooldown { ty, remaining: Millis::from_ms(7_963) },
        Refusal::Kind { ty },
        Refusal::NotFinite,
        Refusal::NotWhole { ty },
        Refusal::OutOfType { ty },
        Refusal::OutOfLimits { low: 0.0, high: 100.0 },
        Refusal::FeedbackUnknown { tag: "site.level".into() },
        Refusal::MaxStep { from: 10.0, max_step: 5.0 },
    ];
    let mut reasons: Vec<String> = executions.iter().filter_map(Execution::reason).collect();
    reasons.extend(undelivered.map(|u| u.code().to_string()));
    reasons.extend(refusals.iter().map(|r| r.code().to_string()));
    reasons.extend(["feedback_timeout", "duplicate", "no_clock_estimate", "unknown_command", iron_command::MANUAL].map(String::from));
    let told = reasons.iter().map(|code| explain(code)).chain(refusals.iter().map(ToString::to_string));
    for sentence in told {
        assert!(!sentence.contains("no words for") && !sentence.contains('_') && !sentence.contains("7963"), "{sentence}");
        assert!(sentence.split(' ').count() >= 4, "{sentence}");
    }
    assert!(refusals[2].to_string().contains("wait 8 s") && refusals[3].to_string().contains("wait 8 s"));
    assert!(explain("made_up").contains("made_up"), "an unknown code is still told");
}

#[test]
fn req_cmd_036_every_answer_a_device_can_refuse_with_says_what_to_check() {
    use iron_domain::command::{explain, DeviceRefusal, Execution};
    let s7 = ["access_denied", "address_out_of_range", "type_not_supported", "object_does_not_exist"];
    let opcua = [
        "BadNodeIdUnknown",
        "BadNodeIdInvalid",
        "BadAttributeIdInvalid",
        "BadNotWritable",
        "BadWriteNotSupported",
        "BadUserAccessDenied",
        "BadTypeMismatch",
        "BadOutOfRange",
        "BadSecurityModeInsufficient",
    ];
    let statuses: Vec<&str> = s7.into_iter().chain(opcua).collect();
    assert_eq!(DeviceRefusal::ALL.iter().map(|r| r.name()).collect::<Vec<_>>(), statuses, "the only statuses a driver can return");
    let modbus = (0..=u8::MAX).filter_map(|code| Execution::Exception(code).reason());
    let reasons = statuses.iter().map(|status| format!("refused_{status}")).chain(modbus);
    for reason in reasons {
        let sentence = explain(&reason);
        let code = reason.trim_start_matches("exception_").trim_start_matches("refused_");
        assert!(sentence.contains("check"), "{reason}: {sentence}");
        let names_the_code = sentence.split(|c: char| !c.is_alphanumeric()).any(|word| word == code);
        assert!(!sentence.contains("no words for") && !sentence.contains('_') && !names_the_code, "{reason}: {sentence}");
    }
    assert!(explain("refused_access_denied").contains("PUT/GET"));
}

#[test]
fn req_cmd_036_a_sentence_is_true_for_every_case_its_reason_covers() {
    use iron_domain::command::{explain, OUTCOME_UNKNOWN};
    assert!(explain("duplicate").contains("may have been taken"), "it covers a command issued before the edge started");
    assert!(!explain(OUTCOME_UNKNOWN).contains("no final answer"), "it covers the exceptions a device did answer with");
}

#[test]
fn req_cmd_036_an_old_refusal_reads_as_the_sentence_of_its_reason_and_keeps_its_stored_text() {
    let mut journal = Journal::open_in_memory().unwrap();
    let old = "this command requires confirmation: send \"confirmed\": true (config/commands/)";
    let id = journal.refuse(&new_command("r-old"), "confirmation_required", old).unwrap();
    let record = journal.entry(&id).unwrap().unwrap().to_json();
    assert_eq!(record["explanation"], iron_domain::command::explain("confirmation_required"));
    assert_eq!(record["events"][0]["detail"], old);
}
