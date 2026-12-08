use crate::storage::{Error, Maintained, Storage, Written};
use iron_domain::history::{Bucket, History, InForce, Item, Lost, Retention, Stored, Width};
use iron_domain::transport::{area, AlarmEvent, AlarmTransition, DataMessage, GapMarker, SampleMessage};
use iron_domain::{Quality, Value};
use rusqlite::{params, Connection, ErrorCode, OptionalExtension, Transaction, TransactionBehavior};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

pub const SCHEMA_VERSION: i64 = 1;

const SCHEMA: &str = "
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

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Error {
        match e.sqlite_error_code() {
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => Error::Busy(e.to_string()),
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
    tag_ids: HashMap<String, (i64, String)>,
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

fn areas_key(g: &GapMarker) -> Vec<String> {
    let mut areas = g.areas.clone();
    areas.sort();
    areas.dedup();
    areas
}

fn stored_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Stored> {
    Ok(Stored { ts: row.get(0)?, value: row.get(1)?, quality: quality_of(row.get(2)?), clock_suspect: row.get(3)? })
}

#[derive(Debug, Clone, Copy, Default)]
struct Horizons {
    raw: Option<i64>,
    alarms: Option<i64>,
}

fn horizons(conn: &Connection) -> Result<Horizons, Error> {
    let found = conn
        .query_row("SELECT raw, alarms FROM horizons WHERE id = 1", [], |r| Ok(Horizons { raw: r.get(0)?, alarms: r.get(1)? }))
        .optional()?;
    Ok(found.unwrap_or_default())
}

struct Fetched {
    samples: Vec<Stored>,
    gaps: Vec<Lost>,
}

impl Fetched {
    fn history(&self, in_force_for: i64) -> History<'_> {
        History { samples: &self.samples, gaps: &self.gaps, in_force_for }
    }
}

fn fetch(conn: &Connection, tag_id: i64, area: &str, from: i64, to: i64) -> Result<Fetched, Error> {
    const COLUMNS: &str = "SELECT ts, value, quality, clock_suspect FROM samples";
    let before = conn
        .query_row(&format!("{COLUMNS} WHERE tag_id = ?1 AND ts < ?2 ORDER BY ts DESC LIMIT 1"), params![tag_id, from], stored_row)
        .optional()?;
    let mut samples: Vec<Stored> = before.into_iter().collect();
    let mut stmt = conn.prepare(&format!("{COLUMNS} WHERE tag_id = ?1 AND ts >= ?2 AND ts < ?3 ORDER BY ts"))?;
    for s in stmt.query_map(params![tag_id, from, to], stored_row)? {
        samples.push(s?);
    }
    let lower = samples.first().map_or(from, |s| s.ts.min(from));
    let mut stmt =
        conn.prepare("SELECT from_ts, to_ts FROM area_gaps WHERE area = ?1 AND to_ts >= ?2 AND from_ts < ?3 ORDER BY from_ts, to_ts")?;
    let gaps = stmt.query_map(params![area, lower, to], |r| Ok(Lost { from: r.get(0)?, to: r.get(1)? }))?.collect::<Result<Vec<_>, _>>()?;
    Ok(Fetched { samples, gaps })
}

fn progress(conn: &Connection, tag_id: i64, width: Width) -> Result<Option<i64>, Error> {
    Ok(conn
        .query_row("SELECT done_until FROM rollup_progress WHERE tag_id = ?1 AND width = ?2", params![tag_id, width.ms()], |r| r.get(0))
        .optional()?)
}

fn stale_since(conn: &Connection, tag_id: i64) -> Result<Option<i64>, Error> {
    Ok(conn.query_row("SELECT since FROM stale WHERE tag_id = ?1", params![tag_id], |r| r.get(0)).optional()?)
}

fn first_sample(conn: &Connection, tag_id: i64) -> Result<Option<i64>, Error> {
    Ok(conn.query_row("SELECT min(ts) FROM samples WHERE tag_id = ?1", params![tag_id], |r| r.get(0))?)
}

fn next_sample(conn: &Connection, tag_id: i64, at_or_after: i64) -> Result<Option<i64>, Error> {
    Ok(conn.query_row("SELECT min(ts) FROM samples WHERE tag_id = ?1 AND ts >= ?2", params![tag_id, at_or_after], |r| r.get(0))?)
}

struct TagRow {
    id: i64,
    path: String,
    area: String,
}

fn all_tags(conn: &Connection) -> Result<Vec<TagRow>, Error> {
    let mut stmt = conn.prepare("SELECT id, path, area FROM tags ORDER BY id")?;
    let tags = stmt.query_map([], |r| Ok(TagRow { id: r.get(0)?, path: r.get(1)?, area: r.get(2)? }))?.collect::<Result<Vec<_>, _>>()?;
    Ok(tags)
}

fn replace_buckets(tx: &Transaction<'_>, tag_id: i64, width: Width, start: i64, end: i64, rows: &[Bucket]) -> Result<(), Error> {
    tx.execute(
        "DELETE FROM rollups WHERE tag_id = ?1 AND width = ?2 AND start >= ?3 AND start < ?4",
        params![tag_id, width.ms(), start, end],
    )?;
    let mut stmt = tx.prepare(
        "INSERT INTO rollups (tag_id, width, start, covered, avg, min, max, last, count, quality) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
    )?;
    for b in rows {
        let count = i64::try_from(b.count).unwrap_or(i64::MAX);
        stmt.execute(params![tag_id, width.ms(), b.start, b.covered, b.avg, b.min, b.max, b.last, count, quality_code(b.quality)])?;
    }
    Ok(())
}

fn recompute_from(width: Width, raw_horizon: Option<i64>) -> i64 {
    raw_horizon.map_or(i64::MIN, |h| width.ceil(h))
}

fn read_bucket(r: &rusqlite::Row<'_>) -> rusqlite::Result<Bucket> {
    Ok(Bucket {
        start: r.get(0)?,
        covered: r.get(1)?,
        avg: r.get(2)?,
        min: r.get(3)?,
        max: r.get(4)?,
        last: r.get(5)?,
        count: u64::try_from(r.get::<_, i64>(6)?).unwrap_or(0),
        quality: quality_of(r.get(7)?),
    })
}

impl SqliteHistorian {
    pub fn open(path: &Path, retention: Retention, in_force: InForce) -> Result<SqliteHistorian, Error> {
        let mut conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        let found: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if found > SCHEMA_VERSION {
            return Err(Error::NewerSchema { found, known: SCHEMA_VERSION });
        }
        let mode: String = conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(Error::NotDurable { setting: "journal_mode", found: mode });
        }
        conn.pragma_update(None, "synchronous", "FULL")?;
        let synchronous: i64 = conn.pragma_query_value(None, "synchronous", |r| r.get(0))?;
        if synchronous != 2 {
            return Err(Error::NotDurable { setting: "synchronous", found: synchronous.to_string() });
        }
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let found: i64 = tx.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if found > SCHEMA_VERSION {
            return Err(Error::NewerSchema { found, known: SCHEMA_VERSION });
        }
        if found == 0 {
            tx.execute_batch(SCHEMA)?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        }
        tx.commit()?;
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

    pub fn durability(&self) -> Result<(String, i64), Error> {
        let mode: String = self.conn.pragma_query_value(None, "journal_mode", |r| r.get(0))?;
        let synchronous: i64 = self.conn.pragma_query_value(None, "synchronous", |r| r.get(0))?;
        Ok((mode, synchronous))
    }

    fn lookup(&self, conn: &Connection, tag: &str) -> Result<Option<(i64, String)>, Error> {
        if let Some(found) = self.tag_ids.get(tag) {
            return Ok(Some(found.clone()));
        }
        Ok(conn.query_row("SELECT id, area FROM tags WHERE path = ?1", params![tag], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)
    }

    fn refresh_tag(&mut self, tag: &TagRow, now: i64, budget: &mut usize) -> Result<usize, Error> {
        let limit = self.in_force.for_tag(&tag.path);
        let window = self.limits.window_buckets;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let raw_horizon = horizons(&tx)?.raw;
        let since = stale_since(&tx, tag.id)?;
        let Some(first) = first_sample(&tx, tag.id)? else {
            tx.execute("DELETE FROM stale WHERE tag_id = ?1", params![tag.id])?;
            tx.commit()?;
            return Ok(0);
        };
        let mut computed = 0;
        for width in Width::ALL {
            let w = width.ms();
            let closed = width.floor(now);
            let done = progress(&tx, tag.id, width)?;
            let start = match (done, since) {
                (Some(d), Some(s)) => d.min(width.floor(s)),
                (Some(d), None) => d,
                (None, Some(s)) => width.floor(s),
                (None, None) => width.floor(first),
            };
            let mut t = start.max(recompute_from(width, raw_horizon)).max(width.floor(first));
            while t < closed && *budget > 0 {
                let end = closed.min(t.saturating_add(w.saturating_mul(window)));
                let fetched = fetch(&tx, tag.id, &tag.area, t, end)?;
                let history = fetched.history(limit);
                let rows = history.buckets(t, end, width);
                replace_buckets(&tx, tag.id, width, t, end, &rows)?;
                computed += rows.len();
                *budget = budget.saturating_sub(rows.len().max(1));
                let carried = history.in_force(end.saturating_sub(1)).is_some();
                t = end;
                if t < closed && !carried {
                    let next = next_sample(&tx, tag.id, t)?;
                    let skip_to = next.map_or(closed, |n| width.floor(n).min(closed));
                    if skip_to > t {
                        tx.execute(
                            "DELETE FROM rollups WHERE tag_id = ?1 AND width = ?2 AND start >= ?3 AND start < ?4",
                            params![tag.id, w, t, skip_to],
                        )?;
                        t = skip_to;
                    }
                }
            }
            tx.execute(
                "INSERT INTO rollup_progress (tag_id, width, done_until) VALUES (?1, ?2, ?3) \
                 ON CONFLICT (tag_id, width) DO UPDATE SET done_until = excluded.done_until",
                params![tag.id, w, t.min(closed)],
            )?;
        }
        tx.execute("DELETE FROM stale WHERE tag_id = ?1", params![tag.id])?;
        tx.commit()?;
        Ok(computed)
    }

    fn refresh(&mut self, now: i64, done: &mut Maintained) -> Result<(), Error> {
        let mut budget = self.limits.buckets_per_run;
        for tag in all_tags(&self.conn)? {
            if budget == 0 {
                done.rollups_pending = true;
                break;
            }
            done.buckets_computed += self.refresh_tag(&tag, now, &mut budget)?;
        }
        if budget == 0 {
            done.rollups_pending = true;
        }
        Ok(())
    }

    fn delete_batched(&mut self, sql: &str, args: &[i64]) -> Result<usize, Error> {
        let batch = i64::try_from(self.limits.delete_batch).unwrap_or(i64::MAX);
        let mut total = 0;
        loop {
            let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let mut values: Vec<&dyn rusqlite::ToSql> = args.iter().map(|a| a as &dyn rusqlite::ToSql).collect();
            values.push(&batch);
            let n = tx.execute(sql, values.as_slice())?;
            tx.commit()?;
            total += n;
            if i64::try_from(n).unwrap_or(i64::MAX) < batch {
                return Ok(total);
            }
        }
    }

    fn set_horizon(&mut self, column: &str, value: i64) -> Result<(), Error> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            &format!("INSERT INTO horizons (id, {column}) VALUES (1, ?1) ON CONFLICT (id) DO UPDATE SET {column} = max(coalesce({column}, ?1), ?1)"),
            params![value],
        )?;
        tx.commit()?;
        Ok(())
    }

    fn retain(&mut self, now: i64, done: &mut Maintained) -> Result<(), Error> {
        let retention = self.retention;
        if let Some(h) = retention.raw.horizon(now) {
            self.set_horizon("raw", h)?;
            for tag in all_tags(&self.conn)? {
                let keep: Option<i64> =
                    self.conn.query_row("SELECT max(ts) FROM samples WHERE tag_id = ?1 AND ts <= ?2", params![tag.id, h], |r| r.get(0))?;
                let Some(keep) = keep else { continue };
                let hidden: bool = self.conn.query_row(
                    "SELECT EXISTS (SELECT 1 FROM area_gaps WHERE area = ?1 AND from_ts <= ?2 AND to_ts > ?3)",
                    params![tag.area, h, keep],
                    |r| r.get(0),
                )?;
                let lapsed = keep.saturating_add(self.in_force.for_tag(&tag.path)) <= h;
                let kept = if hidden || lapsed || keep == h { i64::MAX } else { keep };
                done.samples_deleted += self.delete_batched(
                    "DELETE FROM samples WHERE (tag_id, ts) IN \
                     (SELECT tag_id, ts FROM samples WHERE tag_id = ?1 AND ts < ?2 AND ts <> ?3 LIMIT ?4)",
                    &[tag.id, h, kept],
                )?;
            }
            done.gaps_deleted += self.delete_batched(
                "DELETE FROM gaps WHERE (edge, areas, from_ts, to_ts) IN \
                 (SELECT edge, areas, from_ts, to_ts FROM gaps WHERE to_ts < ?1 LIMIT ?2)",
                &[h],
            )?;
            self.delete_batched(
                "DELETE FROM area_gaps WHERE (area, from_ts, to_ts) IN \
                 (SELECT area, from_ts, to_ts FROM area_gaps WHERE to_ts < ?1 LIMIT ?2)",
                &[h],
            )?;
        }
        for width in Width::ALL {
            if let Some(cut) = retention.aggregates(width).horizon(now) {
                done.buckets_deleted += self.delete_batched(
                    "DELETE FROM rollups WHERE (tag_id, width, start) IN \
                     (SELECT tag_id, width, start FROM rollups WHERE width = ?1 AND start <= ?2 LIMIT ?3)",
                    &[width.ms(), cut.saturating_sub(width.ms())],
                )?;
            }
        }
        if let Some(cut) = retention.alarms.horizon(now) {
            self.set_horizon("alarms", cut)?;
            done.alarm_events_deleted += self.delete_batched(
                "DELETE FROM alarm_events WHERE (tag, alarm, transition, ts) IN \
                 (SELECT tag, alarm, transition, ts FROM alarm_events WHERE ts < ?1 LIMIT ?2)",
                &[cut],
            )?;
        }
        Ok(())
    }
}

