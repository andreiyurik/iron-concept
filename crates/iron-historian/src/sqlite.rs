use crate::storage::{Error, Maintained, Storage, Written};
use iron_domain::history::{Bucket, History, InForce, Item, Keep, Lost, Retention, Stored, Width};
use iron_domain::path::{AreaName, EdgeId, PathError, TagPath};
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage, GapMarker, SampleMessage};
use iron_domain::{Quality, Value};
use iron_sqlite::{Integrity, Migration, Profile};
use rusqlite::{params, Connection, ErrorCode, OptionalExtension, Transaction, TransactionBehavior};
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

pub const MIGRATIONS: &[Migration] = &[Migration { version: 1, sql: V1 }];
pub const SCHEMA_VERSION: i64 = iron_sqlite::latest(MIGRATIONS);
pub const LONGEST_HOLD: Duration = Duration::from_millis(50);
pub const LET_WRITERS_IN: Duration = Duration::from_millis(25);

const V1: &str = "
CREATE TABLE tags (id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE, area TEXT NOT NULL);
CREATE INDEX tags_by_area ON tags (area);
CREATE TABLE samples (
  tag_id INTEGER NOT NULL, ts INTEGER NOT NULL, value REAL, quality INTEGER NOT NULL, clock_suspect INTEGER NOT NULL,
  PRIMARY KEY (tag_id, ts)
) WITHOUT ROWID;
CREATE TABLE gaps (
  edge TEXT NOT NULL, areas TEXT NOT NULL, from_ts INTEGER NOT NULL, to_ts INTEGER NOT NULL, alarm_events_lost INTEGER NOT NULL,
  PRIMARY KEY (edge, areas, from_ts, to_ts)
) WITHOUT ROWID;
CREATE INDEX gaps_by_end ON gaps (to_ts);
CREATE TABLE area_gaps (area TEXT NOT NULL, from_ts INTEGER NOT NULL, to_ts INTEGER NOT NULL, PRIMARY KEY (area, from_ts, to_ts)) WITHOUT ROWID;
CREATE INDEX area_gaps_by_end ON area_gaps (to_ts);
CREATE TABLE alarm_events (
  tag TEXT NOT NULL, alarm TEXT NOT NULL, transition TEXT NOT NULL, ts INTEGER NOT NULL,
  PRIMARY KEY (tag, alarm, transition, ts)
) WITHOUT ROWID;
CREATE INDEX alarm_events_by_ts ON alarm_events (ts);
CREATE TABLE rollups (
  tag_id INTEGER NOT NULL, width INTEGER NOT NULL, start INTEGER NOT NULL, covered INTEGER NOT NULL,
  avg REAL, min REAL, max REAL, last REAL, count INTEGER NOT NULL, quality INTEGER NOT NULL,
  PRIMARY KEY (tag_id, width, start)
) WITHOUT ROWID;
CREATE INDEX rollups_by_width_start ON rollups (width, start);
CREATE TABLE rollup_progress (tag_id INTEGER NOT NULL, width INTEGER NOT NULL, done_until INTEGER NOT NULL, PRIMARY KEY (tag_id, width)) WITHOUT ROWID;
CREATE TABLE stale (tag_id INTEGER PRIMARY KEY, since INTEGER NOT NULL);
CREATE TABLE horizons (id INTEGER PRIMARY KEY CHECK (id = 1), raw INTEGER, alarms INTEGER);
";

const MARK_STALE: &str =
    "INSERT INTO stale (tag_id, since) VALUES (?1, ?2) ON CONFLICT (tag_id) DO UPDATE SET since = min(since, excluded.since)";
const MARK_AREA_STALE: &str = "INSERT INTO stale (tag_id, since) SELECT id, ?2 FROM tags WHERE area = ?1 \
     ON CONFLICT (tag_id) DO UPDATE SET since = min(since, excluded.since)";

