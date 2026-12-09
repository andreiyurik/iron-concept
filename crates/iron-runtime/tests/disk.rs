use std::path::Path;

use iron_domain::history::{InForce, Item, Retention};
use iron_domain::path::TagPath;
use iron_domain::transport::{DataMessage, SampleMessage};
use iron_domain::{Quality, Value};
use iron_historian::{SqliteHistorian, Storage};
use iron_runtime::disk::{reserve, Disk, ReservedHistorian, RESERVE_CAP};
use iron_server::{Store, StoreError};
use iron_testkit::dir::TempDir;
use iron_testkit::time::{at, ms, T0};

const TOTAL: u64 = 10_000_000;
const RESERVE: u64 = TOTAL / 10;

fn sample(ts: i64) -> DataMessage {
    let tag = TagPath::parse("plant.level").unwrap();
    DataMessage::Sample(SampleMessage { tag, value: Some(Value::Number(1.0)), quality: Quality::Good, ts: at(ts), clock_suspect: false })
}

fn open(dir: &TempDir) -> SqliteHistorian {
    SqliteHistorian::open(&dir.join("historian.db"), Retention::default(), InForce::default()).unwrap()
}

fn stored(dir: &TempDir) -> usize {
    let items = open(dir).raw(&TagPath::parse("plant.level").unwrap(), at(0), at(i64::MAX)).unwrap();
    items.iter().filter(|item| matches!(item, Item::Value { .. })).count()
}

fn just_below_the_reserve(_: &Path) -> Option<Disk> {
    Some(Disk { available: RESERVE - 1, total: TOTAL })
}

fn at_the_reserve(_: &Path) -> Option<Disk> {
    Some(Disk { available: RESERVE, total: TOTAL })
}

fn unknown(_: &Path) -> Option<Disk> {
    None
}

#[test]
fn req_his_017_the_reserve_is_a_tenth_of_the_disk_up_to_one_gib() {
    assert_eq!(reserve(TOTAL), RESERVE);
    assert_eq!(reserve(64 << 30), RESERVE_CAP);
    assert_eq!(RESERVE_CAP, 1 << 30);
}

#[test]
fn req_his_017_below_the_reserve_the_historian_refuses_and_stores_nothing() {
    let dir = TempDir::new("reserve-below");
    let mut store = ReservedHistorian::new(open(&dir), dir.path(), just_below_the_reserve);
    assert!(matches!(store.write(&[sample(T0)]), Err(StoreError::Full(why)) if why.contains("below the reserve")));
    assert_eq!(stored(&dir), 0);
    let mut store = ReservedHistorian::new(open(&dir), dir.path(), at_the_reserve);
    assert_eq!(store.write(&[sample(T0)]), Ok(()));
    let mut store = ReservedHistorian::new(open(&dir), dir.path(), unknown);
    assert_eq!(store.write(&[sample(T0 + 1)]), Ok(()), "a disk that cannot be measured is not refused");
    assert_eq!(stored(&dir), 2);
}

#[test]
fn req_his_017_pages_retention_freed_inside_the_file_count_as_room() {
    let dir = TempDir::new("reserve-freed");
    let mut historian = open(&dir);
    let batch: Vec<DataMessage> = (0..5_000).map(|i| sample(T0 + i * 1_000)).collect();
    historian.write(&batch).unwrap();
    let now = at(T0 + ms(200 * 86_400_000).as_ms());
    while historian.maintain(now).unwrap().rollups_pending {}
    assert!(historian.reusable_bytes().unwrap() > 0);
    let mut store = ReservedHistorian::new(historian, dir.path(), just_below_the_reserve);
    assert_eq!(store.write(&[sample(T0 + 10_000_000)]), Ok(()));
}
