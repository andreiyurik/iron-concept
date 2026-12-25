mod common;

use common::{alarm, at, forever, gap, in_force, ms, open, open_with, sample, sample_with, At, TempDir, DB, HOUR};
use iron_domain::history::{Bucket, Item, Keep, Lost, Retention, Stored, Width};
use iron_domain::transport::{AlarmTransition, DataMessage};
use iron_domain::{Quality, Value};
use iron_historian::{Error, Limits, Maintained, SqliteHistorian, Storage, SCHEMA_VERSION};
use iron_testkit::repo::vector;
use serde_json::Value as J;

const TAG: &str = "a.x";
const MINUTE: i64 = 60_000;
const DAY_MS: i64 = 86_400_000;

fn quality(j: &J) -> Quality {
    match j.as_str() {
        None | Some("GOOD") => Quality::Good,
        Some("UNCERTAIN") => Quality::Uncertain,
        Some("BAD") => Quality::Bad,
        Some(other) => panic!("unknown quality {other}"),
    }
}

fn load_case(h: &mut SqliteHistorian, case: &J) {
    for s in case["samples"].as_array().unwrap() {
        let value = s["value"].as_f64().map(Value::Number);
        let message =
            sample_with(TAG, s["ts"].as_i64().unwrap(), value, quality(&s["quality"]), s["clock_suspect"].as_bool().unwrap_or(false));
        h.write(&[message]).unwrap();
    }
    for g in case["gaps"].as_array().map_or(&[][..], Vec::as_slice) {
        h.write(&[gap(&["a"], g["from"].as_i64().unwrap(), g["to"].as_i64().unwrap())]).unwrap();
    }
}

fn limit(case: &J) -> i64 {
    case["in_force_for"].as_i64().unwrap_or(HOUR)
}

fn item(j: &J) -> Item {
    if let Some(t) = j["lapsed"].as_i64() {
        return Item::Lapsed(at(t));
    }
    if let Some(g) = j["gap"].as_array() {
        return Item::Gap(Lost { from: at(g[0].as_i64().unwrap()), to: at(g[1].as_i64().unwrap()) });
    }
    Item::Value {
        sample: Stored {
            ts: at(j["ts"].as_i64().unwrap()),
            value: j["value"].as_f64(),
            quality: quality(&j["quality"]),
            clock_suspect: j["clock_suspect"].as_bool().unwrap_or(false),
        },
        carried: j["carried"].as_bool().unwrap_or(false),
    }
}

fn close(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (Some(x), Some(y)) => (x - y).abs() <= 1e-6,
        (None, None) => true,
        _ => false,
    }
}

fn same(got: &Bucket, want: &J) -> bool {
    got.start.epoch_ms() == want["start"].as_i64().unwrap()
        && got.covered.as_ms() == want["covered"].as_i64().unwrap()
        && got.count == want["count"].as_u64().unwrap()
        && got.quality == quality(&want["quality"])
        && close(got.avg, want["avg"].as_f64())
        && close(got.min, want["min"].as_f64())
        && close(got.max, want["max"].as_f64())
        && close(got.last, want["last"].as_f64())
}

fn values(items: &[Item]) -> Vec<(i64, Option<f64>)> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Value { sample, .. } => Some((sample.ts.epoch_ms(), sample.value)),
            Item::Gap(_) | Item::Lapsed(_) => None,
        })
        .collect()
}

#[test]
fn req_his_001_003_005_006_009_010_the_sqlite_engine_passes_the_raw_vectors() {
    for case in vector("historian.yaml")["raw"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let dir = TempDir::new("raw-vectors");
        let mut h = open_with(&dir, forever(), limit(case));
        load_case(&mut h, case);
        let q = &case["query"];
        let got = h.raw_at(TAG, q["from"].as_i64().unwrap(), q["to"].as_i64().unwrap()).unwrap();
        let want: Vec<Item> = case["expect"].as_array().unwrap().iter().map(item).collect();
        assert_eq!(got, want, "{name}");
    }
}

