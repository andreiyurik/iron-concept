use crate::storage::{Error, Maintained, Storage, Written};
use iron_domain::history::{buckets, raw, Bucket, Item, Lost, Retention, Stored, Width};
use iron_domain::transport::{area, AlarmEvent, AlarmTransition, DataMessage, GapMarker, SampleMessage};
use iron_domain::{Quality, Value};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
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
CREATE TABLE area_gaps (area TEXT NOT NULL, from_ts INTEGER NOT NULL, to_ts INTEGER NOT NULL, PRIMARY KEY (area, from_ts, to_ts)) WITHOUT ROWID;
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
CREATE TABLE rollup_progress (tag_id INTEGER NOT NULL, width INTEGER NOT NULL, done_until INTEGER NOT NULL, PRIMARY KEY (tag_id, width)) WITHOUT ROWID;
CREATE TABLE stale (tag_id INTEGER PRIMARY KEY, since INTEGER NOT NULL);
CREATE TABLE raw_horizon (id INTEGER PRIMARY KEY CHECK (id = 1), ts INTEGER NOT NULL);
";

const MARK_STALE: &str =
    "INSERT INTO stale (tag_id, since) VALUES (?1, ?2) ON CONFLICT (tag_id) DO UPDATE SET since = min(since, excluded.since)";
const MARK_AREA_STALE: &str = "INSERT INTO stale (tag_id, since) SELECT id, ?2 FROM tags WHERE area = ?1 \
     ON CONFLICT (tag_id) DO UPDATE SET since = min(since, excluded.since)";

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Error {
        Error::Database(e.to_string())
    }
}

pub struct SqliteHistorian {
    conn: Connection,
    retention: Retention,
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

fn horizon(conn: &Connection) -> Result<Option<i64>, Error> {
    Ok(conn.query_row("SELECT ts FROM raw_horizon WHERE id = 1", [], |r| r.get(0)).optional()?)
}

fn history(conn: &Connection, tag_id: i64, area: &str, from: i64, to: i64) -> Result<(Vec<Stored>, Vec<Lost>), Error> {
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
    Ok((samples, gaps))
}

fn compute(conn: &Connection, tag_id: i64, area: &str, width: Width, start: i64, end: i64) -> Result<Vec<Bucket>, Error> {
    let (samples, gaps) = history(conn, tag_id, area, start, end)?;
    Ok(buckets(&samples, &gaps, start, end, width))
}

fn progress(conn: &Connection, tag_id: i64, width: Width) -> Result<Option<i64>, Error> {
    Ok(conn
        .query_row("SELECT done_until FROM rollup_progress WHERE tag_id = ?1 AND width = ?2", params![tag_id, width.ms()], |r| r.get(0))
        .optional()?)
}

fn stale_since(conn: &Connection, tag_id: i64) -> Result<Option<i64>, Error> {
    Ok(conn.query_row("SELECT since FROM stale WHERE tag_id = ?1", params![tag_id], |r| r.get(0)).optional()?)
}

fn all_tags(conn: &Connection) -> Result<Vec<(i64, String)>, Error> {
    let mut stmt = conn.prepare("SELECT id, area FROM tags ORDER BY id")?;
    let tags = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<Vec<_>, _>>()?;
    Ok(tags)
}

fn store_buckets(tx: &Transaction<'_>, tag_id: i64, width: Width, rows: &[Bucket]) -> Result<(), Error> {
    let mut stmt = tx.prepare(
        "INSERT OR REPLACE INTO rollups (tag_id, width, start, covered, avg, min, max, last, count, quality) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
    )?;
    for b in rows {
        let count = i64::try_from(b.count).unwrap_or(i64::MAX);
        stmt.execute(params![tag_id, width.ms(), b.start, b.covered, b.avg, b.min, b.max, b.last, count, quality_code(b.quality)])?;
    }
    Ok(())
}

fn recompute_from(width: Width, horizon: Option<i64>) -> i64 {
    horizon.map_or(i64::MIN, |h| width.ceil(h))
}

impl SqliteHistorian {
    pub fn open(path: &Path, retention: Retention) -> Result<SqliteHistorian, Error> {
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
        if found == 0 {
            let tx = conn.transaction()?;
            tx.execute_batch(SCHEMA)?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            tx.commit()?;
        }
        Ok(SqliteHistorian { conn, retention, tag_ids: HashMap::new() })
    }

