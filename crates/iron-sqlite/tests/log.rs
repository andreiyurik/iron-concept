use std::sync::{Mutex, PoisonError};

use iron_sqlite::{open, Migration, Profile};
use iron_testkit::dir::TempDir;
use log::{LevelFilter, Log, Metadata, Record};

const V1: Migration = Migration { version: 1, sql: "CREATE TABLE readings (id INTEGER PRIMARY KEY, value REAL NOT NULL);" };
const V2: Migration = Migration { version: 2, sql: "ALTER TABLE readings ADD COLUMN unit TEXT NOT NULL DEFAULT 'degC';" };

struct Capture {
    lines: Mutex<Vec<String>>,
}

impl Log for Capture {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &Record<'_>) {
        let line = format!("{} {}", record.level().as_str().to_ascii_lowercase(), record.args());
        self.lines.lock().unwrap_or_else(PoisonError::into_inner).push(line);
    }

    fn flush(&self) {}
}

static CAPTURE: Capture = Capture { lines: Mutex::new(Vec::new()) };

#[test]
fn req_dep_015_a_store_logs_its_creation_and_each_migration_but_not_a_plain_reopen_at_info() {
    log::set_logger(&CAPTURE).unwrap();
    log::set_max_level(LevelFilter::Info);
    let dir = TempDir::new("sqlite-log");
    let path = dir.join("store.db");
    drop(open(&path, Profile::RECORD, &[V1]).unwrap());
    drop(open(&path, Profile::RECORD, &[V1]).unwrap());
    drop(open(&path, Profile::RECORD, &[V1, V2]).unwrap());
    let shown = path.display().to_string();
    let lines = CAPTURE.lines.lock().unwrap().clone();
    assert_eq!(
        lines,
        [
            format!("info store created path={shown} profile=record schema=1"),
            format!("info store migrated path={shown} profile=record from=1 to=2"),
        ]
    );
}
