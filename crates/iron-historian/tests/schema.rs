mod common;

use std::path::Path;

use common::{at, forever, in_force, At, TempDir, DB, HOUR};
use iron_domain::history::Item;
use iron_domain::transport::{AlarmEvent, AlarmTransition};
use iron_historian::{Error, SqliteHistorian, MIGRATIONS, SCHEMA_VERSION};
use iron_sqlite::Profile;
use iron_testkit::store::{schema, upgrade_by_a_later_migration};

const RELEASED_V1: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/historian-v1.db");

fn values(items: &[Item]) -> Vec<(i64, Option<f64>)> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Value { sample, .. } => Some((sample.ts.epoch_ms(), sample.value)),
            _ => None,
        })
        .collect()
}

#[test]
fn req_dep_007_a_historian_written_by_the_released_version_1_opens_unchanged() {
    let dir = TempDir::new("historian-v1");
    let path = dir.copy_in(Path::new(RELEASED_V1), DB);
    let before = schema(&path);
    assert_eq!(before.0, 1);
    let h = SqliteHistorian::open(&path, forever(), in_force(HOUR)).unwrap();
    assert_eq!(values(&h.raw_at("zone.a", 0, 2_500).unwrap()), [(1_000, Some(1.5)), (2_000, Some(2.5))]);
    let events = h.alarm_events_at(0, 10_000).unwrap();
    assert_eq!(
        events,
        [AlarmEvent { tag: common::path("zone.a"), alarm: "high".into(), transition: AlarmTransition::Active, ts: at(5_000) }]
    );
    drop(h);
    assert_eq!(schema(&path), before);
}

#[test]
fn req_dep_007_008_a_historian_upgraded_by_a_later_migration_keeps_its_data_and_this_binary_refuses_it() {
    let dir = TempDir::new("historian-v2");
    let path = dir.copy_in(Path::new(RELEASED_V1), DB);
    let kept = upgrade_by_a_later_migration(&path, Profile::RECORD, MIGRATIONS, "SELECT count(*) FROM samples");
    assert_eq!(kept, 2);
    let refused = SqliteHistorian::open(&path, forever(), in_force(HOUR)).err();
    assert_eq!(refused, Some(Error::Open(iron_sqlite::Error::Newer { found: SCHEMA_VERSION + 1, known: SCHEMA_VERSION })));
}
