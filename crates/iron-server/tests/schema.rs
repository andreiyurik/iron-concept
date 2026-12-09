mod common;

use std::path::Path;

use common::{project, TempDir, DB};
use iron_server::{AlarmJournal, JournalError, MIGRATIONS, SCHEMA_VERSION};
use iron_sqlite::{Migration, Profile};
use rusqlite::Connection;

const RELEASED_V1: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/alarms-v1.db");
const LATER: Migration = Migration { version: 2, sql: "CREATE TABLE later (x INTEGER);" };

fn schema(path: &Path) -> (i64, Vec<String>) {
    let conn = Connection::open(path).unwrap();
    let version = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
    let mut stmt = conn.prepare("SELECT sql FROM sqlite_master ORDER BY name").unwrap();
    let sql = stmt.query_map([], |r| r.get::<_, Option<String>>(0)).unwrap().map(|s| s.unwrap().unwrap_or_default()).collect();
    (version, sql)
}

#[test]
fn req_dep_007_an_alarm_journal_written_by_the_released_version_1_opens_unchanged() {
    let dir = TempDir::new("alarms-v1");
    let path = dir.copy_in(Path::new(RELEASED_V1), DB);
    let before = schema(&path);
    assert_eq!(before.0, 1);
    let journal = AlarmJournal::open(&path, &project()).unwrap();
    let high = journal.alarm(&common::path("zone_1.temp"), "high").unwrap();
    assert!(high.state.active && high.state.unacknowledged, "{high:?}");
    assert!(!journal.entries(0, 100).unwrap().is_empty());
    drop(journal);
    assert_eq!(schema(&path), before);
}

#[test]
fn req_dep_007_008_an_alarm_journal_upgraded_by_a_later_migration_keeps_its_data_and_this_binary_refuses_it() {
    let dir = TempDir::new("alarms-v2");
    let path = dir.copy_in(Path::new(RELEASED_V1), DB);
    let mut later = MIGRATIONS.to_vec();
    later.push(LATER);
    let conn = iron_sqlite::open(&path, Profile::RECORD, &later).unwrap();
    let kept: i64 = conn.query_row("SELECT count(*) FROM alarms WHERE active = 1", [], |r| r.get(0)).unwrap();
    assert_eq!(kept, 1);
    drop(conn);
    let refused = AlarmJournal::open(&path, &project()).err();
    assert_eq!(refused, Some(JournalError::Open(iron_sqlite::Error::Newer { found: 2, known: SCHEMA_VERSION })));
}
