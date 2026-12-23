use std::path::Path;
use std::sync::Arc;

use iron_domain::history::{InForce, Item, Lost, Retention};
use iron_domain::path::{AreaName, EdgeId, TagPath};
use iron_domain::transport::{DataMessage, Ownership, SampleMessage};
use iron_domain::{Quality, Value};
use iron_historian::{SqliteHistorian, Storage};
use iron_runtime::disk::{reserve, Disk, ReservedHistorian, RESERVE_CAP};
use iron_server::{AlarmJournal, Server, Store, StoreError};
use iron_testkit::dir::TempDir;
use iron_testkit::time::{at, ms, T0};
use iron_transport::ManualClock;

const TOTAL: u64 = 10_000_000;
const RESERVE: u64 = TOTAL / 10;

fn sample(ts: i64) -> DataMessage {
    level(ts, 1.0)
}

fn level(ts: i64, value: f64) -> DataMessage {
    let tag = TagPath::parse("plant.level").unwrap();
    DataMessage::Sample(SampleMessage { tag, value: Some(Value::Number(value)), quality: Quality::Good, ts: at(ts), clock_suspect: false })
}

fn historian(dir: &Path) -> SqliteHistorian {
    SqliteHistorian::open(&dir.join("historian.db"), Retention::default(), InForce::default()).unwrap()
}

fn stored(dir: &TempDir) -> usize {
    let items = historian(dir.path()).raw(&TagPath::parse("plant.level").unwrap(), at(0), at(i64::MAX)).unwrap();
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
    let mut store = ReservedHistorian::new(historian(dir.path()), dir.path(), just_below_the_reserve);
    assert!(matches!(store.write(&[sample(T0)]), Err(StoreError::Full(why)) if why.contains("below the reserve")));
    assert_eq!(stored(&dir), 0);
    let mut store = ReservedHistorian::new(historian(dir.path()), dir.path(), at_the_reserve);
    assert_eq!(store.write(&[sample(T0)]), Ok(()));
    let mut store = ReservedHistorian::new(historian(dir.path()), dir.path(), unknown);
    assert_eq!(store.write(&[sample(T0 + 1)]), Ok(()), "a disk that cannot be measured is not refused");
    assert_eq!(stored(&dir), 2);
}

#[test]
fn req_his_017_pages_retention_freed_inside_the_file_count_as_room() {
    let dir = TempDir::new("reserve-freed");
    let mut filled = historian(dir.path());
    let batch: Vec<DataMessage> = (0..5_000).map(|i| sample(T0 + i * 1_000)).collect();
    filled.write(&batch).unwrap();
    let now = at(T0 + ms(200 * 86_400_000).as_ms());
    while filled.maintain(now).unwrap().rollups_pending {}
    assert!(filled.reusable_bytes().unwrap() > 0);
    let mut store = ReservedHistorian::new(filled, dir.path(), just_below_the_reserve);
    assert_eq!(store.write(&[sample(T0 + 10_000_000)]), Ok(()));
}

const FULL_FLAG: &str = "disk-is-full";
const PROJECT: &str = "plant:\n  level: { source: sim://sine:0:100:60s, type: float64, unit: m, range: [0, 100] }\n";

fn full_while_flagged(dir: &Path) -> Option<Disk> {
    if dir.join(FULL_FLAG).exists() {
        just_below_the_reserve(dir)
    } else {
        at_the_reserve(dir)
    }
}

struct Run {
    clock: Arc<ManualClock>,
    server: Server,
}

impl Run {
    fn start(dir: &Path, now: i64) -> Run {
        Run::with_area(dir, now, "plant")
    }

    fn with_area(dir: &Path, now: i64, area: &str) -> Run {
        let checked = iron_config::check(&[("config/tags/plant.yaml".to_string(), PROJECT.to_string())].into_iter().collect());
        assert!(checked.report.is_valid(), "{:?}", checked.report.diagnostics);
        let project = checked.project;
        let clock = Arc::new(ManualClock::new(at(now)));
        let journal = AlarmJournal::open(&dir.join("alarms.db"), &project).unwrap();
        let owners = [Ownership { edge: EdgeId::parse("edge").unwrap(), areas: vec![AreaName::parse(area).unwrap()] }];
        let server = Server::new(&project, &owners, ms(60_000), journal, clock.clone());
        server.add_store(Box::new(ReservedHistorian::new(historian(dir), dir, full_while_flagged))).unwrap();
        Run { clock, server }
    }

    fn acquire(&self, ts: i64, value: f64) {
        self.clock.set(at(ts));
        self.server.ingest_own(&[level(ts, value)]).unwrap();
    }

    fn tick(&self, now: i64) {
        self.clock.set(at(now));
        self.server.tick().unwrap();
    }
}

fn trend(dir: &Path, to: i64) -> Vec<Item> {
    historian(dir).raw(&TagPath::parse("plant.level").unwrap(), at(T0), at(to)).unwrap()
}

fn gaps(items: &[Item]) -> Vec<Lost> {
    items.iter().filter_map(|item| if let Item::Gap(lost) = item { Some(*lost) } else { None }).collect()
}

fn lost(from: i64, to: i64) -> Lost {
    Lost { from: at(from), to: at(to) }
}

