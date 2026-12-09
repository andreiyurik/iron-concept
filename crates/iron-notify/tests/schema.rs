use std::path::Path;

use iron_notify::store::{Store, LAST_SEQ, MIGRATIONS, SCHEMA_VERSION};
use iron_notify::StoreError;
use iron_sqlite::Profile;
use iron_testkit::dir::TempDir;
use iron_testkit::store::{schema, upgrade_by_a_later_migration};

const RELEASED_V1: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/notify-v1.db");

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
    let kept = upgrade_by_a_later_migration(&path, Profile::RECORD, MIGRATIONS, "SELECT count(*) FROM outbox");
    assert_eq!(kept, 1);
    let refused = Store::open(&path, std::time::Duration::from_secs(5)).err();
    assert_eq!(refused, Some(StoreError::Open(iron_sqlite::Error::Newer { found: SCHEMA_VERSION + 1, known: SCHEMA_VERSION })));
}
