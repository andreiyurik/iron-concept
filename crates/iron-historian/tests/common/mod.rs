#![allow(dead_code)]

use iron_domain::history::{InForce, Keep, Retention};
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage, GapMarker, SampleMessage};
use iron_domain::{Quality, Value};
use iron_historian::SqliteHistorian;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(label: &str) -> TempDir {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let dir = std::env::temp_dir().join(format!(
            "iron-historian-{label}-{}-{}-{nanos}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    pub fn db(&self) -> PathBuf {
        self.0.join("historian.db")
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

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

pub const HOUR: i64 = 3_600_000;

pub fn in_force(ms: i64) -> InForce {
    InForce { default_ms: ms, ..InForce::default() }
}

pub fn open(dir: &TempDir, retention: Retention) -> SqliteHistorian {
    open_with(dir, retention, HOUR)
}

pub fn open_with(dir: &TempDir, retention: Retention, in_force_ms: i64) -> SqliteHistorian {
    SqliteHistorian::open(&dir.db(), retention, in_force(in_force_ms)).unwrap()
}

pub fn sample(tag: &str, ts: i64, value: f64) -> DataMessage {
    DataMessage::Sample(SampleMessage {
        tag: tag.into(),
        value: Some(Value::Number(value)),
        quality: Quality::Good,
        ts,
        clock_suspect: false,
    })
}

pub fn sample_with(tag: &str, ts: i64, value: Option<Value>, quality: Quality, clock_suspect: bool) -> DataMessage {
    DataMessage::Sample(SampleMessage { tag: tag.into(), value, quality, ts, clock_suspect })
}

pub fn gap(areas: &[&str], from: i64, to: i64) -> DataMessage {
    DataMessage::Gap(GapMarker {
        edge: "edge_01".into(),
        areas: areas.iter().map(|a| (*a).to_string()).collect(),
        from,
        to,
        alarm_events_lost: false,
    })
}

pub fn alarm(tag: &str, ts: i64, transition: AlarmTransition) -> DataMessage {
    DataMessage::Alarm(AlarmEvent { tag: tag.into(), alarm: "high".into(), transition, ts })
}