#[derive(Debug, Clone, Copy)]
enum Stop {
    Clean,
    Killed,
}

fn stopped(run: Run, dir: &TempDir, how: Stop) -> TempDir {
    let left = TempDir::new("disk-full-stopped");
    if matches!(how, Stop::Clean) {
        drop(run);
        assert!(!dir.join("historian.db-wal").exists(), "a clean stop closes the store");
        copy_files(dir.path(), left.path());
    } else {
        copy_files(dir.path(), left.path());
        assert!(left.join("historian.db-wal").exists(), "a kill leaves the write-ahead log");
        drop(run);
    }
    left
}

fn copy_files(from: &Path, to: &Path) {
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
    }
}

fn full_from_one_second_on(dir: &TempDir) -> Run {
    let run = Run::start(dir.path(), T0);
    run.acquire(T0, 5.0);
    std::fs::write(dir.join(FULL_FLAG), "").unwrap();
    for i in 1..=15 {
        run.acquire(T0 + i * 1_000, 19.0 + i as f64);
    }
    run
}

fn the_gap_after_a_restart(how: Stop) -> Vec<Lost> {
    let dir = TempDir::new("disk-full");
    let left = stopped(full_from_one_second_on(&dir), &dir, how);
    std::fs::remove_file(left.join(FULL_FLAG)).unwrap();
    let run = Run::start(left.path(), T0 + 20_000);
    run.acquire(T0 + 20_000, 40.0);
    run.tick(T0 + 21_000);
    assert!(!run.server.history_full());
    drop(run);
    gaps(&trend(left.path(), T0 + 30_000))
}

#[test]
fn req_his_020_a_clean_stop_keeps_the_gap_over_what_a_full_disk_did_not_store() {
    assert_eq!(the_gap_after_a_restart(Stop::Clean), [lost(T0 + 1_000, T0 + 19_999)]);
}

#[test]
fn req_his_020_a_kill_keeps_the_gap_over_what_a_full_disk_did_not_store() {
    assert_eq!(the_gap_after_a_restart(Stop::Killed), [lost(T0 + 1_000, T0 + 19_999)]);
}

#[test]
fn req_his_018_020_a_disk_still_full_after_a_restart_holds_no_value_and_does_not_flap_the_alarm() {
    let dir = TempDir::new("disk-still-full");
    let mut left = stopped(full_from_one_second_on(&dir), &dir, Stop::Clean);
    let entries = |run: &Run| run.server.journal().entries(0, 100).unwrap().len();
    for restart in 1..=3 {
        let start = T0 + restart * 20_000;
        let run = Run::start(left.path(), start);
        run.acquire(start, 40.0);
        run.tick(start + 1_000);
        assert!(run.server.history_full());
        assert_eq!(entries(&run), 1, "the alarm raised before the restart stays raised, once");
        let items = trend(left.path(), start + 5_000);
        assert_eq!(gaps(&items), [lost(T0 + 1_000, start + 5_000)], "history is missing up to the end of the range");
        assert_eq!(items.len(), 2, "one value, then the gap: {items:?}");
        left = stopped(run, &left, Stop::Killed);
    }
    std::fs::remove_file(left.join(FULL_FLAG)).unwrap();
    let run = Run::start(left.path(), T0 + 80_000);
    run.tick(T0 + 80_000);
    drop(run);
    assert_eq!(gaps(&trend(left.path(), T0 + 90_000)), [lost(T0 + 1_000, T0 + 79_999)]);
}

#[test]
fn req_his_019_020_an_older_message_refused_later_moves_the_start_of_the_gap_and_a_restart_keeps_it() {
    let dir = TempDir::new("disk-full-replay");
    let run = Run::start(dir.path(), T0);
    run.acquire(T0, 5.0);
    run.acquire(T0 + 60_000, 6.0);
    std::fs::write(dir.join(FULL_FLAG), "").unwrap();
    run.acquire(T0 + 61_000, 7.0);
    run.server.ingest_own(&[level(T0 + 10_000, 50.0)]).unwrap();
    let left = stopped(run, &dir, Stop::Killed);
    std::fs::remove_file(left.join(FULL_FLAG)).unwrap();
    let run = Run::start(left.path(), T0 + 70_000);
    run.tick(T0 + 70_000);
    drop(run);
    assert_eq!(gaps(&trend(left.path(), T0 + 80_000)), [lost(T0 + 10_000, T0 + 69_999)]);
}

#[test]
fn req_his_020_a_gap_of_an_area_the_project_no_longer_has_is_closed_too() {
    let dir = TempDir::new("disk-full-renamed");
    let left = stopped(full_from_one_second_on(&dir), &dir, Stop::Clean);
    let run = Run::with_area(left.path(), T0 + 20_000, "yard");
    run.tick(T0 + 20_000);
    run.acquire(T0 + 21_000, 1.0);
    std::fs::remove_file(left.join(FULL_FLAG)).unwrap();
    run.tick(T0 + 22_000);
    drop(run);
    assert_eq!(gaps(&trend(left.path(), T0 + 30_000)), [lost(T0 + 1_000, T0 + 21_999)]);
    assert_eq!(historian(left.path()).open_gaps().unwrap(), []);
}
