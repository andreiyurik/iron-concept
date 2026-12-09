use std::path::Path;

use iron_domain::path::TagPath;
use iron_domain::time::Timestamp;
use iron_domain::transport::{DataMessage, SampleMessage};
use iron_domain::{Quality, Value};
use iron_edge::store::{quarantine_path, Store, MIGRATIONS};
use iron_sqlite::Profile;
use iron_testkit::dir::TempDir;
use iron_testkit::store::{schema, upgrade_by_a_later_migration};

const RELEASED_V1: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/buffer-v1.db");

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
    let kept = upgrade_by_a_later_migration(&path, Profile::BUFFER, MIGRATIONS, "SELECT count(*) FROM messages");
    assert_eq!(kept, 1);
    let upgraded = std::fs::read(&path).unwrap();
    let at = Timestamp::from_epoch_ms(42);
    let opened = Store::open(&path, at).unwrap();
    assert_eq!(opened.quarantined, Some(quarantine_path(&path, at)));
    assert_eq!(std::fs::read(quarantine_path(&path, at)).unwrap(), upgraded, "the newer store is moved aside, not written");
    assert!(opened.recovered.image.entries.is_empty());
}