impl From<iron_sqlite::Error> for Error {
    fn from(e: iron_sqlite::Error) -> Error {
        Error::Open(e)
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Error {
        match e.sqlite_error_code() {
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => Error::Busy(e.to_string()),
            Some(ErrorCode::DiskFull) => Error::Full(e.to_string()),
            _ => Error::Database(e.to_string()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub buckets_per_run: usize,
    pub window_buckets: i64,
    pub delete_batch: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { buckets_per_run: 200_000, window_buckets: 1_440, delete_batch: 10_000 }
    }
}

pub struct SqliteHistorian {
    conn: Connection,
    retention: Retention,
    in_force: InForce,
    limits: Limits,
    tag_ids: HashMap<TagPath, (i64, String)>,
}

fn at(row: &rusqlite::Row<'_>, column: usize) -> rusqlite::Result<Timestamp> {
    row.get(column).map(Timestamp::from_epoch_ms)
}

fn at_most(row: &rusqlite::Row<'_>, column: usize) -> rusqlite::Result<Option<Timestamp>> {
    row.get::<_, Option<i64>>(column).map(|ms| ms.map(Timestamp::from_epoch_ms))
}

fn width_ms(width: Width) -> i64 {
    width.span().as_ms()
}

fn quality_code(q: Quality) -> i64 {
    match q {
        Quality::Good => 0,
        Quality::Uncertain => 1,
        Quality::Bad => 2,
    }
}

fn quality_of(code: i64) -> Quality {
    match code {
        0 => Quality::Good,
        1 => Quality::Uncertain,
        _ => Quality::Bad,
    }
}

fn number(value: Option<Value>) -> Option<f64> {
    match value? {
        Value::Number(n) => Some(n),
        Value::Bool(b) => Some(if b { 1.0 } else { 0.0 }),
    }
}

fn transition_name(t: AlarmTransition) -> &'static str {
    match t {
        AlarmTransition::Active => "ACTIVE",
        AlarmTransition::Rtn => "RTN",
    }
}

fn areas_key(g: &GapMarker) -> Vec<AreaName> {
    let mut areas = g.areas.clone();
    areas.sort();
    areas.dedup();
    areas
}

fn stored_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Stored> {
    Ok(Stored { ts: at(row, 0)?, value: row.get(1)?, quality: quality_of(row.get(2)?), clock_suspect: row.get(3)? })
}

#[derive(Debug, Clone, Copy, Default)]
struct Horizons {
    raw: Option<Timestamp>,
    alarms: Option<Timestamp>,
}

fn horizons(conn: &Connection) -> Result<Horizons, Error> {
    let found = conn
        .query_row("SELECT raw, alarms FROM horizons WHERE id = 1", [], |r| Ok(Horizons { raw: at_most(r, 0)?, alarms: at_most(r, 1)? }))
        .optional()?;
    Ok(found.unwrap_or_default())
}

struct Fetched {
    samples: Vec<Stored>,
    gaps: Vec<Lost>,
}

impl Fetched {
    fn history(&self, in_force_for: Millis) -> History<'_> {
        History { samples: &self.samples, gaps: &self.gaps, in_force_for }
    }
}

fn fetch(conn: &Connection, tag_id: i64, area: &str, from: Timestamp, to: Timestamp) -> Result<Fetched, Error> {
    const COLUMNS: &str = "SELECT ts, value, quality, clock_suspect FROM samples";
    let before = conn
        .query_row(
            &format!("{COLUMNS} WHERE tag_id = ?1 AND ts < ?2 ORDER BY ts DESC LIMIT 1"),
            params![tag_id, from.epoch_ms()],
            stored_row,
        )
        .optional()?;
    let mut samples: Vec<Stored> = before.into_iter().collect();
    let mut stmt = conn.prepare(&format!("{COLUMNS} WHERE tag_id = ?1 AND ts >= ?2 AND ts < ?3 ORDER BY ts"))?;
    for s in stmt.query_map(params![tag_id, from.epoch_ms(), to.epoch_ms()], stored_row)? {
        samples.push(s?);
    }
    let lower = samples.first().map_or(from, |s| s.ts.min(from));
    let mut stmt =
        conn.prepare("SELECT from_ts, to_ts FROM area_gaps WHERE area = ?1 AND to_ts >= ?2 AND from_ts < ?3 ORDER BY from_ts, to_ts")?;
    let gaps = stmt
        .query_map(params![area, lower.epoch_ms(), to.epoch_ms()], |r| Ok(Lost { from: at(r, 0)?, to: at(r, 1)? }))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Fetched { samples, gaps })
}

fn progress(conn: &Connection, tag_id: i64, width: Width) -> Result<Option<Timestamp>, Error> {
    Ok(conn
        .query_row("SELECT done_until FROM rollup_progress WHERE tag_id = ?1 AND width = ?2", params![tag_id, width_ms(width)], |r| {
            at(r, 0)
        })
        .optional()?)
}