#[test]
fn req_his_001_004_011_012_the_sqlite_engine_passes_the_aggregate_vectors_both_stored_and_stale() {
    for case in vector("historian.yaml")["aggregates"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let q = &case["query"];
        let width = Width::parse(q["width"].as_str().unwrap()).unwrap();
        let (from, to) = (q["from"].as_i64().unwrap(), q["to"].as_i64().unwrap());
        let want = case["expect"].as_array().unwrap();

        let dir = TempDir::new("aggregate-vectors");
        let mut h = open_with(&dir, forever(), limit(case));
        load_case(&mut h, case);
        h.maintain_at(width.ceil(at(to)).epoch_ms()).unwrap();
        let stored = h.rollups_at(TAG, width, from, to).unwrap();
        assert_eq!(stored.len(), want.len(), "{name}: {stored:?}");
        assert!(stored.iter().zip(want).all(|(g, w)| same(g, w)), "{name}: {stored:?}");

        let dir = TempDir::new("aggregate-vectors-stale");
        let mut h = open_with(&dir, forever(), limit(case));
        h.write(&[sample(TAG, -DAY_MS, 0.0)]).unwrap();
        h.maintain_at(width.ceil(at(to)).epoch_ms()).unwrap();
        load_case(&mut h, case);
        let fresh = h.rollups_at(TAG, width, from, to).unwrap();
        assert_eq!(fresh.len(), want.len(), "{name} (stale): {fresh:?}");
        assert!(fresh.iter().zip(want).all(|(g, w)| same(g, w)), "{name} (stale): {fresh:?}");
    }
}

#[test]
fn req_his_005_a_replayed_duplicate_changes_nothing_and_invalidates_nothing() {
    let dir = TempDir::new("dedup");
    let mut h = open(&dir, forever());
    let first = h.write(&[sample(TAG, 0, 1.0), sample(TAG, 30_000, 3.0), gap(&["a", "b"], 70_000, 80_000)]).unwrap();
    assert_eq!((first.accepted, first.stored, first.duplicates), (3, 3, 0));
    h.maintain_at(2 * MINUTE).unwrap();
    let before = h.rollups_at(TAG, Width::OneMinute, 0, 2 * MINUTE).unwrap();

    let replay = h.write(&[sample(TAG, 0, 9.0), sample(TAG, 30_000, 9.0), gap(&["b", "a", "a"], 70_000, 80_000)]).unwrap();
    assert_eq!((replay.accepted, replay.stored, replay.duplicates), (3, 0, 3));
    assert_eq!(values(&h.raw_at(TAG, 0, MINUTE).unwrap()), vec![(0, Some(1.0)), (30_000, Some(3.0))]);
    assert_eq!(h.rollups_at(TAG, Width::OneMinute, 0, 2 * MINUTE).unwrap(), before);
    assert_eq!(h.maintain_at(2 * MINUTE).unwrap().buckets_computed, 0);
}

#[test]
fn req_his_001_trn_004_any_interleaving_across_tags_and_any_lateness_is_accepted() {
    let dir = TempDir::new("interleave");
    let mut h = open(&dir, forever());
    h.write(&[sample("a.y", 500, 5.0), sample(TAG, 300, 3.0)]).unwrap();
    h.write(&[sample(TAG, 100, 1.0), sample("a.y", 100, 1.0), sample(TAG, 200, 2.0)]).unwrap();
    assert_eq!(values(&h.raw_at(TAG, 0, 1000).unwrap()), vec![(100, Some(1.0)), (200, Some(2.0)), (300, Some(3.0))]);
    assert_eq!(values(&h.raw_at("a.y", 0, 1000).unwrap()), vec![(100, Some(1.0)), (500, Some(5.0))]);
}

#[test]
fn req_his_006_booleans_are_stored_as_numbers_and_non_finite_numbers_as_bad() {
    let dir = TempDir::new("values");
    let mut h = open(&dir, forever());
    h.write(&[
        sample_with(TAG, 0, Some(Value::Bool(true)), Quality::Good, false),
        sample_with(TAG, 1, Some(Value::Bool(false)), Quality::Good, false),
        sample_with(TAG, 2, Some(Value::Number(f64::NAN)), Quality::Good, false),
        sample_with(TAG, 3, Some(Value::Number(f64::INFINITY)), Quality::Uncertain, false),
    ])
    .unwrap();
    let got: Vec<(Option<f64>, Quality)> = h
        .raw_at(TAG, 0, 4)
        .unwrap()
        .into_iter()
        .map(|i| match i {
            Item::Value { sample, .. } => (sample.value, sample.quality),
            other => panic!("not a value: {other:?}"),
        })
        .collect();
    assert_eq!(got, vec![(Some(1.0), Quality::Good), (Some(0.0), Quality::Good), (None, Quality::Bad), (None, Quality::Bad)]);
}

