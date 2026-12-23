use std::fmt;
use std::path::Path;

use iron_domain::command::{explain, may_have_happened, Recorded, ISSUED, OUTCOME_UNKNOWN, READBACK_FAILED};
use iron_domain::rule::RulePath;
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::CommandState;
use iron_domain::Value;
use iron_sqlite::{Migration, Profile};
use rusqlite::{params, Connection, OptionalExtension, Row, TransactionBehavior};
use serde_json::{json, Value as JsonValue};

pub const RESTART_DETAIL: &str = "the server stopped while the command was in flight; the write may or may not have happened";
pub const MAX_COMMAND_NAME: usize = 128;

pub const MIGRATIONS: &[Migration] = &[
    Migration { version: 1, sql: V1_TABLES },
    Migration { version: 2, sql: V2_APPEND_ONLY },
    Migration { version: 3, sql: V3_NO_REPLACE },
    Migration { version: 4, sql: V4_MANUAL },
];

const V4_MANUAL: &str = "
CREATE TABLE manual (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    scope TEXT NOT NULL,
    manual INTEGER NOT NULL,
    identity TEXT NOT NULL,
    role TEXT NOT NULL,
    reason TEXT,
    ts INTEGER NOT NULL
);
CREATE INDEX manual_by_scope ON manual(scope, seq);
CREATE TRIGGER manual_append_only_update BEFORE UPDATE ON manual
    BEGIN SELECT RAISE(ABORT, 'the command journal is append-only'); END;
CREATE TRIGGER manual_append_only_delete BEFORE DELETE ON manual
    BEGIN SELECT RAISE(ABORT, 'the command journal is append-only'); END;
CREATE TRIGGER manual_no_replace BEFORE INSERT ON manual
    WHEN EXISTS (SELECT 1 FROM manual WHERE seq = NEW.seq)
    BEGIN SELECT RAISE(ABORT, 'the command journal is append-only'); END;
";

const V3_NO_REPLACE: &str = "
CREATE TRIGGER commands_no_replace BEFORE INSERT ON commands
    WHEN EXISTS (SELECT 1 FROM commands WHERE id = NEW.id OR request_id = NEW.request_id OR seq = NEW.seq)
    BEGIN SELECT RAISE(ABORT, 'the command journal is append-only'); END;
CREATE TRIGGER events_no_replace BEFORE INSERT ON events
    WHEN EXISTS (SELECT 1 FROM events WHERE seq = NEW.seq)
    BEGIN SELECT RAISE(ABORT, 'the command journal is append-only'); END;
";

const V2_APPEND_ONLY: &str = "
CREATE TRIGGER commands_append_only_update BEFORE UPDATE ON commands
    BEGIN SELECT RAISE(ABORT, 'the command journal is append-only'); END;
CREATE TRIGGER commands_append_only_delete BEFORE DELETE ON commands
    BEGIN SELECT RAISE(ABORT, 'the command journal is append-only'); END;
CREATE TRIGGER events_append_only_update BEFORE UPDATE ON events
    BEGIN SELECT RAISE(ABORT, 'the command journal is append-only'); END;
CREATE TRIGGER events_append_only_delete BEFORE DELETE ON events
    BEGIN SELECT RAISE(ABORT, 'the command journal is append-only'); END;
";

const V1_TABLES: &str = "
CREATE TABLE IF NOT EXISTS commands (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    request_id TEXT NOT NULL UNIQUE,
    command TEXT NOT NULL,
    value TEXT NOT NULL,
    previous TEXT,
    issued_at INTEGER NOT NULL,
    ttl INTEGER NOT NULL,
    deadline INTEGER NOT NULL,
    awaits_feedback INTEGER NOT NULL,
    config_hash TEXT NOT NULL,
    identity TEXT NOT NULL,
    role TEXT NOT NULL,
    confirmed INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS events (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL REFERENCES commands(id),
    state TEXT NOT NULL,
    kind TEXT NOT NULL,
    reason TEXT,
    observed TEXT,
    detail TEXT,
    ts INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS events_by_command ON events(id, seq);
CREATE INDEX IF NOT EXISTS commands_by_name ON commands(command, seq);
";

#[derive(Debug)]
pub enum JournalError {
    Store(iron_sqlite::Error),
    Sqlite(rusqlite::Error),
}

impl fmt::Display for JournalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JournalError::Store(e) => write!(f, "the command journal cannot be opened: {e}"),
            JournalError::Sqlite(e) => write!(f, "the command journal failed: {e}"),
        }
    }
}