    #[must_use]
    pub fn retention(&self) -> Retention {
        self.retention
    }

    fn lookup(&self, tag: &str) -> Result<Option<(i64, String)>, Error> {
        if let Some(found) = self.tag_ids.get(tag) {
            return Ok(Some(found.clone()));
        }
        Ok(self.conn.query_row("SELECT id, area FROM tags WHERE path = ?1", params![tag], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)
    }

    fn refresh(&mut self, now: i64) -> Result<usize, Error> {
        let tx = self.conn.transaction()?;
        let horizon = horizon(&tx)?;
        let mut computed = 0;
        for (tag_id, area) in all_tags(&tx)? {
            let since = stale_since(&tx, tag_id)?;
            for width in Width::ALL {
                let closed = width.floor(now);
                let done = progress(&tx, tag_id, width)?;
                let start = match (done, since) {
                    (Some(d), Some(s)) => d.min(width.floor(s)),
                    (Some(d), None) => d,
                    (None, Some(s)) => width.floor(s),
                    (None, None) => continue,
                };
                let start = start.max(recompute_from(width, horizon));
                let done_until = if start < closed {
                    let rows = compute(&tx, tag_id, &area, width, start, closed)?;
                    store_buckets(&tx, tag_id, width, &rows)?;
                    computed += rows.len();
                    done.map_or(closed, |d| d.max(closed))
                } else {
                    done.unwrap_or(start)
                };
                tx.execute(
                    "INSERT INTO rollup_progress (tag_id, width, done_until) VALUES (?1, ?2, ?3) \
                     ON CONFLICT (tag_id, width) DO UPDATE SET done_until = excluded.done_until",
                    params![tag_id, width.ms(), done_until],
                )?;
            }
            tx.execute("DELETE FROM stale WHERE tag_id = ?1", params![tag_id])?;
        }
        tx.commit()?;
        Ok(computed)
    }

    fn retain(&mut self, now: i64, done: &mut Maintained) -> Result<(), Error> {
        let retention = self.retention;
        let tx = self.conn.transaction()?;
        if let Some(h) = retention.raw.horizon(now) {
            for (tag_id, area) in all_tags(&tx)? {
                let keep: Option<i64> = tx
                    .query_row("SELECT ts FROM samples WHERE tag_id = ?1 AND ts <= ?2 ORDER BY ts DESC LIMIT 1", params![tag_id, h], |r| {
                        r.get(0)
                    })
                    .optional()?;
                let Some(keep) = keep else { continue };
                let hidden: bool = tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM area_gaps WHERE area = ?1 AND from_ts <= ?2 AND to_ts > ?3)",
                    params![area, h, keep],
                    |r| r.get(0),
                )?;
                let kept = if hidden || keep == h { i64::MAX } else { keep };
                done.samples_deleted +=
                    tx.execute("DELETE FROM samples WHERE tag_id = ?1 AND ts < ?2 AND ts <> ?3", params![tag_id, h, kept])?;
            }
            done.gaps_deleted += tx.execute("DELETE FROM gaps WHERE to_ts < ?1", params![h])?;
            tx.execute("DELETE FROM area_gaps WHERE to_ts < ?1", params![h])?;
            tx.execute(
                "INSERT INTO raw_horizon (id, ts) VALUES (1, ?1) ON CONFLICT (id) DO UPDATE SET ts = max(ts, excluded.ts)",
                params![h],
            )?;
        }
        for width in Width::ALL {
            if let Some(cut) = retention.aggregates(width).horizon(now) {
                done.buckets_deleted +=
                    tx.execute("DELETE FROM rollups WHERE width = ?1 AND start + ?1 <= ?2", params![width.ms(), cut])?;
            }
        }
        if let Some(cut) = retention.alarms.horizon(now) {
            done.alarm_events_deleted += tx.execute("DELETE FROM alarm_events WHERE ts < ?1", params![cut])?;
        }
        tx.commit()?;
        Ok(())
    }
}

