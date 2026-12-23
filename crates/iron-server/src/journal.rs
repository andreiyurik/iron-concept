use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;
use std::path::Path;

use iron_config::model::{AlarmInfo, Project};
use iron_config::system_alarms::system_alarms;
use iron_domain::alarm::AlarmKey;
use iron_domain::alarm_state::{Action, AlarmState, Applied, Change, FloodWindow, Lifecycle, Refusal};
use iron_domain::auth::{Actor, Role};
use iron_domain::expr::Expr;
use iron_domain::path::{AreaName, EdgeId, PathError, TagPath};
use iron_domain::time::Timestamp;
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage, GapMarker, Identity};
use iron_sqlite::{Migration, Profile};
use rusqlite::types::Type;
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};

pub const MIGRATIONS: &[Migration] = &[Migration { version: 1, sql: V1 }, Migration { version: 2, sql: V2 }];
pub const SCHEMA_VERSION: i64 = iron_sqlite::latest(MIGRATIONS);

const V2: &str = "ALTER TABLE alarms ADD COLUMN untold INTEGER NOT NULL DEFAULT 0;";

const V1: &str = "
CREATE TABLE journal (
  seq INTEGER PRIMARY KEY, at INTEGER NOT NULL, kind TEXT NOT NULL, annunciate INTEGER NOT NULL,
  tag TEXT, alarm TEXT, state TEXT, transition TEXT, ts INTEGER, late INTEGER, until_ts INTEGER,
  actor TEXT, role TEXT, reason TEXT, edge TEXT, areas TEXT, from_ts INTEGER, to_ts INTEGER, area TEXT
);
CREATE UNIQUE INDEX journal_applied_events ON journal (tag, alarm, transition, ts) WHERE kind = 'event';
CREATE UNIQUE INDEX journal_lost_events ON journal (edge, areas, from_ts, to_ts) WHERE kind = 'events_lost';
CREATE TABLE alarms (
  tag TEXT NOT NULL, alarm TEXT NOT NULL, active INTEGER NOT NULL, condition_ts INTEGER, unacknowledged INTEGER NOT NULL,
  shelved_until INTEGER, out_of_service INTEGER NOT NULL, suppressed INTEGER NOT NULL,
  PRIMARY KEY (tag, alarm)
) WITHOUT ROWID;
";

#[derive(Debug, Clone, PartialEq)]
pub struct AlarmView {
    pub tag: TagPath,
    pub alarm: String,
    pub info: AlarmInfo,
    pub state: AlarmState,
}

