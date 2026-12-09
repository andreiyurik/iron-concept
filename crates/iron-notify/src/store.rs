use std::fmt;
use std::path::Path;
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};

use crate::text::Text;

pub const SCHEMA_VERSION: i64 = 1;

const SCHEMA: &str = "
CREATE TABLE outbox (
  seq INTEGER PRIMARY KEY AUTOINCREMENT, channel TEXT NOT NULL, address TEXT NOT NULL, priority INTEGER NOT NULL,
  html TEXT NOT NULL, units INTEGER NOT NULL, queued_at INTEGER NOT NULL
);
CREATE INDEX outbox_lane ON outbox (channel, address, seq);
CREATE TABLE dropped (channel TEXT NOT NULL, address TEXT NOT NULL, count INTEGER NOT NULL, PRIMARY KEY (channel, address)) WITHOUT ROWID;
CREATE TABLE episodes (
  tag TEXT NOT NULL, alarm TEXT NOT NULL, priority INTEGER NOT NULL, started_at INTEGER NOT NULL, opened_seq INTEGER NOT NULL,
  steps_taken INTEGER NOT NULL, reached TEXT NOT NULL, detail TEXT NOT NULL, suspended INTEGER NOT NULL,
  PRIMARY KEY (tag, alarm)
) WITHOUT ROWID;
CREATE TABLE marks (name TEXT PRIMARY KEY, value INTEGER NOT NULL) WITHOUT ROWID;
";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    Database(String),
    NewerSchema { found: i64, known: i64 },
    NotDurable { setting: &'static str, found: String },
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Database(e) => write!(f, "notification queue: {e}"),
            StoreError::NewerSchema { found, known } => {
                write!(f, "notification queue schema {found} is newer than this binary understands ({known}); upgrade the binary")
            }
            StoreError::NotDurable { setting, found } => write!(f, "notification queue: SQLite {setting} is {found}, not durable"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> StoreError {
        StoreError::Database(e.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Lane {
    pub channel: String,
    pub address: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Queued {
    pub seq: i64,
    pub priority: u8,
    pub text: Text,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Episode {
    pub priority: u8,
    pub started_at: i64,
    pub opened_seq: i64,
    pub steps_taken: usize,
    pub reached: Vec<String>,
    pub detail: String,
    pub suspended: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drop {
    pub lane: Lane,
    pub priority: u8,
}

pub type EpisodeKey = (String, String);

pub struct Store {
    conn: Connection,
}

pub const LAST_SEQ: &str = "last_seq";
pub const LAST_ALIVE: &str = "last_alive";

impl Store {
    pub fn open(path: &Path, busy_timeout_ms: u64) -> Result<Store, StoreError> {
        let conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_millis(busy_timeout_ms))?;
        let mode: String = conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(StoreError::NotDurable { setting: "journal_mode", found: mode });
        }
        conn.pragma_update(None, "synchronous", "FULL")?;
        let synchronous: i64 = conn.pragma_query_value(None, "synchronous", |r| r.get(0))?;
        if synchronous != 2 {
            return Err(StoreError::NotDurable { setting: "synchronous", found: synchronous.to_string() });
        }
        Store::with(conn)
    }

    fn with(mut conn: Connection) -> Result<Store, StoreError> {
        let found: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if found > SCHEMA_VERSION {
            return Err(StoreError::NewerSchema { found, known: SCHEMA_VERSION });
        }
        if found < SCHEMA_VERSION {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute_batch(SCHEMA)?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            tx.commit()?;
        }
        Ok(Store { conn })
    }

    pub fn begin(&mut self) -> Result<Batch<'_>, StoreError> {
        Ok(Batch { tx: self.conn.transaction_with_behavior(TransactionBehavior::Immediate)? })
    }

    pub fn mark(&self, name: &str) -> Result<Option<i64>, StoreError> {
        Ok(self.conn.query_row("SELECT value FROM marks WHERE name = ?1", params![name], |r| r.get(0)).optional()?)
    }

    pub fn episodes(&self) -> Result<Vec<(EpisodeKey, Episode)>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT tag, alarm, priority, started_at, opened_seq, steps_taken, reached, detail, suspended FROM episodes ORDER BY tag, alarm")?;
        let rows = stmt.query_map([], |r| {
            let reached: String = r.get(6)?;
            let steps: i64 = r.get(5)?;
            Ok((
                (r.get(0)?, r.get(1)?),
                Episode {
                    priority: r.get(2)?,
                    started_at: r.get(3)?,
                    opened_seq: r.get(4)?,
                    steps_taken: usize::try_from(steps).unwrap_or_default(),
                    reached: reached.split(',').filter(|n| !n.is_empty()).map(str::to_string).collect(),
                    detail: r.get(7)?,
                    suspended: r.get(8)?,
                },
            ))
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn lanes(&self) -> Result<Vec<Lane>, StoreError> {
        let mut stmt = self.conn.prepare("SELECT DISTINCT channel, address FROM outbox ORDER BY channel, address")?;
        let rows = stmt.query_map([], |r| Ok(Lane { channel: r.get(0)?, address: r.get(1)? }))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn head(&self, lane: &Lane, limit: usize) -> Result<Vec<Queued>, StoreError> {
        let mut stmt =
            self.conn.prepare("SELECT seq, priority, html, units FROM outbox WHERE channel = ?1 AND address = ?2 ORDER BY seq LIMIT ?3")?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = stmt.query_map(params![lane.channel, lane.address, limit], |r| {
            let units: i64 = r.get(3)?;
            Ok(Queued {
                seq: r.get(0)?,
                priority: r.get(1)?,
                text: Text { html: r.get(2)?, units: usize::try_from(units).unwrap_or_default() },
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn dropped(&self, lane: &Lane) -> Result<u64, StoreError> {
        let count: Option<i64> = self
            .conn
            .query_row("SELECT count FROM dropped WHERE channel = ?1 AND address = ?2", params![lane.channel, lane.address], |r| r.get(0))
            .optional()?;
        Ok(count.and_then(|c| u64::try_from(c).ok()).unwrap_or_default())
    }

    pub fn queued(&self, channel: &str) -> Result<u64, StoreError> {
        let count: i64 = self.conn.query_row("SELECT COUNT(*) FROM outbox WHERE channel = ?1", params![channel], |r| r.get(0))?;
        Ok(u64::try_from(count).unwrap_or_default())
    }

    pub fn finish(&mut self, lane: &Lane, sent: &[i64], dropped_reported: bool) -> Result<(), StoreError> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for seq in sent {
            tx.execute("DELETE FROM outbox WHERE seq = ?1", params![seq])?;
        }
        if dropped_reported {
            tx.execute("DELETE FROM dropped WHERE channel = ?1 AND address = ?2", params![lane.channel, lane.address])?;
        }
        tx.commit()?;
        Ok(())
    }
}

pub struct Batch<'a> {
    tx: Transaction<'a>,
}

impl Batch<'_> {
    pub fn set_mark(&self, name: &str, value: i64) -> Result<(), StoreError> {
        self.tx.execute(
            "INSERT INTO marks (name, value) VALUES (?1, ?2) ON CONFLICT (name) DO UPDATE SET value = excluded.value",
            params![name, value],
        )?;
        Ok(())
    }

    pub fn put_episode(&self, key: &(String, String), e: &Episode) -> Result<(), StoreError> {
        self.tx.execute(
            "INSERT INTO episodes (tag, alarm, priority, started_at, opened_seq, steps_taken, reached, detail, suspended) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
             ON CONFLICT (tag, alarm) DO UPDATE SET priority = excluded.priority, started_at = excluded.started_at, opened_seq = excluded.opened_seq, \
             steps_taken = excluded.steps_taken, reached = excluded.reached, detail = excluded.detail, suspended = excluded.suspended",
            params![
                key.0,
                key.1,
                e.priority,
                e.started_at,
                e.opened_seq,
                i64::try_from(e.steps_taken).unwrap_or(i64::MAX),
                e.reached.join(","),
                e.detail,
                e.suspended
            ],
        )?;
        Ok(())
    }

    pub fn close_episode(&self, key: &(String, String)) -> Result<(), StoreError> {
        self.tx.execute("DELETE FROM episodes WHERE tag = ?1 AND alarm = ?2", params![key.0, key.1])?;
        Ok(())
    }

    pub fn queue(&self, lane: &Lane, priority: u8, text: &Text, now: i64, limit: usize) -> Result<Vec<Drop>, StoreError> {
        self.tx.execute(
            "INSERT INTO outbox (channel, address, priority, html, units, queued_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![lane.channel, lane.address, priority, text.html, i64::try_from(text.units).unwrap_or(i64::MAX), now],
        )?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut drops = Vec::new();
        loop {
            let count: i64 = self.tx.query_row("SELECT COUNT(*) FROM outbox", [], |r| r.get(0))?;
            if count <= limit {
                break;
            }
            let (seq, channel, address, priority): (i64, String, String, u8) = self.tx.query_row(
                "SELECT seq, channel, address, priority FROM outbox ORDER BY priority DESC, seq ASC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
            self.tx.execute("DELETE FROM outbox WHERE seq = ?1", params![seq])?;
            self.tx.execute(
                "INSERT INTO dropped (channel, address, count) VALUES (?1, ?2, 1) ON CONFLICT (channel, address) DO UPDATE SET count = count + 1",
                params![channel, address],
            )?;
            drops.push(Drop { lane: Lane { channel, address }, priority });
        }
        Ok(drops)
    }

    pub fn commit(self) -> Result<(), StoreError> {
        self.tx.commit()?;
        Ok(())
    }
}