struct Batch<'t, 'k> {
    tx: Transaction<'t>,
    horizon: Option<i64>,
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

    fn sample(&mut self, s: &SampleMessage) -> Result<(), Error> {
        if self.horizon.is_some_and(|h| s.ts < h) {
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
            self.written.stored += 1;
        } else {
            self.written.duplicates += 1;
        }
        Ok(())
    }

    fn alarm(&mut self, a: &AlarmEvent) -> Result<(), Error> {
        let inserted = self.tx.execute(
            "INSERT OR IGNORE INTO alarm_events (tag, alarm, transition, ts) VALUES (?1, ?2, ?3, ?4)",
            params![a.tag, a.alarm, transition_name(a.transition), a.ts],
        )?;
        if inserted == 1 {
            self.written.stored += 1;
        } else {
            self.written.duplicates += 1;
        }
        Ok(())
    }

    fn gap(&mut self, g: &GapMarker) -> Result<(), Error> {
        let areas = areas_key(g);
        let inserted = self.tx.execute(
            "INSERT OR IGNORE INTO gaps (edge, areas, from_ts, to_ts, alarm_events_lost) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![g.edge, areas.join(","), g.from, g.to, g.alarm_events_lost],
        )?;
        if inserted == 0 {
            self.written.duplicates += 1;
            return Ok(());
        }
        let since = self.horizon.map_or(g.from, |h| g.from.max(h));
        for a in &areas {
            self.tx.execute("INSERT OR IGNORE INTO area_gaps (area, from_ts, to_ts) VALUES (?1, ?2, ?3)", params![a, g.from, g.to])?;
            self.tx.execute(MARK_AREA_STALE, params![a, since])?;
        }
        self.written.stored += 1;
        Ok(())
    }
}

impl Storage for SqliteHistorian {
    fn write(&mut self, messages: &[DataMessage]) -> Result<Written, Error> {
        let tx = self.conn.transaction()?;
        let horizon = horizon(&tx)?;
        let mut batch = Batch { tx, horizon, known: &self.tag_ids, added: HashMap::new(), written: Written::default() };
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
        let Some((tag_id, area)) = self.lookup(tag)? else { return Ok(Vec::new()) };
        let (samples, gaps) = history(&self.conn, tag_id, &area, from, to)?;
        Ok(raw(&samples, &gaps, from, to))
    }

    fn rollups(&self, tag: &str, width: Width, from: i64, to: i64) -> Result<Vec<Bucket>, Error> {
        let Some((tag_id, area)) = self.lookup(tag)? else { return Ok(Vec::new()) };
        let Some(done) = progress(&self.conn, tag_id, width)? else { return Ok(Vec::new()) };
        let valid_end = stale_since(&self.conn, tag_id)?.map_or(done, |s| done.min(width.floor(s)));
        let fresh_from = valid_end.max(recompute_from(width, horizon(&self.conn)?));
        let low = width.floor(from);
        let mut stmt = self.conn.prepare(
            "SELECT start, covered, avg, min, max, last, count, quality FROM rollups \
             WHERE tag_id = ?1 AND width = ?2 AND start >= ?3 AND start < ?4 ORDER BY start",
        )?;
        let mut out = stmt
            .query_map(params![tag_id, width.ms(), low, to.min(fresh_from)], |r| {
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
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let start = low.max(fresh_from);
        let end = width.ceil(to).min(done);
        if start < end {
            out.extend(compute(&self.conn, tag_id, &area, width, start, end)?.into_iter().filter(|b| b.start < to));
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
        let mut done = Maintained { buckets_computed: self.refresh(now)?, ..Maintained::default() };
        self.retain(now, &mut done)?;
        Ok(done)
    }
}
