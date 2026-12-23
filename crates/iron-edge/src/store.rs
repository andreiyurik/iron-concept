use std::fmt;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

use iron_domain::path::{AreaName, EdgeId, TagPath};
use iron_domain::time::Timestamp;
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage, GapMarker, SampleMessage};
use iron_domain::{Quality, Value};
use iron_sqlite::{Migration, Profile};
use rusqlite::types::Type;
use rusqlite::{params, Connection, ErrorCode, OptionalExtension, Row, TransactionBehavior};

use crate::buffer::{Changes, Image};

pub const MIGRATIONS: &[Migration] = &[Migration { version: 1, sql: V1 }];
pub const SCHEMA_VERSION: i64 = iron_sqlite::latest(MIGRATIONS);

const V1: &str = "
CREATE TABLE messages (
  id INTEGER PRIMARY KEY, kind INTEGER NOT NULL, tag TEXT, alarm TEXT, transition INTEGER,
  value_kind INTEGER, value_bits INTEGER, quality INTEGER, ts INTEGER, clock_suspect INTEGER,
  edge TEXT, areas TEXT, from_ts INTEGER, to_ts INTEGER, alarm_events_lost INTEGER
);
CREATE TABLE state (
  id INTEGER PRIMARY KEY CHECK (id = 1), covered_until INTEGER, clean INTEGER NOT NULL,
  gap_edge TEXT, gap_areas TEXT, gap_from INTEGER, gap_to INTEGER, gap_alarm_events_lost INTEGER
);
INSERT INTO state (id, covered_until, clean) VALUES (1, NULL, 0);
";

