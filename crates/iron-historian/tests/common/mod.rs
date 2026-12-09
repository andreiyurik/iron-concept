#![allow(dead_code, unused_imports)]

use iron_domain::history::{Bucket, InForce, Item, Keep, Retention, Width};
use iron_domain::path::{AreaName, EdgeId, TagPath};
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage, GapMarker, SampleMessage};
use iron_domain::{Quality, Value};
use iron_historian::{Error, Maintained, SqliteHistorian, Storage};

pub use iron_testkit::dir::TempDir;
pub use iron_testkit::time::{at, ms, HOUR};

pub fn path(tag: &str) -> TagPath {
    TagPath::parse(tag).unwrap()
}

pub trait At {
    fn raw_at(&self, tag: &str, from: i64, to: i64) -> Result<Vec<Item>, Error>;
    fn rollups_at(&self, tag: &str, width: Width, from: i64, to: i64) -> Result<Vec<Bucket>, Error>;
    fn alarm_events_at(&self, from: i64, to: i64) -> Result<Vec<AlarmEvent>, Error>;
    fn maintain_at(&mut self, now: i64) -> Result<Maintained, Error>;
}

impl<S: Storage> At for S {
    fn raw_at(&self, tag: &str, from: i64, to: i64) -> Result<Vec<Item>, Error> {
        self.raw(&path(tag), at(from), at(to))
    }

    fn rollups_at(&self, tag: &str, width: Width, from: i64, to: i64) -> Result<Vec<Bucket>, Error> {
        self.rollups(&path(tag), width, at(from), at(to))
    }

    fn alarm_events_at(&self, from: i64, to: i64) -> Result<Vec<AlarmEvent>, Error> {
        self.alarm_events(at(from), at(to))
    }

    fn maintain_at(&mut self, now: i64) -> Result<Maintained, Error> {
        self.maintain(at(now))
    }
}

pub const DB: &str = "historian.db";

pub fn forever() -> Retention {
    Retention {
        raw: Keep::Forever,
        aggregates_1m: Keep::Forever,
        aggregates_5m: Keep::Forever,
        aggregates_1h: Keep::Forever,
        aggregates_1d: Keep::Forever,
        alarms: Keep::Forever,
        audit: Keep::Forever,
    }
}

pub fn in_force(ms: i64) -> InForce {
    InForce { default: iron_testkit::time::ms(ms), ..InForce::default() }
}

pub fn open(dir: &TempDir, retention: Retention) -> SqliteHistorian {
    open_with(dir, retention, HOUR)
}

pub fn open_with(dir: &TempDir, retention: Retention, in_force_ms: i64) -> SqliteHistorian {
    SqliteHistorian::open(&dir.join(DB), retention, in_force(in_force_ms)).unwrap()
}

pub fn sample(tag: &str, ts: i64, value: f64) -> DataMessage {
    DataMessage::Sample(SampleMessage {
        tag: path(tag),
        value: Some(Value::Number(value)),
        quality: Quality::Good,
        ts: at(ts),
        clock_suspect: false,
    })
}

pub fn sample_with(tag: &str, ts: i64, value: Option<Value>, quality: Quality, clock_suspect: bool) -> DataMessage {
    DataMessage::Sample(SampleMessage { tag: path(tag), value, quality, ts: at(ts), clock_suspect })
}

pub fn gap(areas: &[&str], from: i64, to: i64) -> DataMessage {
    DataMessage::Gap(GapMarker {
        edge: EdgeId::parse("edge_01").unwrap(),
        areas: areas.iter().map(|a| AreaName::parse(a).unwrap()).collect(),
        from: at(from),
        to: at(to),
        alarm_events_lost: false,
    })
}

pub fn alarm(tag: &str, ts: i64, transition: AlarmTransition) -> DataMessage {
    DataMessage::Alarm(AlarmEvent { tag: path(tag), alarm: "high".into(), transition, ts: at(ts) })
}