#[test]
fn req_his_012_late_data_makes_stored_buckets_stale_until_maintenance_recomputes_them() {
    let dir = TempDir::new("late");
    let mut h = open(&dir, forever());
    h.write(&[sample(TAG, 0, 1.0)]).unwrap();
    h.maintain_at(3 * MINUTE).unwrap();
    let avg = |h: &SqliteHistorian| -> Vec<Option<f64>> {
        h.rollups_at(TAG, Width::OneMinute, 0, 3 * MINUTE).unwrap().iter().map(|b| b.avg).collect()
    };
    assert_eq!(avg(&h), vec![Some(1.0), Some(1.0), Some(1.0)]);

    h.write(&[sample(TAG, 30_000, 3.0)]).unwrap();
    assert_eq!(avg(&h), vec![Some(2.0), Some(3.0), Some(3.0)]);
    assert_eq!(h.maintain_at(3 * MINUTE).unwrap().buckets_computed, 3);
    assert_eq!(avg(&h), vec![Some(2.0), Some(3.0), Some(3.0)]);

    h.write(&[gap(&["a"], 70_000, 80_000)]).unwrap();
    let after_gap = h.rollups_at(TAG, Width::OneMinute, 0, 3 * MINUTE).unwrap();
    assert_eq!(after_gap.iter().map(|b| b.quality).collect::<Vec<_>>(), vec![Quality::Good, Quality::Bad]);
    assert_eq!(after_gap[1].covered.as_ms(), 10_000);
    h.maintain_at(3 * MINUTE).unwrap();
    assert_eq!(h.rollups_at(TAG, Width::OneMinute, 0, 3 * MINUTE).unwrap(), after_gap);
}

#[test]
fn req_his_011_buckets_exist_once_closed_and_only_from_the_first_sample() {
    let dir = TempDir::new("closed");
    let mut h = open(&dir, forever());
    h.write(&[sample(TAG, 2 * MINUTE + 5, 4.0)]).unwrap();
    assert!(h.rollups_at(TAG, Width::OneMinute, 0, 10 * MINUTE).unwrap().is_empty());
    h.maintain_at(4 * MINUTE + 59_999).unwrap();
    let starts: Vec<i64> = h.rollups_at(TAG, Width::OneMinute, 0, 10 * MINUTE).unwrap().iter().map(|b| b.start.epoch_ms()).collect();
    assert_eq!(starts, vec![2 * MINUTE, 3 * MINUTE]);
    assert!(h.rollups_at(TAG, Width::OneHour, 0, 10 * MINUTE).unwrap().is_empty());
    h.maintain_at(5 * MINUTE).unwrap();
    assert_eq!(h.rollups_at(TAG, Width::FiveMinutes, 0, 10 * MINUTE).unwrap().len(), 1);
    assert_eq!(h.rollups_at(TAG, Width::OneMinute, 3 * MINUTE + 1, 10 * MINUTE).unwrap().len(), 2);
}

fn retention(raw: i64) -> Retention {
    Retention { raw: Keep::For(ms(raw)), aggregates_1m: Keep::For(ms(2 * DAY_MS)), alarms: Keep::For(ms(3 * DAY_MS)), ..forever() }
}

