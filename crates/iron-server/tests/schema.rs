mod common;

use std::path::Path;

use common::{project, TempDir, DB};
use iron_server::{AlarmJournal, JournalError, MIGRATIONS, SCHEMA_VERSION};
use iron_sqlite::Profile;
use iron_testkit::store::{schema, upgrade_by_a_later_migration};

const RELEASED_V1: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/alarms-v1.db");

#[test]
fn req_dep_007_an_alarm_journal_written_by_the_released_version_1_opens_with_its_state_and_entries() {
    let dir = TempDir::new("alarms-v1");
    let path = dir.copy_in(Path::new(RELEASED_V1), DB);
    assert_eq!(schema(&path).0, 1);
    let journal = AlarmJournal::open(&path, &project()).unwrap();
    let high = journal.alarm(&common::path("zone_1.temp"), "high").unwrap();
    assert!(high.state.active && high.state.unacknowledged, "{high:?}");
    assert!(!journal.entries(0, 100).unwrap().is_empty());
    drop(journal);
    assert_eq!(schema(&path).0, SCHEMA_VERSION);
}

#[test]
fn req_dep_007_008_an_alarm_journal_upgraded_by_a_later_migration_keeps_its_data_and_this_binary_refuses_it() {
    let dir = TempDir::new("alarms-v2");
    let path = dir.copy_in(Path::new(RELEASED_V1), DB);
    let kept = upgrade_by_a_later_migration(&path, Profile::RECORD, MIGRATIONS, "SELECT count(*) FROM alarms WHERE active = 1");
    assert_eq!(kept, 1);
    let refused = AlarmJournal::open(&path, &project()).err();
    assert_eq!(refused, Some(JournalError::Open(iron_sqlite::Error::Newer { found: SCHEMA_VERSION + 1, known: SCHEMA_VERSION })));
}