fn stale_since(conn: &Connection, tag_id: i64) -> Result<Option<Timestamp>, Error> {
    Ok(conn.query_row("SELECT since FROM stale WHERE tag_id = ?1", params![tag_id], |r| at(r, 0)).optional()?)
}

fn first_sample(conn: &Connection, tag_id: i64) -> Result<Option<Timestamp>, Error> {
    Ok(conn.query_row("SELECT min(ts) FROM samples WHERE tag_id = ?1", params![tag_id], |r| at_most(r, 0))?)
}

fn next_sample(conn: &Connection, tag_id: i64, at_or_after: Timestamp) -> Result<Option<Timestamp>, Error> {
    Ok(conn.query_row("SELECT min(ts) FROM samples WHERE tag_id = ?1 AND ts >= ?2", params![tag_id, at_or_after.epoch_ms()], |r| {
        at_most(r, 0)
    })?)
}

struct TagRow {
    id: i64,
    path: TagPath,
    area: String,
}

fn tag_path(row: &rusqlite::Row<'_>, column: usize) -> rusqlite::Result<TagPath> {
    named(column, TagPath::parse(&row.get::<_, String>(column)?))
}

fn named<T>(column: usize, parsed: Result<T, PathError>) -> rusqlite::Result<T> {
    parsed.map_err(|e| rusqlite::Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, Box::new(e)))
}