pub const LOCK_SUFFIX: &str = ".lock";
const SAMPLE: i64 = 0;
const ALARM: i64 = 1;
const GAP: i64 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    Unavailable(String),
    Unreadable(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Unavailable(e) => write!(f, "the buffer store is unavailable: {e}"),
            StoreError::Unreadable(e) => write!(f, "the buffer store is unreadable: {e}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<iron_sqlite::Error> for StoreError {
    fn from(e: iron_sqlite::Error) -> StoreError {
        if e.unreadable() {
            StoreError::Unreadable(e.to_string())
        } else {
            StoreError::Unavailable(e.to_string())
        }
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> StoreError {
        match e.sqlite_error_code() {
            Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => StoreError::Unreadable(e.to_string()),
            _ => StoreError::Unavailable(e.to_string()),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recovered {
    pub image: Image,
    pub covered_until: Option<Timestamp>,
    pub clean: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Batch {
    pub changes: Changes,
    pub pending_gap: Option<GapMarker>,
    pub covered_until: Timestamp,
    pub clean: bool,
}

pub struct Store {
    conn: Connection,
    _sole_owner: Option<File>,
}

pub struct Opened {
    pub store: Store,
    pub recovered: Recovered,
    pub quarantined: Option<PathBuf>,
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

#[must_use]
pub fn quarantine_path(path: &Path, now: Timestamp) -> PathBuf {
    sidecar(path, &format!(".quarantined-{}", now.epoch_ms()))
}

fn quarantine(path: &Path, now: Timestamp) -> Result<PathBuf, StoreError> {
    let target = quarantine_path(path, now);
    for suffix in ["-wal", "-shm", "-journal"] {
        let from = sidecar(path, suffix);
        if from.exists() {
            std::fs::rename(&from, sidecar(&target, suffix)).map_err(|e| StoreError::Unavailable(e.to_string()))?;
        }
    }
    std::fs::rename(path, &target).map_err(|e| StoreError::Unavailable(e.to_string()))?;
    Ok(target)
}

fn quality_code(q: Quality) -> i64 {
    match q {
        Quality::Good => 0,
        Quality::Uncertain => 1,
        Quality::Bad => 2,
    }
}

fn quality_of(code: i64) -> Option<Quality> {
    match code {
        0 => Some(Quality::Good),
        1 => Some(Quality::Uncertain),
        2 => Some(Quality::Bad),
        _ => None,
    }
}

fn transition_code(t: AlarmTransition) -> i64 {
    match t {
        AlarmTransition::Active => 0,
        AlarmTransition::Rtn => 1,
    }
}

fn transition_of(code: i64) -> Option<AlarmTransition> {
    match code {
        0 => Some(AlarmTransition::Active),
        1 => Some(AlarmTransition::Rtn),
        _ => None,
    }
}

fn value_columns(value: Option<Value>) -> (Option<i64>, Option<i64>) {
    match value {
        None => (None, None),
        Some(Value::Number(n)) => (Some(0), Some(i64::from_ne_bytes(n.to_bits().to_ne_bytes()))),
        Some(Value::Bool(b)) => (Some(1), Some(i64::from(b))),
    }
}

fn value_of(kind: Option<i64>, bits: Option<i64>) -> Option<Option<Value>> {
    match (kind, bits) {
        (None, None) => Some(None),
        (Some(0), Some(bits)) => Some(Some(Value::Number(f64::from_bits(u64::from_ne_bytes(bits.to_ne_bytes()))))),
        (Some(1), Some(0)) => Some(Some(Value::Bool(false))),
        (Some(1), Some(1)) => Some(Some(Value::Bool(true))),
        _ => None,
    }
}

#[must_use]
pub fn join_areas(areas: &[AreaName]) -> String {
    areas.iter().map(|a| format!("{}:{a}", a.as_str().len())).collect()
}

#[must_use]
pub fn split_areas(mut encoded: &str) -> Option<Vec<AreaName>> {
    let mut areas = Vec::new();
    while !encoded.is_empty() {
        let (length, rest) = encoded.split_once(':')?;
        let length: usize = length.parse().ok()?;
        let area = rest.get(..length)?;
        areas.push(AreaName::parse(area).ok()?);
        encoded = &rest[length..];
    }
    Some(areas)
}

fn unreadable(what: &str, id: i64) -> StoreError {
    StoreError::Unreadable(format!("message {id}: {what}"))
}

fn text_as<T, E>(row: &Row<'_>, column: usize, parse: fn(&str) -> Result<T, E>) -> rusqlite::Result<T>
where
    E: std::error::Error + Send + Sync + 'static,
{
    let text: String = row.get(column)?;
    parse(&text).map_err(|e| rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(e)))
}

fn at(row: &Row<'_>, column: usize) -> rusqlite::Result<Timestamp> {
    row.get(column).map(Timestamp::from_epoch_ms)
}

fn decode(row: &Row<'_>) -> Result<(i64, DataMessage), StoreError> {
    let id: i64 = row.get(0)?;
    let kind: i64 = row.get(1)?;
    let message = match kind {
        SAMPLE => {
            let value = value_of(row.get(5)?, row.get(6)?).ok_or_else(|| unreadable("value", id))?;
            let quality = quality_of(row.get(7)?).ok_or_else(|| unreadable("quality", id))?;
            let tag = text_as(row, 2, TagPath::parse)?;
            DataMessage::Sample(SampleMessage { tag, value, quality, ts: at(row, 8)?, clock_suspect: row.get(9)? })
        }
        ALARM => {
            let transition = transition_of(row.get(4)?).ok_or_else(|| unreadable("transition", id))?;
            DataMessage::Alarm(AlarmEvent { tag: text_as(row, 2, TagPath::parse)?, alarm: row.get(3)?, transition, ts: at(row, 8)? })
        }
        GAP => {
            let areas: String = row.get(11)?;
            DataMessage::Gap(GapMarker {
                edge: text_as(row, 10, EdgeId::parse)?,
                areas: split_areas(&areas).ok_or_else(|| unreadable("areas", id))?,
                from: at(row, 12)?,
                to: at(row, 13)?,
                alarm_events_lost: row.get(14)?,
            })
        }
        _ => return Err(unreadable("kind", id)),
    };
    Ok((id, message))
}

fn decode_error(e: rusqlite::Error) -> StoreError {
    match e {
        rusqlite::Error::InvalidColumnType(..)
        | rusqlite::Error::FromSqlConversionFailure(..)
        | rusqlite::Error::IntegralValueOutOfRange(..) => StoreError::Unreadable(e.to_string()),
        other => other.into(),
    }
}

fn own_alone(path: &Path) -> Result<Option<File>, StoreError> {
    let lock = sidecar(path, LOCK_SUFFIX);
    let unavailable = |e: std::io::Error| StoreError::Unavailable(format!("{}: {e}", lock.display()));
    let file = iron_sqlite::owner_only_file().create(true).truncate(false).open(&lock).map_err(unavailable)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Err(StoreError::Unavailable("another process holds it".to_string())),
        Err(TryLockError::Error(e)) if e.kind() == std::io::ErrorKind::Unsupported => Ok(None),
        Err(TryLockError::Error(e)) => Err(unavailable(e)),
    }
}

impl Store {
    pub fn open(path: &Path, now: Timestamp) -> Result<Opened, StoreError> {
        let sole_owner = own_alone(path)?;
        let (opened, quarantined) = match Store::open_existing(path) {
            Err(StoreError::Unreadable(_)) => {
                let quarantined = quarantine(path, now)?;
                (Store::open_existing(path)?, Some(quarantined))
            }
            opened => (opened?, None),
        };
        let (conn, recovered) = opened;
        Ok(Opened { store: Store { conn, _sole_owner: sole_owner }, recovered, quarantined })
    }

    fn open_existing(path: &Path) -> Result<(Connection, Recovered), StoreError> {
        let mut conn = iron_sqlite::open(path, Profile::BUFFER, MIGRATIONS)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let recovered = Store::load(&tx)?;
        tx.execute("UPDATE state SET clean = 0 WHERE id = 1", [])?;
        tx.commit()?;
        Ok((conn, recovered))
    }

    fn load(conn: &Connection) -> Result<Recovered, StoreError> {
        let state = conn
            .query_row(
                "SELECT covered_until, clean, gap_edge, gap_areas, gap_from, gap_to, gap_alarm_events_lost FROM state WHERE id = 1",
                [],
                |r| {
                    let gap = match r.get::<_, Option<String>>(2)? {
                        None => None,
                        Some(_) => Some((text_as(r, 2, EdgeId::parse)?, r.get::<_, String>(3)?, at(r, 4)?, at(r, 5)?, r.get(6)?)),
                    };
                    let covered_until = r.get::<_, Option<i64>>(0)?.map(Timestamp::from_epoch_ms);
                    Ok((covered_until, r.get::<_, bool>(1)?, gap))
                },
            )
            .optional()
            .map_err(decode_error)?
            .ok_or_else(|| StoreError::Unreadable("no state row".to_string()))?;
        let (covered_until, clean, gap) = state;
        let pending_gap = match gap {
            None => None,
            Some((edge, areas, from, to, alarm_events_lost)) => Some(GapMarker {
                edge,
                areas: split_areas(&areas).ok_or_else(|| StoreError::Unreadable("pending gap areas".to_string()))?,
                from,
                to,
                alarm_events_lost,
            }),
        };
        let mut statement = conn.prepare(
            "SELECT id, kind, tag, alarm, transition, value_kind, value_bits, quality, ts, clock_suspect, \
             edge, areas, from_ts, to_ts, alarm_events_lost FROM messages ORDER BY id",
        )?;
        let mut rows = statement.query([])?;
        let mut entries = Vec::new();
        while let Some(row) = rows.next()? {
            let (id, message) = decode(row).map_err(|e| match e {
                StoreError::Unavailable(m) => StoreError::Unreadable(m),
                unreadable => unreadable,
            })?;
            let id = u64::try_from(id).map_err(|_| unreadable("negative id", id))?;
            entries.push((id, message));
        }
        Ok(Recovered { image: Image { entries, pending_gap }, covered_until, clean })
    }

    pub fn write(&mut self, batch: &Batch) -> Result<(), StoreError> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut delete = tx.prepare("DELETE FROM messages WHERE id = ?1")?;
            for id in &batch.changes.removes {
                delete.execute([i64::try_from(*id).unwrap_or(i64::MAX)])?;
            }
            let mut insert = tx.prepare(
                "INSERT OR REPLACE INTO messages (id, kind, tag, alarm, transition, value_kind, value_bits, quality, ts, \
                 clock_suspect, edge, areas, from_ts, to_ts, alarm_events_lost) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            )?;
            for (id, message) in &batch.changes.puts {
                let id = i64::try_from(*id).unwrap_or(i64::MAX);
                match message {
                    DataMessage::Sample(s) => {
                        let (kind, bits) = value_columns(s.value);
                        insert.execute(params![
                            id,
                            SAMPLE,
                            s.tag.as_str(),
                            None::<String>,
                            None::<i64>,
                            kind,
                            bits,
                            quality_code(s.quality),
                            s.ts.epoch_ms(),
                            s.clock_suspect,
                            None::<String>,
                            None::<String>,
                            None::<i64>,
                            None::<i64>,
                            None::<bool>
                        ])?;
                    }
                    DataMessage::Alarm(a) => {
                        insert.execute(params![
                            id,
                            ALARM,
                            a.tag.as_str(),
                            a.alarm,
                            transition_code(a.transition),
                            None::<i64>,
                            None::<i64>,
                            None::<i64>,
                            a.ts.epoch_ms(),
                            None::<bool>,
                            None::<String>,
                            None::<String>,
                            None::<i64>,
                            None::<i64>,
                            None::<bool>
                        ])?;
                    }
                    DataMessage::Gap(g) => {
                        insert.execute(params![
                            id,
                            GAP,
                            None::<String>,
                            None::<String>,
                            None::<i64>,
                            None::<i64>,
                            None::<i64>,
                            None::<i64>,
                            None::<i64>,
                            None::<bool>,
                            g.edge.as_str(),
                            join_areas(&g.areas),
                            g.from.epoch_ms(),
                            g.to.epoch_ms(),
                            g.alarm_events_lost
                        ])?;
                    }
                }
            }
            let gap = batch.pending_gap.as_ref();
            tx.execute(
                "UPDATE state SET covered_until = ?1, clean = ?2, gap_edge = ?3, gap_areas = ?4, gap_from = ?5, gap_to = ?6, \
                 gap_alarm_events_lost = ?7 WHERE id = 1",
                params![
                    batch.covered_until.epoch_ms(),
                    batch.clean,
                    gap.map(|g| g.edge.as_str()),
                    gap.map(|g| join_areas(&g.areas)),
                    gap.map(|g| g.from.epoch_ms()),
                    gap.map(|g| g.to.epoch_ms()),
                    gap.map(|g| g.alarm_events_lost)
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}
