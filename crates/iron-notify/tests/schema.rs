use std::path::Path;

use iron_notify::store::{Store, LAST_SEQ, MIGRATIONS, SCHEMA_VERSION};
use iron_notify::StoreError;
use iron_sqlite::{Migration, Profile};
use iron_testkit::dir::TempDir;
use rusqlite::Connection;

const RELEASED_V1: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/notify-v1.db");
const LATER: Migration = Migration { version: 2, sql: "CREATE TABLE later (x INTEGER);" };

fn schema(path: &Path) -> (i64, Vec<String>) {
    let conn = Connection::open(path).unwrap();
    let version = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
    let mut stmt = conn.prepare("SELECT sql FROM sqlite_master ORDER BY name").unwrap();
    let sql = stmt.query_map([], |r| r.get::<_, Option<String>>(0)).unwrap().map(|s| s.unwrap().unwrap_or_default()).collect();
    (version, sql)
}

#[test]
fn req_dep_007_a_notification_queue_written_by_the_released_version_1_opens_unchanged() {
    let dir = TempDir::new("notify-v1");
    let path = dir.copy_in(Path::new(RELEASED_V1), "notify.db");
    let before = schema(&path);
    assert_eq!(before.0, 1);
    let store = Store::open(&path, std::time::Duration::from_secs(5)).unwrap();
    assert_eq!(store.mark(LAST_SEQ).unwrap(), Some(9));
    assert_eq!(store.queued("telegram").unwrap(), 1);
    drop(store);
    assert_eq!(schema(&path), before);
}

#[test]
fn req_dep_007_008_a_notification_queue_upgraded_by_a_later_migration_keeps_its_data_and_this_binary_refuses_it() {
    let dir = TempDir::new("notify-v2");
    let path = dir.copy_in(Path::new(RELEASED_V1), "notify.db");
    let mut later = MIGRATIONS.to_vec();
    later.push(LATER);
    let conn = iron_sqlite::open(&path, Profile::RECORD, &later).unwrap();
    let kept: i64 = conn.query_row("SELECT count(*) FROM outbox", [], |r| r.get(0)).unwrap();
    assert_eq!(kept, 1);
    drop(conn);
    let refused = Store::open(&path, std::time::Duration::from_secs(5)).err();
    assert_eq!(refused, Some(StoreError::Open(iron_sqlite::Error::Newer { found: 2, known: SCHEMA_VERSION })));
}