#[test]
fn req_his_015_retention_deletes_exactly_what_the_policy_says() {
    let dir = TempDir::new("retention");
    let mut h = open(&dir, retention(DAY_MS));
    let now = 10 * DAY_MS;
    let horizon = now - DAY_MS;
    h.write(&[
        sample("a.kept", horizon - 3000, 1.0),
        sample("a.kept", horizon - 2000, 2.0),
        sample("a.kept", horizon + 1000, 3.0),
        sample("b.hidden", horizon - 3000, 1.0),
        sample("b.hidden", horizon + 5000, 2.0),
        gap(&["b"], horizon - 2000, horizon - 1000),
        sample("c.edge", horizon, 7.0),
        sample("c.edge", horizon - 1, 6.0),
        gap(&["c"], horizon - 500, horizon + 500),
        alarm("a.kept", now - 3 * DAY_MS - 1, AlarmTransition::Active),
        alarm("a.kept", now - 3 * DAY_MS, AlarmTransition::Rtn),
    ])
    .unwrap();
    let done = h.maintain_at(now).unwrap();
    assert_eq!(done.samples_deleted, 3);
    assert_eq!(done.gaps_deleted, 1);
    assert_eq!(done.alarm_events_deleted, 1);

    assert_eq!(values(&h.raw_at("a.kept", i64::MIN, i64::MAX).unwrap()), vec![(horizon - 2000, Some(2.0)), (horizon + 1000, Some(3.0))]);
    assert_eq!(values(&h.raw_at("a.kept", horizon, horizon + 1).unwrap()), vec![(horizon, Some(2.0))]);
    assert_eq!(values(&h.raw_at("b.hidden", i64::MIN, i64::MAX).unwrap()), vec![(horizon + 5000, Some(2.0))]);
    assert_eq!(values(&h.raw_at("c.edge", i64::MIN, i64::MAX).unwrap()), vec![(horizon, Some(7.0))]);
    assert!(h.raw_at("c.edge", i64::MIN, i64::MAX).unwrap().contains(&Item::Gap(Lost { from: at(horizon - 500), to: at(horizon + 500) })));
    assert_eq!(h.alarm_events_at(i64::MIN, i64::MAX).unwrap().len(), 1);
}

#[test]
fn req_his_015_rollups_are_deleted_by_their_own_width_retention() {
    let dir = TempDir::new("rollup-retention");
    let mut h = open(&dir, Retention { raw: Keep::For(ms(DAY_MS)), aggregates_1m: Keep::For(ms(2 * MINUTE)), ..forever() });
    h.write(&[sample(TAG, 0, 1.0)]).unwrap();
    h.maintain_at(10 * MINUTE).unwrap();
    assert_eq!(h.rollups_at(TAG, Width::OneMinute, 0, 10 * MINUTE).unwrap().first().map(|b| b.start.epoch_ms()), Some(8 * MINUTE));
    assert_eq!(h.rollups_at(TAG, Width::FiveMinutes, 0, 10 * MINUTE).unwrap().len(), 2);
    assert_eq!(values(&h.raw_at(TAG, 0, 1).unwrap()), vec![(0, Some(1.0))]);
}

#[test]
fn req_his_015_forever_deletes_nothing() {
    let dir = TempDir::new("forever");
    let mut h = open(&dir, forever());
    h.write(&[sample(TAG, 0, 1.0), sample(TAG, 1, 2.0), gap(&["a"], 2, 3), alarm(TAG, 0, AlarmTransition::Active)]).unwrap();
    let done = h.maintain_at(1000 * DAY_MS).unwrap();
    assert_eq!((done.samples_deleted, done.gaps_deleted, done.buckets_deleted, done.alarm_events_deleted), (0, 0, 0, 0));
    assert_eq!(h.raw_at(TAG, 0, 10).unwrap().len(), 3);
}

#[test]
fn req_his_016_a_sample_older_than_the_raw_horizon_is_accepted_and_discarded() {
    let dir = TempDir::new("horizon");
    let mut h = open(&dir, retention(DAY_MS));
    let now = 10 * DAY_MS;
    let horizon = now - DAY_MS;
    h.write(&[sample(TAG, horizon - 2 * MINUTE, 1.0), sample(TAG, horizon + MINUTE, 2.0)]).unwrap();
    h.maintain_at(now).unwrap();
    let before = h.rollups_at(TAG, Width::OneMinute, horizon - 2 * MINUTE, horizon + 2 * MINUTE).unwrap();

    let late = h.write(&[sample(TAG, horizon - MINUTE, 9.0), sample(TAG, horizon + 30_000, 5.0)]).unwrap();
    assert_eq!((late.accepted, late.stored, late.discarded), (2, 1, 1));
    assert!(!values(&h.raw_at(TAG, i64::MIN, i64::MAX).unwrap()).contains(&(horizon - MINUTE, Some(9.0))));
    let after = h.rollups_at(TAG, Width::OneMinute, horizon - 2 * MINUTE, horizon + 2 * MINUTE).unwrap();
    assert_eq!(after[..2], before[..2]);
    assert_eq!(after[2].avg, Some(3.0));
    assert_eq!(after[3], before[3]);
}