struct Batch<'t, 'k> {
    tx: Transaction<'t>,
    horizons: Horizons,
    known: &'k HashMap<String, (i64, String)>,
    added: HashMap<String, (i64, String)>,
    written: Written,
}

impl Batch<'_, '_> {
    fn tag_id(&mut self, tag: &str) -> Result<i64, Error> {
        if let Some((id, _)) = self.known.get(tag).or_else(|| self.added.get(tag)) {
            return Ok(*id);
        }
        let area = area(tag).to_string();
        self.tx.execute("INSERT OR IGNORE INTO tags (path, area) VALUES (?1, ?2)", params![tag, area])?;
        let id: i64 = self.tx.query_row("SELECT id FROM tags WHERE path = ?1", params![tag], |r| r.get(0))?;
        self.added.insert(tag.to_string(), (id, area));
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
            params![tag_id, stored.ts, stored.value, quality_code(stored.quality), stored.clock_suspect],
        )?;
        if inserted == 1 {
            self.tx.execute(MARK_STALE, params![tag_id, stored.ts])?;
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
            params![a.tag, a.alarm, transition_name(a.transition), a.ts],
        )?;
        self.counted(inserted);
        Ok(())
    }

    fn gap(&mut self, g: &GapMarker) -> Result<(), Error> {
        if self.horizons.raw.is_some_and(|h| g.to < h) {
            self.written.discarded += 1;
            return Ok(());
        }
        let areas = areas_key(g);
        let inserted = self.tx.execute(
            "INSERT OR IGNORE INTO gaps (edge, areas, from_ts, to_ts, alarm_events_lost) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![g.edge, areas.join(","), g.from, g.to, g.alarm_events_lost],
        )?;
        if inserted == 1 {
            let since = self.horizons.raw.map_or(g.from, |h| g.from.max(h));
            for a in &areas {
                self.tx.execute("INSERT OR IGNORE INTO area_gaps (area, from_ts, to_ts) VALUES (?1, ?2, ?3)", params![a, g.from, g.to])?;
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

    fn raw(&self, tag: &str, from: i64, to: i64) -> Result<Vec<Item>, Error> {
        let tx = self.conn.unchecked_transaction()?;
        let Some((tag_id, area)) = self.lookup(&tx, tag)? else { return Ok(Vec::new()) };
        let fetched = fetch(&tx, tag_id, &area, from, to)?;
        Ok(fetched.history(self.in_force.for_tag(tag)).raw(from, to))
    }

    fn rollups(&self, tag: &str, width: Width, from: i64, to: i64) -> Result<Vec<Bucket>, Error> {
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
            let rows = stmt.query_map(params![tag_id, width.ms(), low, to.min(fresh_from)], read_bucket)?.collect::<Result<Vec<_>, _>>()?;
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

    fn alarm_events(&self, from: i64, to: i64) -> Result<Vec<AlarmEvent>, Error> {
        let mut stmt = self.conn.prepare(
            "SELECT tag, alarm, transition, ts FROM alarm_events WHERE ts >= ?1 AND ts < ?2 ORDER BY ts, tag, alarm, transition",
        )?;
        let events = stmt
            .query_map(params![from, to], |r| {
                let transition: String = r.get(2)?;
                Ok(AlarmEvent {
                    tag: r.get(0)?,
                    alarm: r.get(1)?,
                    transition: if transition == "RTN" { AlarmTransition::Rtn } else { AlarmTransition::Active },
                    ts: r.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(events)
    }

    fn maintain(&mut self, now: i64) -> Result<Maintained, Error> {
        let mut done = Maintained::default();
        self.refresh(now, &mut done)?;
        self.retain(now, &mut done)?;
        Ok(done)
    }
}