impl AlarmView {
    #[must_use]
    pub fn lifecycle(&self) -> Lifecycle {
        self.state.lifecycle()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Record {
    Alarm { tag: TagPath, alarm: String, change: Change, actor: Option<Actor>, reason: Option<String>, state: Lifecycle },
    EventsLost { edge: EdgeId, areas: Vec<AreaName>, from: Timestamp, to: Timestamp },
    Flood { area: AreaName, started: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub seq: i64,
    pub at: Timestamp,
    pub annunciate: bool,
    pub record: Record,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JournalError {
    Database(String),
    Open(iron_sqlite::Error),
    Failed,
}

impl fmt::Display for JournalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JournalError::Database(e) => write!(f, "alarm journal: {e}"),
            JournalError::Open(e) => write!(f, "alarm journal: {e}"),
            JournalError::Failed => f.write_str("alarm journal: an earlier write failed; restart the server role"),
        }
    }
}

impl std::error::Error for JournalError {}

impl From<iron_sqlite::Error> for JournalError {
    fn from(e: iron_sqlite::Error) -> JournalError {
        JournalError::Open(e)
    }
}

impl From<rusqlite::Error> for JournalError {
    fn from(e: rusqlite::Error) -> JournalError {
        JournalError::Database(e.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActError {
    UnknownAlarm,
    Refused(Refusal),
    Journal(JournalError),
}

impl fmt::Display for ActError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ActError::UnknownAlarm => f.write_str("no such alarm in the configuration"),
            ActError::Refused(r) => write!(f, "refused ({}): {r}", r.code()),
            ActError::Journal(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for ActError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct JournalCounts {
    pub unknown_events: u64,
    pub duplicates: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Condition {
    pub alarm: AlarmKey,
    pub suppressed_when: Expr,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suppression {
    pub alarm: AlarmKey,
    pub suppressed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standing {
    pub last_entry: i64,
    pub demanding: BTreeMap<AlarmKey, bool>,
}

pub fn standing(path: &Path) -> Result<Standing, JournalError> {
    let conn = iron_sqlite::open(path, Profile::RECORD, MIGRATIONS)?;
    let last_entry = conn.query_row("SELECT coalesce(max(seq), 0) FROM journal", [], |r| r.get(0))?;
    let mut stmt = conn.prepare(
        "SELECT tag, alarm, active FROM alarms WHERE unacknowledged = 1 AND shelved_until IS NULL AND out_of_service = 0 AND suppressed = 0",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((AlarmKey { tag: parsed(0, TagPath::parse(&r.get::<_, String>(0)?))?, alarm: r.get(1)? }, r.get::<_, bool>(2)?))
    })?;
    Ok(Standing { last_entry, demanding: rows.collect::<Result<_, _>>()? })
}

#[derive(Debug, Clone)]
struct Slot {
    info: AlarmInfo,
    state: AlarmState,
}

pub struct AlarmJournal {
    conn: Connection,
    slots: BTreeMap<AlarmKey, Slot>,
    floods: BTreeMap<AreaName, FloodWindow>,
    counts: JournalCounts,
    recheck_all: bool,
    failed: bool,
}

struct Pending {
    at: Timestamp,
    annunciate: bool,
    record: Record,
}

fn flag(b: bool) -> i64 {
    i64::from(b)
}

fn transition_name(t: AlarmTransition) -> &'static str {
    match t {
        AlarmTransition::Active => "ACTIVE",
        AlarmTransition::Rtn => "RTN",
    }
}

fn transition_of(name: &str) -> AlarmTransition {
    if name == "ACTIVE" {
        AlarmTransition::Active
    } else {
        AlarmTransition::Rtn
    }
}

fn sorted_areas(areas: &[AreaName]) -> Vec<AreaName> {
    let mut areas = areas.to_vec();
    areas.sort();
    areas.dedup();
    areas
}

fn joined(areas: &[AreaName]) -> String {
    areas.iter().map(AreaName::as_str).collect::<Vec<_>>().join(",")
}

fn areas_key(g: &GapMarker) -> String {
    joined(&sorted_areas(&g.areas))
}

fn parsed<T>(column: usize, result: Result<T, PathError>) -> rusqlite::Result<T> {
    result.map_err(|e| rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(e)))
}

fn at_most(r: &rusqlite::Row<'_>, column: usize) -> rusqlite::Result<Option<Timestamp>> {
    Ok(r.get::<_, Option<i64>>(column)?.map(Timestamp::from_epoch_ms))
}

impl AlarmJournal {
    pub fn open(path: &Path, project: &Project) -> Result<AlarmJournal, JournalError> {
        AlarmJournal::with(iron_sqlite::open(path, Profile::RECORD, MIGRATIONS)?, project)
    }

    pub fn open_in_memory(project: &Project) -> Result<AlarmJournal, JournalError> {
        AlarmJournal::with(iron_sqlite::open_in_memory(MIGRATIONS)?, project)
    }

    fn with(conn: Connection, project: &Project) -> Result<AlarmJournal, JournalError> {
        let mut slots: BTreeMap<AlarmKey, Slot> =
            system_alarms(project).into_iter().map(|(key, info)| (key, Slot { info, state: AlarmState::default() })).collect();
        for (path, tag) in &project.tags {
            for (name, info) in &tag.alarm_info {
                let key = AlarmKey { tag: path.clone(), alarm: name.clone() };
                slots.insert(key, Slot { info: info.clone(), state: AlarmState::default() });
            }
        }
        {
            let mut stmt = conn.prepare(
                "SELECT tag, alarm, active, condition_ts, unacknowledged, shelved_until, out_of_service, suppressed, untold FROM alarms",
            )?;
            let rows = stmt.query_map([], |r| {
                let tag = parsed(0, TagPath::parse(&r.get::<_, String>(0)?))?;
                Ok((AlarmKey { tag, alarm: r.get(1)? }, stored_state(r, 2)?))
            })?;
            for row in rows {
                let (key, state) = row?;
                if let Some(slot) = slots.get_mut(&key) {
                    slot.state = state;
                }
            }
        }
        Ok(AlarmJournal { conn, slots, floods: BTreeMap::new(), counts: JournalCounts::default(), recheck_all: true, failed: false })
    }

    pub fn add_system_alarm(&mut self, tag: &TagPath, alarm: &str, info: AlarmInfo) -> Result<(), JournalError> {
        let key = AlarmKey { tag: tag.clone(), alarm: alarm.to_string() };
        let state = self
            .conn
            .query_row(
                "SELECT active, condition_ts, unacknowledged, shelved_until, out_of_service, suppressed, untold FROM alarms WHERE tag = ?1 AND alarm = ?2",
                params![key.tag.as_str(), key.alarm],
                |r| stored_state(r, 0),
            )
            .optional()?
            .unwrap_or_default();
        self.slots.insert(key, Slot { info, state });
        Ok(())
    }

    #[must_use]
    pub fn counts(&self) -> JournalCounts {
        self.counts
    }

    #[must_use]
    pub fn alarm(&self, tag: &TagPath, alarm: &str) -> Option<AlarmView> {
        let key = AlarmKey { tag: tag.clone(), alarm: alarm.to_string() };
        self.slots.get(&key).map(|slot| view(&key, slot))
    }

    #[must_use]
    pub fn alarms(&self) -> Vec<AlarmView> {
        self.slots.iter().map(|(key, slot)| view(key, slot)).collect()
    }

    #[must_use]
    pub fn flooded(&self) -> Vec<AreaName> {
        self.floods.iter().filter(|(_, w)| w.in_flood).map(|(area, _)| area.clone()).collect()
    }

    #[must_use]
    pub fn in_flood(&self, area: &AreaName) -> bool {
        self.floods.get(area).is_some_and(|w| w.in_flood)
    }

    pub fn entries(&self, after: i64, limit: usize) -> Result<Vec<Entry>, JournalError> {
        let mut stmt = self.conn.prepare(
            "SELECT seq, at, kind, annunciate, tag, alarm, state, transition, ts, late, until_ts, actor, role, reason, edge, areas, from_ts, to_ts, area \
             FROM journal WHERE seq > ?1 ORDER BY seq LIMIT ?2",
        )?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = stmt.query_map(params![after, limit], read_entry)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn entries_of_active_alarms(&self) -> Result<Vec<Entry>, JournalError> {
        let mut stmt = self.conn.prepare(
            "SELECT j.seq, j.at, j.kind, j.annunciate, j.tag, j.alarm, j.state, j.transition, j.ts, j.late, j.until_ts, j.actor, j.role, j.reason, \
             j.edge, j.areas, j.from_ts, j.to_ts, j.area FROM journal j JOIN alarms a ON a.tag = j.tag AND a.alarm = j.alarm \
             WHERE a.active = 1 AND a.shelved_until IS NULL AND a.out_of_service = 0 AND a.suppressed = 0 \
             AND j.seq >= (SELECT max(seq) FROM journal WHERE tag = a.tag AND alarm = a.alarm AND annunciate = 1) ORDER BY j.seq",
        )?;
        let rows = stmt.query_map([], read_entry)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn last_entry(&self) -> Result<i64, JournalError> {
        Ok(self.conn.query_row("SELECT coalesce(max(seq), 0) FROM journal", [], |r| r.get(0))?)
    }

    #[must_use]
    pub fn conditions(&self) -> Vec<Condition> {
        self.slots
            .iter()
            .filter_map(|(key, slot)| Some(Condition { alarm: key.clone(), suppressed_when: slot.info.suppressed_when.clone()? }))
            .collect()
    }

    pub fn apply(&mut self, messages: &[DataMessage], suppression: &[Suppression], now: Timestamp) -> Result<Vec<Entry>, JournalError> {
        self.guard()?;
        let result = self.apply_inner(messages, suppression, now);
        self.settle(result)
    }

    pub fn act(&mut self, tag: &TagPath, alarm: &str, action: &Action, actor: &Actor, now: Timestamp) -> Result<Vec<Entry>, ActError> {
        self.guard().map_err(ActError::Journal)?;
        let key = AlarmKey { tag: tag.clone(), alarm: alarm.to_string() };
        let Some(slot) = self.slots.get(&key) else { return Err(ActError::UnknownAlarm) };
        let mut probe = slot.state;
        let _ = probe.expire(now);
        probe.act(action, actor.role, slot.info.priority, now).map_err(ActError::Refused)?;
        let result = (|| {
            let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let mut pending = Vec::new();
            let mut touched = BTreeSet::new();
            expire_all(&mut self.slots, now, &mut pending, &mut touched);
            let slot = self.slots.get_mut(&key).ok_or(JournalError::Failed)?;
            let applied = slot.state.act(action, actor.role, slot.info.priority, now).map_err(|_| JournalError::Failed)?;
            let reason = match action {
                Action::Shelve { reason, .. } | Action::RemoveFromService { reason } => Some(reason.clone()),
                _ => None,
            };
            pending.push(alarm_record(&key, applied, Some(actor.clone()), reason, slot.state, now));
            touched.insert(key.clone());
            commit(tx, &self.slots, &touched, pending)
        })();
        self.settle(result).map_err(ActError::Journal)
    }

    fn guard(&self) -> Result<(), JournalError> {
        if self.failed {
            Err(JournalError::Failed)
        } else {
            Ok(())
        }
    }

    fn settle(&mut self, result: Result<Vec<Entry>, JournalError>) -> Result<Vec<Entry>, JournalError> {
        if result.is_err() {
            self.failed = true;
        }
        result
    }

    fn apply_inner(&mut self, messages: &[DataMessage], suppression: &[Suppression], now: Timestamp) -> Result<Vec<Entry>, JournalError> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut pending = Vec::new();
        let mut touched = BTreeSet::new();
        expire_all(&mut self.slots, now, &mut pending, &mut touched);
        if std::mem::take(&mut self.recheck_all) {
            for (key, slot) in self.slots.iter_mut().filter(|(_, slot)| slot.info.suppressed_when.is_none()) {
                if let Some(applied) = slot.state.set_suppressed(false) {
                    pending.push(alarm_record(key, applied, None, None, slot.state, now));
                    touched.insert(key.clone());
                }
            }
        }
        for Suppression { alarm: key, suppressed } in suppression {
            let Some(slot) = self.slots.get_mut(key) else { continue };
            if let Some(applied) = slot.state.set_suppressed(*suppressed) {
                pending.push(alarm_record(key, applied, None, None, slot.state, now));
                touched.insert(key.clone());
            }
        }
        let mut seen: HashSet<Identity> = HashSet::new();
        for message in messages {
            match message {
                DataMessage::Alarm(event) => {
                    let key = AlarmKey { tag: event.tag.clone(), alarm: event.alarm.clone() };
                    let Some(slot) = self.slots.get_mut(&key) else {
                        self.counts.unknown_events += 1;
                        continue;
                    };
                    if seen.contains(&message.identity()) || already_applied(&tx, event)? {
                        self.counts.duplicates += 1;
                        continue;
                    }
                    seen.insert(message.identity());
                    let applied = slot.state.apply(event.transition, event.ts);
                    pending.push(alarm_record(&key, applied, None, None, slot.state, now));
                    touched.insert(key);
                }
                DataMessage::Gap(gap) if gap.alarm_events_lost => {
                    if seen.contains(&message.identity()) || already_lost(&tx, gap)? {
                        self.counts.duplicates += 1;
                        continue;
                    }
                    seen.insert(message.identity());
                    let record = Record::EventsLost { edge: gap.edge.clone(), areas: sorted_areas(&gap.areas), from: gap.from, to: gap.to };
                    pending.push(Pending { at: now, annunciate: true, record });
                }
                _ => {}
            }
        }
        let mut floods = Vec::new();
        for p in &pending {
            if let Record::Alarm { tag, change: Change::Event { .. }, .. } = &p.record {
                if p.annunciate {
                    let window = self.floods.entry(tag.area()).or_default();
                    if let Some(started) = window.record(now) {
                        floods.push(Pending { at: now, annunciate: true, record: Record::Flood { area: tag.area(), started } });
                    }
                }
            }
        }
        for (area, window) in &mut self.floods {
            if let Some(started) = window.tick(now) {
                floods.push(Pending { at: now, annunciate: true, record: Record::Flood { area: area.clone(), started } });
            }
        }
        pending.extend(floods);
        commit(tx, &self.slots, &touched, pending)
    }
}

fn stored_state(r: &rusqlite::Row<'_>, first: usize) -> rusqlite::Result<AlarmState> {
    Ok(AlarmState {
        active: r.get(first)?,
        condition_ts: at_most(r, first + 1)?,
        unacknowledged: r.get(first + 2)?,
        shelved_until: at_most(r, first + 3)?,
        out_of_service: r.get(first + 4)?,
        suppressed: r.get(first + 5)?,
        untold: r.get(first + 6)?,
    })
}

fn view(key: &AlarmKey, slot: &Slot) -> AlarmView {
    AlarmView { tag: key.tag.clone(), alarm: key.alarm.clone(), info: slot.info.clone(), state: slot.state }
}

fn alarm_record(
    key: &AlarmKey,
    applied: Applied,
    actor: Option<Actor>,
    reason: Option<String>,
    state: AlarmState,
    now: Timestamp,
) -> Pending {
    let at = match applied.change {
        Change::ShelveExpired { at } => at,
        _ => now,
    };
    let record =
        Record::Alarm { tag: key.tag.clone(), alarm: key.alarm.clone(), change: applied.change, actor, reason, state: state.lifecycle() };
    Pending { at, annunciate: applied.annunciate, record }
}

fn expire_all(slots: &mut BTreeMap<AlarmKey, Slot>, now: Timestamp, pending: &mut Vec<Pending>, touched: &mut BTreeSet<AlarmKey>) {
    let mut expired: Vec<(Timestamp, AlarmKey)> = slots
        .iter()
        .filter_map(|(key, slot)| slot.state.shelved_until.filter(|until| *until <= now).map(|until| (until, key.clone())))
        .collect();
    expired.sort();
    for (_, key) in expired {
        let Some(slot) = slots.get_mut(&key) else { continue };
        if let Some(applied) = slot.state.expire(now) {
            pending.push(alarm_record(&key, applied, None, None, slot.state, now));
            touched.insert(key);
        }
    }
}

fn already_applied(tx: &Transaction<'_>, e: &AlarmEvent) -> Result<bool, JournalError> {
    let found = tx
        .query_row(
            "SELECT 1 FROM journal WHERE kind = 'event' AND tag = ?1 AND alarm = ?2 AND transition = ?3 AND ts = ?4",
            params![e.tag.as_str(), e.alarm, transition_name(e.transition), e.ts.epoch_ms()],
            |_| Ok(()),
        )
        .optional()?;
    Ok(found.is_some())
}

fn already_lost(tx: &Transaction<'_>, g: &GapMarker) -> Result<bool, JournalError> {
    let found = tx
        .query_row(
            "SELECT 1 FROM journal WHERE kind = 'events_lost' AND edge = ?1 AND areas = ?2 AND from_ts = ?3 AND to_ts = ?4",
            params![g.edge.as_str(), areas_key(g), g.from.epoch_ms(), g.to.epoch_ms()],
            |_| Ok(()),
        )
        .optional()?;
    Ok(found.is_some())
}

fn commit(
    tx: Transaction<'_>,
    slots: &BTreeMap<AlarmKey, Slot>,
    touched: &BTreeSet<AlarmKey>,
    pending: Vec<Pending>,
) -> Result<Vec<Entry>, JournalError> {
    let mut entries = Vec::with_capacity(pending.len());
    for p in pending {
        insert(&tx, &p)?;
        entries.push(Entry { seq: tx.last_insert_rowid(), at: p.at, annunciate: p.annunciate, record: p.record });
    }
    for key in touched {
        let Some(slot) = slots.get(key) else { continue };
        let s = slot.state;
        tx.execute(
            "INSERT INTO alarms (tag, alarm, active, condition_ts, unacknowledged, shelved_until, out_of_service, suppressed, untold) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) ON CONFLICT (tag, alarm) DO UPDATE SET active = excluded.active, \
             condition_ts = excluded.condition_ts, unacknowledged = excluded.unacknowledged, shelved_until = excluded.shelved_until, \
             out_of_service = excluded.out_of_service, suppressed = excluded.suppressed, untold = excluded.untold",
            params![
                key.tag.as_str(),
                key.alarm,
                s.active,
                s.condition_ts.map(Timestamp::epoch_ms),
                s.unacknowledged,
                s.shelved_until.map(Timestamp::epoch_ms),
                s.out_of_service,
                s.suppressed,
                s.untold
            ],
        )?;
    }
    tx.commit()?;
    Ok(entries)
}

#[derive(Default)]
struct Row {
    kind: &'static str,
    tag: Option<String>,
    alarm: Option<String>,
    state: Option<&'static str>,
    transition: Option<&'static str>,
    ts: Option<i64>,
    late: Option<i64>,
    until: Option<i64>,
    actor: Option<String>,
    role: Option<&'static str>,
    reason: Option<String>,
    edge: Option<String>,
    areas: Option<String>,
    from: Option<i64>,
    to: Option<i64>,
    area: Option<String>,
}

fn insert(tx: &Transaction<'_>, p: &Pending) -> Result<(), JournalError> {
    let row = match &p.record {
        Record::Alarm { tag, alarm, change, actor, reason, state } => {
            let mut row = Row {
                kind: change.kind(),
                tag: Some(tag.to_string()),
                alarm: Some(alarm.clone()),
                state: Some(state.name()),
                actor: actor.as_ref().map(|a| a.identity.clone()),
                role: actor.as_ref().map(|a| a.role.name()),
                reason: reason.clone(),
                ..Row::default()
            };
            match change {
                Change::Event { transition, ts, late } => {
                    row.transition = Some(transition_name(*transition));
                    row.ts = Some(ts.epoch_ms());
                    row.late = Some(flag(*late));
                }
                Change::Shelved { until } => row.until = Some(until.epoch_ms()),
                Change::ShelveExpired { at } => row.until = Some(at.epoch_ms()),
                _ => {}
            }
            row
        }
        Record::EventsLost { edge, areas, from, to } => Row {
            kind: "events_lost",
            edge: Some(edge.to_string()),
            areas: Some(joined(areas)),
            from: Some(from.epoch_ms()),
            to: Some(to.epoch_ms()),
            ..Row::default()
        },
        Record::Flood { area, started } => {
            Row { kind: if *started { "flood_started" } else { "flood_ended" }, area: Some(area.to_string()), ..Row::default() }
        }
    };
    tx.execute(
        "INSERT INTO journal (at, kind, annunciate, tag, alarm, state, transition, ts, late, until_ts, actor, role, reason, edge, areas, from_ts, to_ts, area) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
        params![
            p.at.epoch_ms(),
            row.kind,
            flag(p.annunciate),
            row.tag,
            row.alarm,
            row.state,
            row.transition,
            row.ts,
            row.late,
            row.until,
            row.actor,
            row.role,
            row.reason,
            row.edge,
            row.areas,
            row.from,
            row.to,
            row.area
        ],
    )?;
    Ok(())
}

fn read_entry(r: &rusqlite::Row<'_>) -> rusqlite::Result<Entry> {
    let kind: String = r.get(2)?;
    let text = |i: usize| -> rusqlite::Result<String> { Ok(r.get::<_, Option<String>>(i)?.unwrap_or_default()) };
    let number = |i: usize| -> rusqlite::Result<i64> { Ok(r.get::<_, Option<i64>>(i)?.unwrap_or_default()) };
    let at = |i: usize| -> rusqlite::Result<Timestamp> { number(i).map(Timestamp::from_epoch_ms) };
    let record = match kind.as_str() {
        "events_lost" => Record::EventsLost {
            edge: parsed(14, EdgeId::parse(&text(14)?))?,
            areas: text(15)?
                .split(',')
                .filter(|a| !a.is_empty())
                .map(|a| parsed(15, AreaName::parse(a)))
                .collect::<rusqlite::Result<_>>()?,
            from: at(16)?,
            to: at(17)?,
        },
        "flood_started" | "flood_ended" => {
            Record::Flood { area: parsed(18, AreaName::parse(&text(18)?))?, started: kind == "flood_started" }
        }
        _ => {
            let change = match kind.as_str() {
                "event" => Change::Event { transition: transition_of(&text(7)?), ts: at(8)?, late: number(9)? != 0 },
                "acknowledged" => Change::Acknowledged,
                "shelved" => Change::Shelved { until: at(10)? },
                "unshelved" => Change::Unshelved,
                "shelve_expired" => Change::ShelveExpired { at: at(10)? },
                "removed_from_service" => Change::RemovedFromService,
                "returned_to_service" => Change::ReturnedToService,
                "suppressed" => Change::Suppressed,
                _ => Change::Unsuppressed,
            };
            let actor = match (r.get::<_, Option<String>>(11)?, r.get::<_, Option<String>>(12)?.as_deref().and_then(Role::parse)) {
                (Some(identity), Some(role)) => Some(Actor { identity, role }),
                _ => None,
            };
            Record::Alarm {
                tag: parsed(4, TagPath::parse(&text(4)?))?,
                alarm: text(5)?,
                change,
                actor,
                reason: r.get(13)?,
                state: Lifecycle::parse(&text(6)?).unwrap_or(Lifecycle::Normal),
            }
        }
    };
    Ok(Entry { seq: r.get(0)?, at: Timestamp::from_epoch_ms(r.get(1)?), annunciate: r.get::<_, i64>(3)? != 0, record })
}