#[test]
fn req_his_007_accepted_writes_survive_the_process_dropping_the_database() {
    let dir = TempDir::new("reopen");
    {
        let mut h = open(&dir, forever());
        h.write(&[sample(TAG, 0, 1.0), gap(&["a"], 5, 6), alarm(TAG, 7, AlarmTransition::Active)]).unwrap();
        h.write(&[sample(TAG, 10, 2.0)]).unwrap();
    }
    let mut h = open(&dir, forever());
    assert_eq!(h.raw_at(TAG, 0, 20).unwrap().len(), 3);
    assert_eq!(h.alarm_events_at(0, 20).unwrap().len(), 1);
    assert_eq!(h.write(&[sample(TAG, 10, 2.0)]).unwrap().duplicates, 1);

    let check = rusqlite::Connection::open(dir.join(DB)).unwrap();
    let mode: String = check.pragma_query_value(None, "journal_mode", |r| r.get(0)).unwrap();
    assert_eq!(mode, "wal");
}

#[test]
fn req_his_007_a_failed_batch_stores_nothing_of_itself() {
    let dir = TempDir::new("atomic");
    let mut h = open(&dir, forever());
    let saboteur = rusqlite::Connection::open(dir.join(DB)).unwrap();
    saboteur
        .execute_batch("CREATE TRIGGER refuse BEFORE INSERT ON samples WHEN NEW.ts = 666 BEGIN SELECT RAISE(ABORT, 'refused'); END;")
        .unwrap();
    let failed = h.write(&[sample("z.new", 1, 1.0), gap(&["z"], 2, 3), sample(TAG, 666, 1.0)]);
    assert!(matches!(failed, Err(Error::Database(_))), "{failed:?}");
    assert!(h.raw_at("z.new", 0, 10).unwrap().is_empty());

    saboteur.execute_batch("DROP TRIGGER refuse;").unwrap();
    let again = h.write(&[sample("z.new", 1, 1.0), gap(&["z"], 2, 3)]).unwrap();
    assert_eq!(again.stored, 2);
    assert_eq!(values(&h.raw_at("z.new", 0, 10).unwrap()), vec![(1, Some(1.0))]);
}

#[test]
fn req_his_008_a_newer_schema_is_refused_and_left_untouched() {
    let dir = TempDir::new("schema");
    {
        let newer = rusqlite::Connection::open(dir.join(DB)).unwrap();
        newer.pragma_update(None, "user_version", SCHEMA_VERSION + 1).unwrap();
    }
    let refused = SqliteHistorian::open(&dir.join(DB), forever(), in_force(HOUR));
    assert_eq!(refused.err(), Some(Error::Open(iron_sqlite::Error::Newer { found: SCHEMA_VERSION + 1, known: SCHEMA_VERSION })));
    let check = rusqlite::Connection::open(dir.join(DB)).unwrap();
    let mode: String = check.pragma_query_value(None, "journal_mode", |r| r.get(0)).unwrap();
    assert_eq!(mode, "delete");
    assert!(!dir.join("historian.db-wal").exists());
}

#[test]
fn req_trn_003_alarm_events_are_stored_once_per_identity() {
    let dir = TempDir::new("alarms");
    let mut h = open(&dir, forever());
    let w = h
        .write(&[alarm(TAG, 5, AlarmTransition::Active), alarm(TAG, 5, AlarmTransition::Active), alarm(TAG, 5, AlarmTransition::Rtn)])
        .unwrap();
    assert_eq!((w.stored, w.duplicates), (2, 1));
    let got: Vec<AlarmTransition> = h.alarm_events_at(0, 10).unwrap().iter().map(|e| e.transition).collect();
    assert_eq!(got, vec![AlarmTransition::Active, AlarmTransition::Rtn]);
}

#[test]
fn req_his_007_ingest_survives_maintenance_from_another_connection() {
    let dir = TempDir::new("concurrent");
    let mut writer = open(&dir, forever());
    writer.write(&[sample(TAG, 0, 0.0)]).unwrap();
    let path = dir.join(DB);
    let maintainer = std::thread::spawn(move || {
        let mut other = SqliteHistorian::open(&path, forever(), in_force(HOUR)).unwrap();
        for round in 0..200 {
            other.maintain_at(round * MINUTE).unwrap();
            other.rollups_at(TAG, Width::OneMinute, 0, 300 * MINUTE).unwrap();
        }
    });
    for i in 1..400 {
        writer.write(&[sample(TAG, i * 1000, 1.0), sample("a.y", i * 1000, 2.0)]).unwrap();
        writer.raw_at(TAG, 0, i * 1000).unwrap();
    }
    maintainer.join().unwrap();
    assert_eq!(values(&writer.raw_at(TAG, 0, 400_000).unwrap()).len(), 400);
}

