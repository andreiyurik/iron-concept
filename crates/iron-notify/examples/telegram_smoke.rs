use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use iron_domain::alarm_state::Action;
use iron_domain::auth::{Actor, Role};
use iron_domain::path::TagPath;
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage};
use iron_domain::{Quality, Value};
use iron_notify::{Channel, Dispatch, HttpPing, Ping, Settings, Telegram};
use iron_server::{AlarmJournal, Notifier, TagState};

const CHAT_VARIABLE: &str = "IRON_SMOKE_CHAT";

const TAGS: &str = "smoke:
  temperature:
    source: \"sim://sine:20:30:60s\"
    type: float32
    range: [0, 100]
    alarms:
      high: { limit: 25, priority: 1, message: \"Smoke test: <not markup> & no action needed\" }
";

fn now() -> Timestamp {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(Timestamp::EPOCH, Timestamp::from_system)
}

fn smoke_tag() -> TagPath {
    TagPath::parse("smoke.temperature").unwrap_or_else(|e| panic!("{e}"))
}

fn main() -> ExitCode {
    let Some(chat) = std::env::var(CHAT_VARIABLE).ok().filter(|c| !c.trim().is_empty()) else {
        eprintln!("set {CHAT_VARIABLE} to your chat id and IRON_TELEGRAM_TOKEN to your bot's token");
        return ExitCode::from(2);
    };
    let telegram = Telegram::from_env();
    if let Err(e) = telegram.ready() {
        eprintln!("{e}");
        return ExitCode::from(2);
    }
    let notifications = format!(
        "recipients:\n  me:\n    telegram: \"{}\"\npolicies:\n  critical:\n    - notify: [me]\nliveness:\n  notify: [me]\n",
        chat.trim()
    );
    let mut files = iron_config::Files::new();
    files.insert("config/tags/smoke.yaml".into(), TAGS.into());
    files.insert("config/notifications.yaml".into(), notifications);
    let checked = iron_config::check(&files);
    if !checked.report.is_valid() {
        eprint!("{}", checked.report.text());
        return ExitCode::from(2);
    }
    let dir = std::env::temp_dir().join(format!("iron-telegram-smoke-{}-{}", std::process::id(), now().epoch_ms()));
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("{}: {e}", dir.display());
        return ExitCode::FAILURE;
    }
    let ping = HttpPing::from_env().map(|p| Box::new(p) as Box<dyn Ping>);
    let opened = Dispatch::open(&dir.join("notify.db"), &checked.project, vec![Box::new(telegram)], ping, Settings::default());
    let (mut dispatch, mut journal) = match (opened, AlarmJournal::open_in_memory(&checked.project)) {
        (Ok(d), Ok(j)) => (d, j),
        (Err(e), _) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
        (_, Err(e)) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let mut hook = dispatch.hook();
    let value = TagState { value: Some(Value::Number(27.5)), quality: Quality::Good, ts: now(), clock_suspect: false };
    let event = DataMessage::Alarm(AlarmEvent { tag: smoke_tag(), alarm: "high".into(), transition: AlarmTransition::Active, ts: now() });
    match journal.apply(&[event], &[], now()) {
        Ok(entries) => entries.iter().for_each(|e| hook.notify(e, None, Some(&value))),
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    }
    let mut acknowledged = false;
    let deadline = now().saturating_add(Millis::from_mins(2));
    while now() < deadline {
        if let Err(e) = dispatch.pump(now()) {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
        for event in dispatch.take_events() {
            println!("{event}");
        }
        let health = dispatch.health("telegram").cloned().unwrap_or_default();
        if health.queued == 0 && health.delivered > 0 {
            if acknowledged {
                println!("done: {} message(s) delivered; check the chat", health.delivered);
                let _ = std::fs::remove_dir_all(&dir);
                return ExitCode::SUCCESS;
            }
            let actor = Actor { identity: "smoke-test".into(), role: Role::Operator };
            match journal.act(&smoke_tag(), "high", &Action::Acknowledge, &actor, now()) {
                Ok(entries) => entries.iter().for_each(|e| hook.notify(e, None, None)),
                Err(e) => {
                    eprintln!("{e}");
                    return ExitCode::FAILURE;
                }
            }
            acknowledged = true;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let health = dispatch.health("telegram").cloned().unwrap_or_default();
    eprintln!("not delivered within two minutes: failing={} last error: {}", health.failing, health.last_error.unwrap_or_default());
    ExitCode::FAILURE
}
