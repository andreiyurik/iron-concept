use std::path::Path;

use iron_domain::path::TagPath;
use iron_domain::time::Timestamp;
use iron_domain::transport::{DataMessage, SampleMessage};
use iron_domain::{Quality, Value};
use iron_edge::store::{quarantine_path, Store, MIGRATIONS};
use iron_sqlite::{Migration, Profile};
use iron_testkit::dir::TempDir;
use rusqlite::Connection;

const RELEASED_V1: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/buffer-v1.db");
const LATER: Migration = Migration { version: 2, sql: "CREATE TABLE later (x INTEGER);" };

fn schema(path: &Path) -> (i64, Vec<String>) {
    let conn = Connection::open(path).unwrap();
    let version = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
    let mut stmt = conn.prepare("SELECT sql FROM sqlite_master ORDER BY name").unwrap();
    let sql = stmt.query_map([], |r| r.get::<_, Option<String>>(0)).unwrap().map(|s| s.unwrap().unwrap_or_default()).collect();
    (version, sql)
}

#[test]
fn req_dep_007_an_edge_buffer_written_by_the_released_version_1_opens_unchanged() {
    let dir = TempDir::new("buffer-v1");
    let path = dir.copy_in(Path::new(RELEASED_V1), "buffer.db");
    let before = schema(&path);
    assert_eq!(before.0, 1);
    let opened = Store::open(&path, Timestamp::from_epoch_ms(9_000)).unwrap();
    assert_eq!(opened.quarantined, None);
    let sample = DataMessage::Sample(SampleMessage {
        tag: TagPath::parse("zone.a").unwrap(),
        value: Some(Value::Number(1.5)),
        quality: Quality::Good,
        ts: Timestamp::from_epoch_ms(1_000),
        clock_suspect: false,
    });
    assert_eq!(opened.recovered.image.entries, [(7, sample)]);
    assert_eq!((opened.recovered.covered_until, opened.recovered.clean), (Some(Timestamp::from_epoch_ms(2_000)), true));
    drop(opened);
    assert_eq!(schema(&path), before);
}

#[test]
fn req_dep_007_008_edg_033_an_edge_buffer_upgraded_by_a_later_migration_keeps_its_data_and_this_binary_quarantines_it() {
    let dir = TempDir::new("buffer-v2");
    let path = dir.copy_in(Path::new(RELEASED_V1), "buffer.db");
    let mut later = MIGRATIONS.to_vec();
    later.push(LATER);
    let conn = iron_sqlite::open(&path, Profile::BUFFER, &later).unwrap();
    let kept: i64 = conn.query_row("SELECT count(*) FROM messages", [], |r| r.get(0)).unwrap();
    assert_eq!(kept, 1);
    drop(conn);
    let upgraded = std::fs::read(&path).unwrap();
    let at = Timestamp::from_epoch_ms(42);
    let opened = Store::open(&path, at).unwrap();
    assert_eq!(opened.quarantined, Some(quarantine_path(&path, at)));
    assert_eq!(std::fs::read(quarantine_path(&path, at)).unwrap(), upgraded, "the newer store is moved aside, not written");
    assert!(opened.recovered.image.entries.is_empty());
}