#[test]
fn req_his_011_a_first_sample_in_the_future_never_leaves_holes() {
    let dir = TempDir::new("future");
    let mut h = open_with(&dir, forever(), 2 * MINUTE);
    let now = 100 * MINUTE;
    h.write(&[sample(TAG, now + 50 * MINUTE, 9.0)]).unwrap();
    h.maintain_at(now).unwrap();
    for m in 0..120 {
        h.write(&[sample(TAG, now + m * MINUTE, 1.0)]).unwrap();
        h.maintain_at(now + m * MINUTE + 1).unwrap();
    }
    h.maintain_at(now + 120 * MINUTE).unwrap();
    let got = h.rollups_at(TAG, Width::OneMinute, now, now + 120 * MINUTE).unwrap();
    assert_eq!(got.len(), 120);
    assert!(got.iter().all(|b| b.covered.as_ms() == MINUTE), "{got:?}");
}

#[test]
fn req_his_011_a_late_gap_creates_no_bucket_before_the_first_sample() {
    let dir = TempDir::new("gap-before-first");
    let mut h = open(&dir, forever());
    h.write(&[sample(TAG, 10 * MINUTE, 1.0)]).unwrap();
    h.maintain_at(20 * MINUTE).unwrap();
    h.write(&[gap(&["a"], 0, MINUTE)]).unwrap();
    let first = |h: &SqliteHistorian| h.rollups_at(TAG, Width::OneMinute, 0, 20 * MINUTE).unwrap().first().map(|b| b.start.epoch_ms());
    assert_eq!(first(&h), Some(10 * MINUTE));
    h.maintain_at(20 * MINUTE).unwrap();
    assert_eq!(first(&h), Some(10 * MINUTE));
}

#[test]
fn req_his_011_empty_spans_are_skipped_and_maintenance_is_bounded_and_resumable() {
    let dir = TempDir::new("bounded");
    let mut h = open_with(&dir, forever(), 2 * MINUTE);
    h.set_limits(Limits { buckets_per_run: 3, window_buckets: 2, delete_batch: 2 });
    let now = 30 * DAY_MS;
    h.write(&[sample(TAG, 0, 1.0)]).unwrap();
    for m in 0..10 {
        h.write(&[sample(TAG, now - 10 * MINUTE + m * MINUTE, 2.0)]).unwrap();
    }
    let mut runs = 0;
    loop {
        runs += 1;
        assert!(runs < 100, "maintenance never caught up");
        if !h.maintain_at(now).unwrap().rollups_pending {
            break;
        }
    }
    let got = h.rollups_at(TAG, Width::OneMinute, 0, now).unwrap();
    let want: Vec<i64> = [0, MINUTE].into_iter().chain((0..10).map(|m| now - 10 * MINUTE + m * MINUTE)).collect();
    assert_eq!(got.iter().map(|b| b.start.epoch_ms()).collect::<Vec<_>>(), want);
    assert_eq!(h.rollups_at(TAG, Width::OneDay, 0, now).unwrap().len(), 2);
}

#[test]
fn req_his_007_durability_settings_are_in_effect() {
    let dir = TempDir::new("durability");
    let h = open(&dir, forever());
    assert_eq!(h.durability().unwrap(), ("wal".to_string(), 2));
}

#[test]
fn req_his_016_the_horizon_boundary_and_final_buckets() {
    let dir = TempDir::new("boundary");
    let mut h = open(&dir, retention(DAY_MS));
    let now = 10 * DAY_MS + 30_000;
    let horizon = now - DAY_MS;
    h.write(&[sample(TAG, horizon - 40_000, 1.0)]).unwrap();
    h.maintain_at(now).unwrap();
    let w = h.write(&[sample(TAG, horizon, 2.0), sample(TAG, horizon - 1, 3.0)]).unwrap();
    assert_eq!((w.stored, w.discarded), (1, 1));
    let straddling = Width::OneMinute.floor(at(horizon)).epoch_ms();
    let before = h.rollups_at(TAG, Width::OneMinute, straddling, straddling + 1).unwrap();
    assert_eq!(before[0].quality, Quality::Good);
    h.write(&[gap(&["a"], horizon + 10_000, horizon + 20_000)]).unwrap();
    h.maintain_at(now).unwrap();
    assert_eq!(h.rollups_at(TAG, Width::OneMinute, straddling, straddling + 1).unwrap(), before);
    assert!(h.rollups_at(TAG, Width::OneMinute, straddling + MINUTE, straddling + 2 * MINUTE).unwrap().is_empty());
}