fn gap_marker(row: &rusqlite::Row<'_>) -> rusqlite::Result<GapMarker> {
    let areas: String = row.get(1)?;
    Ok(GapMarker {
        edge: named(0, EdgeId::parse(&row.get::<_, String>(0)?))?,
        areas: areas.split(',').map(|area| named(1, AreaName::parse(area))).collect::<rusqlite::Result<_>>()?,
        from: at(row, 2)?,
        to: at(row, 3)?,
        alarm_events_lost: row.get(4)?,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Next,
    Again,
    Stop,
}

fn commit_and_let_writers_in(tx: Transaction<'_>, changes_before: u64) -> Result<(), Error> {
    let wrote = tx.total_changes() > changes_before;
    tx.commit()?;
    if wrote {
        std::thread::sleep(LET_WRITERS_IN);
    }
    Ok(())
}

fn in_short_transactions<T>(
    conn: &mut Connection,
    items: &[T],
    mut step: impl FnMut(&Transaction<'_>, &T) -> Result<Step, Error>,
) -> Result<(), Error> {
    let mut at = 0;
    while at < items.len() {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changes_before = tx.total_changes();
        let began = Instant::now();
        let mut stopped = false;
        while at < items.len() && !stopped && began.elapsed() < LONGEST_HOLD {
            match step(&tx, &items[at])? {
                Step::Next => at += 1,
                Step::Again => break,
                Step::Stop => stopped = true,
            }
        }
        commit_and_let_writers_in(tx, changes_before)?;
        if stopped {
            return Ok(());
        }
    }
    Ok(())
}

fn refresh_tag(tx: &Transaction<'_>, tag: &TagRow, limit: Millis, window: i64, now: Timestamp, budget: &mut usize) -> Result<usize, Error> {
    let raw_horizon = horizons(tx)?.raw;
    let since = stale_since(tx, tag.id)?;
    let Some(first) = first_sample(tx, tag.id)? else {
        tx.execute("DELETE FROM stale WHERE tag_id = ?1", params![tag.id])?;
        return Ok(0);
    };
    let mut computed = 0;
    for width in Width::ALL {
        let w = width.span();
        let closed = width.floor(now);
        let done = progress(tx, tag.id, width)?;
        let start = match (done, since) {
            (Some(d), Some(s)) => d.min(width.floor(s)),
            (Some(d), None) => d,
            (None, Some(s)) => width.floor(s),
            (None, None) => width.floor(first),
        };
        let mut t = start.max(recompute_from(width, raw_horizon)).max(width.floor(first));
        while t < closed && *budget > 0 {
            let end = closed.min(t.saturating_add(w.saturating_mul(window)));
            let fetched = fetch(tx, tag.id, &tag.area, t, end)?;
            let history = fetched.history(limit);
            let rows = history.buckets(t, end, width);
            replace_buckets(tx, tag.id, width, t, end, &rows)?;
            computed += rows.len();
            *budget = budget.saturating_sub(rows.len().max(1));
            let carried = history.in_force(end.saturating_sub(Millis::ONE)).is_some();
            t = end;
            if t < closed && !carried {
                let next = next_sample(tx, tag.id, t)?;
                let skip_to = next.map_or(closed, |n| width.floor(n).min(closed));
                if skip_to > t {
                    tx.execute(
                        "DELETE FROM rollups WHERE tag_id = ?1 AND width = ?2 AND start >= ?3 AND start < ?4",
                        params![tag.id, w.as_ms(), t.epoch_ms(), skip_to.epoch_ms()],
                    )?;
                    t = skip_to;
                }
            }
        }
        tx.execute(
            "INSERT INTO rollup_progress (tag_id, width, done_until) VALUES (?1, ?2, ?3) \
             ON CONFLICT (tag_id, width) DO UPDATE SET done_until = excluded.done_until",
            params![tag.id, w.as_ms(), t.min(closed).epoch_ms()],
        )?;
    }
    tx.execute("DELETE FROM stale WHERE tag_id = ?1", params![tag.id])?;
    Ok(computed)
}

fn delete_outlived_samples(tx: &Transaction<'_>, tag: &TagRow, in_force: &InForce, h: Timestamp, batch: usize) -> Result<usize, Error> {
    let keep: Option<Timestamp> =
        tx.query_row("SELECT max(ts) FROM samples WHERE tag_id = ?1 AND ts <= ?2", params![tag.id, h.epoch_ms()], |r| at_most(r, 0))?;
    let Some(keep) = keep else { return Ok(0) };
    let hidden: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM area_gaps WHERE area = ?1 AND from_ts <= ?2 AND to_ts > ?3)",
        params![tag.area, h.epoch_ms(), keep.epoch_ms()],
        |r| r.get(0),
    )?;
    let lapsed = in_force.lapsed(&tag.path, keep, h);
    let kept = if hidden || lapsed || keep == h { Timestamp::MAX } else { keep };
    Ok(tx.execute(
        "DELETE FROM samples WHERE (tag_id, ts) IN \
         (SELECT tag_id, ts FROM samples WHERE tag_id = ?1 AND ts < ?2 AND ts <> ?3 LIMIT ?4)",
        params![tag.id, h.epoch_ms(), kept.epoch_ms(), i64::try_from(batch).unwrap_or(i64::MAX)],
    )?)
}

fn all_tags(conn: &Connection) -> Result<Vec<TagRow>, Error> {
    let mut stmt = conn.prepare("SELECT id, path, area FROM tags ORDER BY id")?;
    let tags =
        stmt.query_map([], |r| Ok(TagRow { id: r.get(0)?, path: tag_path(r, 1)?, area: r.get(2)? }))?.collect::<Result<Vec<_>, _>>()?;
    Ok(tags)
}

fn replace_buckets(
    tx: &Transaction<'_>,
    tag_id: i64,
    width: Width,
    start: Timestamp,
    end: Timestamp,
    rows: &[Bucket],
) -> Result<(), Error> {
    tx.execute(
        "DELETE FROM rollups WHERE tag_id = ?1 AND width = ?2 AND start >= ?3 AND start < ?4",
        params![tag_id, width_ms(width), start.epoch_ms(), end.epoch_ms()],
    )?;
    let mut stmt = tx.prepare(
        "INSERT INTO rollups (tag_id, width, start, covered, avg, min, max, last, count, quality) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
    )?;
    for b in rows {
        let count = i64::try_from(b.count).unwrap_or(i64::MAX);
        let (start, covered) = (b.start.epoch_ms(), b.covered.as_ms());
        stmt.execute(params![tag_id, width_ms(width), start, covered, b.avg, b.min, b.max, b.last, count, quality_code(b.quality)])?;
    }
    Ok(())
}

fn recompute_from(width: Width, raw_horizon: Option<Timestamp>) -> Timestamp {
    raw_horizon.map_or(Timestamp::MIN, |h| width.ceil(h))
}

fn read_bucket(r: &rusqlite::Row<'_>) -> rusqlite::Result<Bucket> {
    Ok(Bucket {
        start: at(r, 0)?,
        covered: Millis::from_ms(r.get(1)?),
        avg: r.get(2)?,
        min: r.get(3)?,
        max: r.get(4)?,
        last: r.get(5)?,
        count: u64::try_from(r.get::<_, i64>(6)?).unwrap_or(0),
        quality: quality_of(r.get(7)?),
    })
}

pub fn outlived(path: &Path, retention: &Retention, now: Timestamp) -> Result<Vec<(&'static str, Keep)>, Error> {
    let conn = iron_sqlite::open(path, Profile::RECORD, MIGRATIONS)?;
    let mut found = Vec::new();
    if let Some(horizon) = retention.raw.horizon(now) {
        let mut older = conn.prepare("SELECT count(*) FROM (SELECT 1 FROM samples WHERE tag_id = ?1 AND ts <= ?2 LIMIT 2)")?;
        for tag in all_tags(&conn)? {
            let one_is_still_in_force = older.query_row(params![tag.id, horizon.epoch_ms()], |r| r.get::<_, i64>(0))? < 2;
            if !one_is_still_in_force {
                found.push(("raw", retention.raw));
                break;
            }
        }
    }
    for (width, key) in Width::ALL.into_iter().zip(["aggregates_1m", "aggregates_5m", "aggregates_1h", "aggregates_1d"]) {
        let keep = retention.aggregates(width);
        let Some(cut) = keep.horizon(now) else { continue };
        let last = cut.saturating_sub(width.span()).epoch_ms();
        let query = "SELECT EXISTS (SELECT 1 FROM rollups WHERE width = ?1 AND start <= ?2)";
        if conn.query_row(query, params![width_ms(width), last], |r| r.get(0))? {
            found.push((key, keep));
        }
    }
    if let Some(cut) = retention.alarms.horizon(now) {
        if conn.query_row("SELECT EXISTS (SELECT 1 FROM alarm_events WHERE ts < ?1)", params![cut.epoch_ms()], |r| r.get(0))? {
            found.push(("alarms", retention.alarms));
        }
    }
    Ok(found)
}

impl SqliteHistorian {
    pub fn open(path: &Path, retention: Retention, in_force: InForce) -> Result<SqliteHistorian, Error> {
        SqliteHistorian::with_integrity(path, retention, in_force, Integrity::HeaderAndSchema)
    }

    pub fn open_again(path: &Path, retention: Retention, in_force: InForce) -> Result<SqliteHistorian, Error> {
        SqliteHistorian::with_integrity(path, retention, in_force, Integrity::CheckedThisRun)
    }

    fn with_integrity(path: &Path, retention: Retention, in_force: InForce, integrity: Integrity) -> Result<SqliteHistorian, Error> {
        let conn = iron_sqlite::open(path, Profile::RECORD.with_integrity(integrity), MIGRATIONS)?;
        Ok(SqliteHistorian { conn, retention, in_force, limits: Limits::default(), tag_ids: HashMap::new() })
    }

    pub fn set_limits(&mut self, limits: Limits) {
        self.limits = Limits {
            buckets_per_run: limits.buckets_per_run.max(1),
            window_buckets: limits.window_buckets.max(1),
            delete_batch: limits.delete_batch.max(1),
        };
    }

    #[must_use]
    pub fn retention(&self) -> Retention {
        self.retention
    }

    pub fn reusable_bytes(&self) -> Result<u64, Error> {
        let free_pages: i64 = self.conn.pragma_query_value(None, "freelist_count", |r| r.get(0))?;
        let page_size: i64 = self.conn.pragma_query_value(None, "page_size", |r| r.get(0))?;
        Ok(u64::try_from(free_pages.saturating_mul(page_size)).unwrap_or(0))
    }

    pub fn durability(&self) -> Result<(String, i64), Error> {
        let mode: String = self.conn.pragma_query_value(None, "journal_mode", |r| r.get(0))?;
        let synchronous: i64 = self.conn.pragma_query_value(None, "synchronous", |r| r.get(0))?;
        Ok((mode, synchronous))
    }

    fn lookup(&self, conn: &Connection, tag: &TagPath) -> Result<Option<(i64, String)>, Error> {
        if let Some(found) = self.tag_ids.get(tag) {
            return Ok(Some(found.clone()));
        }
        Ok(conn.query_row("SELECT id, area FROM tags WHERE path = ?1", params![tag.as_str()], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)
    }

    fn refresh(&mut self, now: Timestamp, done: &mut Maintained) -> Result<(), Error> {
        let mut budget = self.limits.buckets_per_run;
        let (in_force, window) = (&self.in_force, self.limits.window_buckets);
        let tags = all_tags(&self.conn)?;
        in_short_transactions(&mut self.conn, &tags, |tx, tag| {
            if budget == 0 {
                return Ok(Step::Stop);
            }
            done.buckets_computed += refresh_tag(tx, tag, in_force.for_tag(&tag.path), window, now, &mut budget)?;
            Ok(Step::Next)
        })?;
        done.rollups_pending = budget == 0;
        Ok(())
    }

    fn delete_batched(&mut self, sql: &str, args: &[i64]) -> Result<usize, Error> {
        let batch = self.limits.delete_batch;
        let limit = i64::try_from(batch).unwrap_or(i64::MAX);
        let mut total = 0;
        in_short_transactions(&mut self.conn, &[()], |tx, ()| {
            let values = args.iter().chain([&limit]);
            let deleted = tx.execute(sql, rusqlite::params_from_iter(values))?;
            total += deleted;
            Ok(if deleted < batch { Step::Next } else { Step::Again })
        })?;
        Ok(total)
    }

    fn set_horizon(&mut self, column: &str, value: Timestamp) -> Result<(), Error> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changes_before = tx.total_changes();
        tx.execute(
            &format!("INSERT INTO horizons (id, {column}) VALUES (1, ?1) ON CONFLICT (id) DO UPDATE SET {column} = max(coalesce({column}, ?1), ?1)"),
            params![value.epoch_ms()],
        )?;
        commit_and_let_writers_in(tx, changes_before)
    }

    fn retain(&mut self, now: Timestamp, done: &mut Maintained) -> Result<(), Error> {
        let retention = self.retention;
        if let Some(h) = retention.raw.horizon(now) {
            self.set_horizon("raw", h)?;
            let in_force = &self.in_force;
            let batch = self.limits.delete_batch;
            let tags = all_tags(&self.conn)?;
            in_short_transactions(&mut self.conn, &tags, |tx, tag| {
                let deleted = delete_outlived_samples(tx, tag, in_force, h, batch)?;
                done.samples_deleted += deleted;
                Ok(if deleted < batch { Step::Next } else { Step::Again })
            })?;
            done.gaps_deleted += self.delete_batched(
                "DELETE FROM gaps WHERE (edge, areas, from_ts, to_ts) IN \
                 (SELECT edge, areas, from_ts, to_ts FROM gaps WHERE to_ts < ?1 LIMIT ?2)",
                &[h.epoch_ms()],
            )?;
            self.delete_batched(
                "DELETE FROM area_gaps WHERE (area, from_ts, to_ts) IN \
                 (SELECT area, from_ts, to_ts FROM area_gaps WHERE to_ts < ?1 LIMIT ?2)",
                &[h.epoch_ms()],
            )?;
        }
        for width in Width::ALL {
            if let Some(cut) = retention.aggregates(width).horizon(now) {
                done.buckets_deleted += self.delete_batched(
                    "DELETE FROM rollups WHERE (tag_id, width, start) IN \
                     (SELECT tag_id, width, start FROM rollups WHERE width = ?1 AND start <= ?2 LIMIT ?3)",
                    &[width_ms(width), cut.saturating_sub(width.span()).epoch_ms()],
                )?;
            }
        }
        if let Some(cut) = retention.alarms.horizon(now) {
            self.set_horizon("alarms", cut)?;
            done.alarm_events_deleted += self.delete_batched(
                "DELETE FROM alarm_events WHERE (tag, alarm, transition, ts) IN \
                 (SELECT tag, alarm, transition, ts FROM alarm_events WHERE ts < ?1 LIMIT ?2)",
                &[cut.epoch_ms()],
            )?;
        }
        Ok(())
    }
}

struct Batch<'t, 'k> {
    tx: Transaction<'t>,
    horizons: Horizons,
    known: &'k HashMap<TagPath, (i64, String)>,
    added: HashMap<TagPath, (i64, String)>,
    written: Written,
}

impl Batch<'_, '_> {
    fn tag_id(&mut self, tag: &TagPath) -> Result<i64, Error> {
        if let Some((id, _)) = self.known.get(tag).or_else(|| self.added.get(tag)) {
            return Ok(*id);
        }
        let area = tag.area().into_string();
        self.tx.execute("INSERT OR IGNORE INTO tags (path, area) VALUES (?1, ?2)", params![tag.as_str(), area])?;
        let id: i64 = self.tx.query_row("SELECT id FROM tags WHERE path = ?1", params![tag.as_str()], |r| r.get(0))?;
        self.added.insert(tag.clone(), (id, area));
        Ok(id)
    }

    fn counted(&mut self, inserted: usize) {
        if inserted == 1 {
            self.written.stored += 1;
        } else {
            self.written.duplicates += 1;
        }
    }

    fn sample(&mut self, s: &SampleMessage) -> Result<(), Error> {
        if self.horizons.raw.is_some_and(|h| s.ts < h) {
            self.written.discarded += 1;
            return Ok(());
        }
        let stored = Stored::normalized(s.ts, number(s.value), s.quality, s.clock_suspect);
        let tag_id = self.tag_id(&s.tag)?;
        let inserted = self.tx.execute(
            "INSERT OR IGNORE INTO samples (tag_id, ts, value, quality, clock_suspect) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![tag_id, stored.ts.epoch_ms(), stored.value, quality_code(stored.quality), stored.clock_suspect],
        )?;
        if inserted == 1 {
            self.tx.execute(MARK_STALE, params![tag_id, stored.ts.epoch_ms()])?;
        }
        self.counted(inserted);
        Ok(())
    }

    fn alarm(&mut self, a: &AlarmEvent) -> Result<(), Error> {
        if self.horizons.alarms.is_some_and(|h| a.ts < h) {
            self.written.discarded += 1;
            return Ok(());
        }
        let inserted = self.tx.execute(
            "INSERT OR IGNORE INTO alarm_events (tag, alarm, transition, ts) VALUES (?1, ?2, ?3, ?4)",
            params![a.tag.as_str(), a.alarm, transition_name(a.transition), a.ts.epoch_ms()],
        )?;
        self.counted(inserted);
        Ok(())
    }

    fn replace_open_gap(&mut self, g: &GapMarker, areas: &[AreaName], joined: &str) -> Result<(), Error> {
        let (from, open) = (g.from.epoch_ms(), Lost::STILL_OPEN.epoch_ms());
        let replaced = self.tx.execute(
            "DELETE FROM gaps WHERE edge = ?1 AND areas = ?2 AND from_ts >= ?3 AND to_ts = ?4",
            params![g.edge.as_str(), joined, from, open],
        )?;
        if replaced > 0 {
            for a in areas {
                self.tx
                    .execute("DELETE FROM area_gaps WHERE area = ?1 AND from_ts >= ?2 AND to_ts = ?3", params![a.as_str(), from, open])?;
            }
        }
        Ok(())
    }

    fn gap(&mut self, g: &GapMarker) -> Result<(), Error> {
        let areas = areas_key(g);
        let joined = areas.iter().map(AreaName::as_str).collect::<Vec<_>>().join(",");
        self.replace_open_gap(g, &areas, &joined)?;
        if self.horizons.raw.is_some_and(|h| g.to < h) {
            self.written.discarded += 1;
            return Ok(());
        }
        let (from, to) = (g.from.epoch_ms(), g.to.epoch_ms());
        let inserted = self.tx.execute(
            "INSERT OR IGNORE INTO gaps (edge, areas, from_ts, to_ts, alarm_events_lost) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![g.edge.as_str(), joined, from, to, g.alarm_events_lost],
        )?;
        if inserted == 1 {
            let since = self.horizons.raw.map_or(g.from, |h| g.from.max(h)).epoch_ms();
            for a in &areas {
                let a = a.as_str();
                self.tx.execute("INSERT OR IGNORE INTO area_gaps (area, from_ts, to_ts) VALUES (?1, ?2, ?3)", params![a, from, to])?;
                self.tx.execute(MARK_AREA_STALE, params![a, since])?;
            }
        }
        self.counted(inserted);
        Ok(())
    }
}

impl Storage for SqliteHistorian {
    fn write(&mut self, messages: &[DataMessage]) -> Result<Written, Error> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let horizons = horizons(&tx)?;
        let mut batch = Batch { tx, horizons, known: &self.tag_ids, added: HashMap::new(), written: Written::default() };
        for m in messages {
            match m {
                DataMessage::Sample(s) => batch.sample(s)?,
                DataMessage::Alarm(a) => batch.alarm(a)?,
                DataMessage::Gap(g) => batch.gap(g)?,
            }
            batch.written.accepted += 1;
        }
        let Batch { tx, added, written, .. } = batch;
        tx.commit()?;
        self.tag_ids.extend(added);
        Ok(written)
    }

    fn raw(&self, tag: &TagPath, from: Timestamp, to: Timestamp) -> Result<Vec<Item>, Error> {
        let tx = self.conn.unchecked_transaction()?;
        let Some((tag_id, area)) = self.lookup(&tx, tag)? else { return Ok(Vec::new()) };
        let fetched = fetch(&tx, tag_id, &area, from, to)?;
        Ok(fetched.history(self.in_force.for_tag(tag)).raw(from, to))
    }

    fn rollups(&self, tag: &TagPath, width: Width, from: Timestamp, to: Timestamp) -> Result<Vec<Bucket>, Error> {
        let tx = self.conn.unchecked_transaction()?;
        let Some((tag_id, area)) = self.lookup(&tx, tag)? else { return Ok(Vec::new()) };
        let Some(done) = progress(&tx, tag_id, width)? else { return Ok(Vec::new()) };
        let Some(first) = first_sample(&tx, tag_id)? else { return Ok(Vec::new()) };
        let valid_end = stale_since(&tx, tag_id)?.map_or(done, |s| done.min(width.floor(s)));
        let fresh_from = valid_end.max(recompute_from(width, horizons(&tx)?.raw));
        let low = width.floor(from);
        let mut out = {
            let mut stmt = tx.prepare(
                "SELECT start, covered, avg, min, max, last, count, quality FROM rollups \
                 WHERE tag_id = ?1 AND width = ?2 AND start >= ?3 AND start < ?4 ORDER BY start",
            )?;
            let bounds = (low.epoch_ms(), to.min(fresh_from).epoch_ms());
            let rows = stmt.query_map(params![tag_id, width_ms(width), bounds.0, bounds.1], read_bucket)?.collect::<Result<Vec<_>, _>>()?;
            rows
        };
        let start = low.max(fresh_from).max(width.floor(first));
        let end = width.ceil(to).min(done);
        if start < end {
            let fetched = fetch(&tx, tag_id, &area, start, end)?;
            out.extend(fetched.history(self.in_force.for_tag(tag)).buckets(start, end, width).into_iter().filter(|b| b.start < to));
        }
        Ok(out)
    }

    fn alarm_events(&self, from: Timestamp, to: Timestamp) -> Result<Vec<AlarmEvent>, Error> {
        let mut stmt = self.conn.prepare(
            "SELECT tag, alarm, transition, ts FROM alarm_events WHERE ts >= ?1 AND ts < ?2 ORDER BY ts, tag, alarm, transition",
        )?;
        let events = stmt
            .query_map(params![from.epoch_ms(), to.epoch_ms()], |r| {
                let transition: String = r.get(2)?;
                Ok(AlarmEvent {
                    tag: tag_path(r, 0)?,
                    alarm: r.get(1)?,
                    transition: if transition == "RTN" { AlarmTransition::Rtn } else { AlarmTransition::Active },
                    ts: at(r, 3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(events)
    }

    fn open_gaps(&self) -> Result<Vec<GapMarker>, Error> {
        let mut stmt =
            self.conn.prepare("SELECT edge, areas, from_ts, to_ts, alarm_events_lost FROM gaps WHERE to_ts = ?1 ORDER BY edge, areas")?;
        let gaps = stmt.query_map(params![Lost::STILL_OPEN.epoch_ms()], gap_marker)?.collect::<Result<Vec<_>, _>>()?;
        Ok(gaps)
    }

    fn maintain(&mut self, now: Timestamp) -> Result<Maintained, Error> {
        let mut done = Maintained::default();
        self.refresh(now, &mut done)?;
        self.retain(now, &mut done)?;
        Ok(done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_testkit::dir::TempDir;
    use iron_testkit::time::{at, T0};

    fn sample(tag: &str, ts: i64) -> DataMessage {
        let tag = TagPath::parse(tag).unwrap();
        DataMessage::Sample(SampleMessage {
            tag,
            value: Some(Value::Number(1.0)),
            quality: Quality::Good,
            ts: at(ts),
            clock_suspect: false,
        })
    }

    #[test]
    fn req_his_017_sqlite_reporting_the_disk_full_is_a_full_error_not_a_failure() {
        let dir = TempDir::new("historian-full");
        let mut historian = SqliteHistorian::open(&dir.join("historian.db"), Retention::default(), InForce::default()).unwrap();
        let pages: i64 = historian.conn.pragma_query_value(None, "page_count", |r| r.get(0)).unwrap();
        historian.conn.pragma_update(None, "max_page_count", pages + 2).unwrap();
        let batch: Vec<DataMessage> = (0..2_000).map(|i| sample(&format!("plant.tag_{i}"), T0)).collect();
        assert!(matches!(historian.write(&batch), Err(Error::Full(_))));
    }
}