impl std::error::Error for JournalError {}

impl From<rusqlite::Error> for JournalError {
    fn from(e: rusqlite::Error) -> JournalError {
        JournalError::Sqlite(e)
    }
}

impl From<iron_sqlite::Error> for JournalError {
    fn from(e: iron_sqlite::Error) -> JournalError {
        JournalError::Store(e)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewCommand {
    pub request_id: String,
    pub command: String,
    pub value: Value,
    pub previous: Option<Value>,
    pub issued_at: Timestamp,
    pub ttl: Millis,
    pub deadline: Timestamp,
    pub awaits_feedback: bool,
    pub config_hash: String,
    pub identity: String,
    pub role: String,
    pub confirmed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualChange {
    pub scope: String,
    pub manual: bool,
    pub identity: String,
    pub role: String,
    pub reason: Option<String>,
    pub ts: Timestamp,
}

impl ManualChange {
    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        json!({ "scope": self.scope, "identity": self.identity, "role": self.role, "reason": self.reason, "ts": self.ts.epoch_ms() })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub state: String,
    pub kind: String,
    pub reason: Option<String>,
    pub observed: Option<Value>,
    pub detail: Option<String>,
    pub ts: Timestamp,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: String,
    pub request: NewCommand,
    pub events: Vec<Event>,
}

impl Entry {
    #[must_use]
    pub fn final_event(&self) -> Option<&Event> {
        self.events.iter().find(|e| e.kind == Recorded::Final.name())
    }

    #[must_use]
    pub fn issued(&self) -> bool {
        self.events.iter().any(|e| e.state == ISSUED)
    }

    #[must_use]
    pub fn state(&self) -> String {
        if let Some(done) = self.final_event() {
            return done.state.clone();
        }
        self.events.iter().rev().find(|e| e.kind == Recorded::Transition.name()).map_or_else(|| ISSUED.to_string(), |e| e.state.clone())
    }

    #[must_use]
    pub fn outcome_unknown(&self) -> bool {
        self.final_event().is_some_and(|e| e.state == CommandState::Failed.name() && may_have_happened(e.reason.as_deref()))
    }

    #[must_use]
    pub fn verified(&self) -> bool {
        let state = self.state();
        let unverified = self.events.iter().any(|e| e.reason.as_deref() == Some(READBACK_FAILED));
        state == CommandState::Confirmed.name() || (state == CommandState::Executed.name() && !unverified)
    }

    #[must_use]
    pub fn corrections(&self) -> Vec<&Event> {
        self.events.iter().filter(|e| e.kind == Recorded::Correction.name()).collect()
    }

    #[must_use]
    pub fn explanation(&self) -> Option<String> {
        let done = self.final_event()?;
        let refused_by_the_service = done.state == CommandState::Rejected.name();
        done.detail.clone().filter(|_| refused_by_the_service).or_else(|| done.reason.as_deref().map(explain))
    }

    #[must_use]
    pub fn to_json(&self) -> JsonValue {
        let r = &self.request;
        let done = self.final_event();
        json!({
            "id": self.id,
            "request_id": r.request_id,
            "command": r.command,
            "value": value_json(Some(r.value)),
            "previous": value_json(r.previous),
            "issued_at": r.issued_at.epoch_ms(),
            "ttl": r.ttl.as_ms(),
            "deadline": r.deadline.epoch_ms(),
            "awaits_feedback": r.awaits_feedback,
            "identity": r.identity,
            "role": r.role,
            "confirmed": r.confirmed,
            "state": self.state(),
            "final": done.is_some(),
            "reason": done.and_then(|e| e.reason.clone()),
            "explanation": self.explanation(),
            "outcome_unknown": self.outcome_unknown(),
            "verified": self.verified(),
            "corrections": self.corrections().len(),
            "events": self.events.iter().map(|e| json!({
                "state": e.state,
                "kind": e.kind,
                "reason": e.reason,
                "observed": value_json(e.observed),
                "detail": e.detail,
                "ts": e.ts.epoch_ms(),
            })).collect::<Vec<_>>(),
        })
    }
}

#[must_use]
pub fn value_json(value: Option<Value>) -> JsonValue {
    match value {
        Some(Value::Bool(b)) => JsonValue::Bool(b),
        Some(Value::Number(n)) => serde_json::Number::from_f64(n).map_or(JsonValue::Null, JsonValue::Number),
        None => JsonValue::Null,
    }
}

fn stored(value: Option<Value>) -> Option<String> {
    value.map(|v| value_json(Some(v)).to_string())
}

fn restored(text: Option<String>) -> Option<Value> {
    match serde_json::from_str::<JsonValue>(&text?).ok()? {
        JsonValue::Bool(b) => Some(Value::Bool(b)),
        JsonValue::Number(n) => n.as_f64().map(Value::Number),
        _ => None,
    }
}

pub struct Journal {
    conn: Connection,
}

const COMMAND_COLUMNS: &str =
    "id, request_id, command, value, previous, issued_at, ttl, deadline, awaits_feedback, config_hash, identity, role, confirmed";

fn command_row(r: &Row<'_>) -> rusqlite::Result<(String, NewCommand)> {
    Ok((
        r.get(0)?,
        NewCommand {
            request_id: r.get(1)?,
            command: r.get(2)?,
            value: restored(Some(r.get(3)?)).unwrap_or(Value::Number(f64::NAN)),
            previous: restored(r.get(4)?),
            issued_at: Timestamp::from_epoch_ms(r.get(5)?),
            ttl: Millis::from_ms(r.get(6)?),
            deadline: Timestamp::from_epoch_ms(r.get(7)?),
            awaits_feedback: r.get(8)?,
            config_hash: r.get(9)?,
            identity: r.get(10)?,
            role: r.get(11)?,
            confirmed: r.get(12)?,
        },
    ))
}

impl Journal {
    pub fn open(path: &Path) -> Result<Journal, JournalError> {
        Ok(Journal { conn: iron_sqlite::open(path, Profile::RECORD, MIGRATIONS)? })
    }

    pub fn open_in_memory() -> Result<Journal, JournalError> {
        Ok(Journal { conn: iron_sqlite::open_in_memory(MIGRATIONS)? })
    }

    pub fn unfinished(&self) -> Result<Vec<String>, JournalError> {
        let mut stmt = self.conn.prepare(
            "SELECT c.id FROM commands c WHERE NOT EXISTS (SELECT 1 FROM events e WHERE e.id = c.id AND e.kind = 'final') ORDER BY c.seq",
        )?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn recover(&mut self, now: Timestamp) -> Result<Vec<String>, JournalError> {
        let open = self.unfinished()?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for id in &open {
            tx.execute(
                "INSERT INTO events (id, state, kind, reason, observed, detail, ts) VALUES (?1, ?2, 'final', ?3, NULL, ?4, ?5)",
                params![id, CommandState::Failed.name(), OUTCOME_UNKNOWN, RESTART_DETAIL, now.epoch_ms()],
            )?;
        }
        tx.commit()?;
        Ok(open)
    }

    fn insert(&mut self, new: &NewCommand, first: &Event) -> Result<String, JournalError> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let next: i64 = tx.query_row("SELECT COALESCE(MAX(seq), 0) + 1 FROM commands", [], |r| r.get(0))?;
        let id = format!("cmd-{next:06}");
        let command: String = new.command.chars().take(MAX_COMMAND_NAME).collect();
        tx.execute(
            &format!("INSERT INTO commands ({COMMAND_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)"),
            params![
                id,
                new.request_id,
                command,
                stored(Some(new.value)).unwrap_or_default(),
                stored(new.previous),
                new.issued_at.epoch_ms(),
                new.ttl.as_ms(),
                new.deadline.epoch_ms(),
                new.awaits_feedback,
                new.config_hash,
                new.identity,
                new.role,
                new.confirmed
            ],
        )?;
        tx.execute(
            "INSERT INTO events (id, state, kind, reason, observed, detail, ts) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, first.state, first.kind, first.reason, stored(first.observed), first.detail, first.ts.epoch_ms()],
        )?;
        tx.commit()?;
        Ok(id)
    }

    pub fn issue(&mut self, new: &NewCommand) -> Result<String, JournalError> {
        let issued =
            Event { state: ISSUED.to_string(), kind: "issued".to_string(), reason: None, observed: None, detail: None, ts: new.issued_at };
        self.insert(new, &issued)
    }

    pub fn refuse(&mut self, new: &NewCommand, reason: &str, detail: &str) -> Result<String, JournalError> {
        let refused = Event {
            state: CommandState::Rejected.name().to_string(),
            kind: Recorded::Final.name().to_string(),
            reason: Some(reason.to_string()),
            observed: None,
            detail: Some(detail.to_string()),
            ts: new.issued_at,
        };
        self.insert(new, &refused)
    }

    pub fn append(&mut self, id: &str, event: &Event) -> Result<(), JournalError> {
        self.conn.execute(
            "INSERT INTO events (id, state, kind, reason, observed, detail, ts) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, event.state, event.kind, event.reason, stored(event.observed), event.detail, event.ts.epoch_ms()],
        )?;
        Ok(())
    }

    fn events(&self, id: &str) -> Result<Vec<Event>, JournalError> {
        let mut stmt = self.conn.prepare("SELECT state, kind, reason, observed, detail, ts FROM events WHERE id = ?1 ORDER BY seq")?;
        let rows = stmt.query_map([id], |r| {
            Ok(Event {
                state: r.get(0)?,
                kind: r.get(1)?,
                reason: r.get(2)?,
                observed: restored(r.get(3)?),
                detail: r.get(4)?,
                ts: Timestamp::from_epoch_ms(r.get(5)?),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    fn entry_where(&self, clause: &str, key: &str) -> Result<Option<Entry>, JournalError> {
        let found =
            self.conn.query_row(&format!("SELECT {COMMAND_COLUMNS} FROM commands WHERE {clause} = ?1"), [key], command_row).optional()?;
        let Some((id, request)) = found else { return Ok(None) };
        let events = self.events(&id)?;
        Ok(Some(Entry { id, request, events }))
    }

    pub fn entry(&self, id: &str) -> Result<Option<Entry>, JournalError> {
        self.entry_where("id", id)
    }

    pub fn by_request(&self, request_id: &str) -> Result<Option<Entry>, JournalError> {
        self.entry_where("request_id", request_id)
    }

    pub fn latest_since_manual(&self, rule: &RulePath) -> Result<Option<Entry>, JournalError> {
        let Some(latest) = self.latest_of(&rule.actor().identity)? else { return Ok(None) };
        let [area, command, name] = rule.scopes();
        let taken_over: Option<i64> =
            self.conn.query_row("SELECT MAX(ts) FROM manual WHERE scope IN (?1, ?2, ?3)", [area, command, name], |r| r.get(0))?;
        let superseded = taken_over.is_some_and(|ts| ts >= latest.request.issued_at.epoch_ms());
        Ok((!superseded).then_some(latest))
    }

    fn latest_of(&self, identity: &str) -> Result<Option<Entry>, JournalError> {
        let latest: Option<String> = self
            .conn
            .query_row("SELECT id FROM commands WHERE identity = ?1 ORDER BY seq DESC LIMIT 1", [identity], |r| r.get(0))
            .optional()?;
        latest.map_or(Ok(None), |id| self.entry(&id))
    }

    pub fn cooldown_since(&self, command: &str) -> Result<Option<Timestamp>, JournalError> {
        Ok(self
            .conn
            .query_row(
                "SELECT MAX(c.issued_at) FROM commands c JOIN events e ON e.id = c.id AND e.state = 'ISSUED' WHERE c.command = ?1 AND c.value <> 'false'",
                [command],
                |r| r.get::<_, Option<i64>>(0),
            )
            .optional()?
            .flatten()
            .map(Timestamp::from_epoch_ms))
    }

    pub fn recent(&self, limit: usize) -> Result<Vec<Entry>, JournalError> {
        let ids: Vec<String> = {
            let mut stmt = self.conn.prepare("SELECT id FROM commands ORDER BY seq DESC LIMIT ?1")?;
            let rows = stmt.query_map([i64::try_from(limit).unwrap_or(i64::MAX)], |r| r.get(0))?;
            rows.collect::<Result<_, _>>()?
        };
        let mut entries = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(entry) = self.entry(&id)? {
                entries.push(entry);
            }
        }
        Ok(entries)
    }

    pub fn change_manual(&mut self, change: &ManualChange) -> Result<(), JournalError> {
        self.conn.execute(
            "INSERT INTO manual (scope, manual, identity, role, reason, ts) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![change.scope, change.manual, change.identity, change.role, change.reason, change.ts.epoch_ms()],
        )?;
        Ok(())
    }

    pub fn in_manual(&self) -> Result<Vec<ManualChange>, JournalError> {
        let mut stmt = self.conn.prepare(
            "SELECT scope, manual, identity, role, reason, ts FROM manual m
             WHERE seq = (SELECT MAX(seq) FROM manual WHERE scope = m.scope) AND manual = 1 ORDER BY scope",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(ManualChange {
                scope: r.get(0)?,
                manual: r.get(1)?,
                identity: r.get(2)?,
                role: r.get(3)?,
                reason: r.get(4)?,
                ts: Timestamp::from_epoch_ms(r.get(5)?),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn raw(&self) -> &Connection {
        &self.conn
    }
}