#[test]
fn req_his_015_the_rollup_retention_boundary_is_the_bucket_end() {
    let dir = TempDir::new("rollup-boundary");
    let mut h = open(&dir, Retention { aggregates_1m: Keep::For(ms(2 * MINUTE)), ..forever() });
    h.write(&[sample(TAG, 0, 1.0)]).unwrap();
    h.maintain_at(10 * MINUTE).unwrap();
    h.maintain_at(10 * MINUTE + 1).unwrap();
    let starts: Vec<i64> = h.rollups_at(TAG, Width::OneMinute, 0, 10 * MINUTE).unwrap().iter().map(|b| b.start.epoch_ms()).collect();
    assert_eq!(starts, vec![8 * MINUTE, 9 * MINUTE]);
}

#[test]
fn req_his_015_016_gaps_and_alarm_events_past_retention_are_discarded_on_replay() {
    let dir = TempDir::new("replay-after-retention");
    let mut h = open(&dir, retention(DAY_MS));
    let now = 10 * DAY_MS;
    let old_gap = gap(&["a"], now - 2 * DAY_MS, now - 2 * DAY_MS + 5);
    let old_alarm = alarm(TAG, now - 4 * DAY_MS, AlarmTransition::Active);
    h.write(&[sample(TAG, now - 2 * DAY_MS - 1, 1.0), old_gap.clone(), old_alarm.clone()]).unwrap();
    let done = h.maintain_at(now).unwrap();
    assert_eq!((done.gaps_deleted, done.alarm_events_deleted), (1, 1));
    let replay = h.write(&[old_gap, old_alarm]).unwrap();
    assert_eq!((replay.accepted, replay.stored, replay.discarded), (2, 0, 2));
    assert!(h.raw_at(TAG, 0, now).unwrap().iter().all(|i| !matches!(i, Item::Gap(_))));
    assert!(h.alarm_events_at(i64::MIN, i64::MAX).unwrap().is_empty());
}

#[test]
fn req_his_009_015_retention_drops_a_lapsed_sample_at_the_horizon() {
    let dir = TempDir::new("lapsed-keep");
    let mut h = open_with(&dir, retention(DAY_MS), 2 * MINUTE);
    let now = 10 * DAY_MS;
    let horizon = now - DAY_MS;
    h.write(&[sample(TAG, horizon - 3 * MINUTE, 1.0), sample("a.y", horizon - MINUTE, 2.0)]).unwrap();
    h.maintain_at(now).unwrap();
    assert!(h.raw_at(TAG, i64::MIN, i64::MAX).unwrap().is_empty());
    assert_eq!(values(&h.raw_at("a.y", horizon, horizon + 1).unwrap()), vec![(horizon, Some(2.0))]);
}

#[test]
fn req_his_012_020_an_open_gap_corrects_stored_buckets_and_the_closed_one_replaces_it() {
    let dir = TempDir::new("open-gap");
    let mut h = open(&dir, forever());
    h.write(&[sample(TAG, 0, 5.0)]).unwrap();
    h.maintain_at(5 * MINUTE).unwrap();
    let covered = |h: &SqliteHistorian| -> Vec<(i64, i64)> {
        let buckets = h.rollups_at(TAG, Width::OneMinute, 0, 5 * MINUTE).unwrap();
        buckets.iter().map(|b| (b.start.epoch_ms(), b.covered.as_ms())).collect()
    };
    assert_eq!(covered(&h).len(), 5);
    let still_open = i64::MAX;
    h.write(&[gap(&["a"], 2 * MINUTE, still_open)]).unwrap();
    h.write(&[gap(&["a"], MINUTE, still_open)]).unwrap();
    assert_eq!(covered(&h), [(0, MINUTE)]);
    h.maintain_at(5 * MINUTE).unwrap();
    assert_eq!(covered(&h), [(0, MINUTE)]);
    let open_gaps = h.open_gaps().unwrap();
    assert_eq!(open_gaps.into_iter().map(DataMessage::Gap).collect::<Vec<_>>(), [gap(&["a"], MINUTE, still_open)]);
    h.write(&[gap(&["a"], MINUTE, 3 * MINUTE), sample(TAG, 4 * MINUTE, 6.0)]).unwrap();
    assert_eq!(h.open_gaps().unwrap(), []);
    assert_eq!(covered(&h), [(0, MINUTE), (4 * MINUTE, MINUTE)]);
}

fn commits_in_the_log(dir: &TempDir) -> usize {
    let log = std::fs::read(dir.join(&format!("{DB}-wal"))).unwrap();
    let page = u32::from_be_bytes(log[8..12].try_into().unwrap()) as usize;
    let salt = &log[16..24];
    log[32..].chunks_exact(24 + page).filter(|frame| &frame[8..16] == salt && frame[4..8] != [0; 4]).count()
}

fn many_tags(dir: &TempDir, retention: Retention) -> (SqliteHistorian, rusqlite::Connection) {
    let mut h = open(dir, retention);
    h.write(&[sample(TAG, 0, 1.0)]).unwrap();
    let reader = rusqlite::Connection::open(dir.join(DB)).unwrap();
    reader.execute_batch("BEGIN; SELECT count(*) FROM tags;").unwrap();
    let batch: Vec<DataMessage> = (0..MANY).flat_map(|i| [0, MINUTE].map(|ts| sample(&format!("a.t{i}"), ts, 1.0))).collect();
    h.write(&batch).unwrap();
    (h, reader)
}

const MANY: usize = 600;

fn writes_during_maintenance(dir: &TempDir, mut h: SqliteHistorian, now: i64) -> (Maintained, usize) {
    let mut writer = open(dir, forever());
    let maintaining = std::thread::spawn(move || h.maintain_at(now).unwrap());
    let mut written = 0;
    for n in 0.. {
        writer.write(&[sample(TAG, now + n, 1.0)]).unwrap();
        if maintaining.is_finished() {
            break;
        }
        written += 1;
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    (maintaining.join().unwrap(), written)
}

#[test]
fn req_his_021_averages_of_many_tags_share_their_transactions() {
    let dir = TempDir::new("shared-averages");
    let (mut h, _reader) = many_tags(&dir, forever());
    let before = commits_in_the_log(&dir);
    assert!(h.maintain_at(2 * MINUTE).unwrap().buckets_computed >= 2 * MANY);
    let commits = commits_in_the_log(&dir) - before;
    assert!((1..=MANY / 4).contains(&commits), "{commits} commits for {MANY} tags");
}

#[test]
fn req_his_021_deletions_of_many_tags_share_their_transactions() {
    let dir = TempDir::new("shared-deletions");
    let (mut h, _reader) = many_tags(&dir, retention(DAY_MS));
    h.maintain_at(2 * MINUTE).unwrap();
    let before = commits_in_the_log(&dir);
    assert_eq!(h.maintain_at(3 * DAY_MS).unwrap().samples_deleted, 2 * MANY + 1);
    let commits = commits_in_the_log(&dir) - before;
    assert!((1..=MANY / 2).contains(&commits), "{commits} commits for {MANY} tags");
}

#[test]
fn req_his_021_a_writer_gets_in_while_maintenance_is_under_way() {
    let dir = TempDir::new("writer-gets-in");
    let (h, reader) = many_tags(&dir, forever());
    drop(reader);
    let (_, written_meanwhile) = writes_during_maintenance(&dir, h, 2 * DAY_MS);
    assert!(written_meanwhile >= 5, "{written_meanwhile} writes got in");
}

#[test]
fn req_his_021_a_large_deletion_leaves_the_lock_free_between_its_batches() {
    let dir = TempDir::new("large-deletion");
    let mut h = open(&dir, Retention { alarms: Keep::For(ms(DAY_MS)), ..forever() });
    h.set_limits(Limits { delete_batch: 1, ..Limits::default() });
    let events: Vec<DataMessage> = (0..20).map(|ts| alarm(TAG, ts, AlarmTransition::Active)).collect();
    h.write(&events).unwrap();
    let (done, written_meanwhile) = writes_during_maintenance(&dir, h, 3 * DAY_MS);
    assert_eq!(done.alarm_events_deleted, 20);
    assert!(written_meanwhile >= 10, "{written_meanwhile} writes got in");
}
