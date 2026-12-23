mod common;

use common::TempDir;
use iron_domain::path::{AreaName, EdgeId, TagPath};
use iron_domain::time::Timestamp;
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage, GapMarker, SampleMessage};
use iron_domain::{Quality, Value};
use iron_edge::buffer::Changes;
use iron_edge::store::{join_areas, quarantine_path, split_areas, Batch, Store, StoreError, SCHEMA_VERSION};

fn sample(tag: &str, value: Option<Value>, quality: Quality, ts: i64, clock_suspect: bool) -> DataMessage {
    DataMessage::Sample(SampleMessage { tag: TagPath::parse(tag).unwrap(), value, quality, ts: at(ts), clock_suspect })
}

fn at(ms: i64) -> Timestamp {
    Timestamp::from_epoch_ms(ms)
}

fn area_names(areas: &[&str]) -> Vec<AreaName> {
    areas.iter().map(|a| AreaName::parse(a).unwrap()).collect()
}

fn gap(areas: &[&str], from: i64, to: i64, alarm_events_lost: bool) -> GapMarker {
    GapMarker { edge: EdgeId::parse("edge_01").unwrap(), areas: area_names(areas), from: at(from), to: at(to), alarm_events_lost }
}

fn batch(puts: Vec<(u64, DataMessage)>, removes: &[u64], pending_gap: Option<GapMarker>, covered_until: i64, clean: bool) -> Batch {
    Batch {
        changes: Changes { puts: puts.into_iter().collect(), removes: removes.iter().copied().collect() },
        pending_gap,
        covered_until: at(covered_until),
        clean,
    }
}

#[test]
fn req_edg_029_the_store_keeps_every_field_of_every_message_kind_and_the_pending_gap() {
    let dir = TempDir::new("store-fields");
    let path = dir.join("buffer.db");
    let messages = vec![
        (3, sample("zone.a", Some(Value::Number(-0.125)), Quality::Uncertain, 10, true)),
        (4, sample("zone.b", Some(Value::Bool(true)), Quality::Good, 11, false)),
        (5, sample("zone.c", None, Quality::Bad, 12, false)),
        (
            6,
            DataMessage::Alarm(AlarmEvent {
                tag: TagPath::parse("zone.a").unwrap(),
                alarm: "high".into(),
                transition: AlarmTransition::Rtn,
                ts: at(13),
            }),
        ),
        (7, DataMessage::Gap(gap(&["zone", "yard"], 1, 9, true))),
        (8, sample("zone.d", Some(Value::Bool(false)), Quality::Good, 14, false)),
        (9, sample("zone.e", Some(Value::Number(f64::MAX)), Quality::Good, 15, false)),
        (10, sample("zone.f", Some(Value::Number(1.0)), Quality::Good, 16, false)),
    ];
    let mut store = Store::open(&path, at(0)).unwrap().store;
    store.write(&batch(messages.clone(), &[], Some(gap(&["zone"], 20, 30, false)), 100, false)).unwrap();
    store.write(&batch(Vec::new(), &[10], Some(gap(&["zone"], 20, 40, false)), 200, true)).unwrap();
    drop(store);
    let recovered = Store::open(&path, at(0)).unwrap().recovered;
    let want: Vec<(u64, DataMessage)> = messages.into_iter().filter(|(id, _)| *id != 10).collect();
    assert_eq!(recovered.image.entries, want);
    assert_eq!(recovered.image.pending_gap, Some(gap(&["zone"], 20, 40, false)));
    assert_eq!((recovered.covered_until, recovered.clean), (Some(at(200)), true));
}

#[test]
fn req_edg_029_a_number_is_stored_bit_for_bit() {
    let dir = TempDir::new("store-bits");
    let path = dir.join("buffer.db");
    let values = [0.1 + 0.2, -0.0, f64::MIN_POSITIVE, f64::NAN, f64::INFINITY];
    let puts: Vec<(u64, DataMessage)> = values
        .iter()
        .enumerate()
        .map(|(i, v)| (i as u64, sample("zone.a", Some(Value::Number(*v)), Quality::Good, i as i64, false)))
        .collect();
    let mut store = Store::open(&path, at(0)).unwrap().store;
    store.write(&batch(puts, &[], None, 1, false)).unwrap();
    drop(store);
    let recovered = Store::open(&path, at(0)).unwrap().recovered;
    let bits: Vec<u64> = recovered
        .image
        .entries
        .iter()
        .map(|(_, m)| match m {
            DataMessage::Sample(SampleMessage { value: Some(Value::Number(n)), .. }) => n.to_bits(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(bits, values.iter().map(|v| v.to_bits()).collect::<Vec<_>>());
}

#[test]
fn req_edg_033_a_store_with_a_newer_schema_is_quarantined_not_written() {
    let dir = TempDir::new("store-newer");
    let path = dir.join("buffer.db");
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1).unwrap();
    drop(conn);
    let before = std::fs::read(&path).unwrap();
    let opened = Store::open(&path, at(42)).unwrap();
    assert_eq!(opened.quarantined, Some(quarantine_path(&path, at(42))));
    assert_eq!(std::fs::read(quarantine_path(&path, at(42))).unwrap(), before);
    assert_eq!(opened.recovered.covered_until, None, "the new store starts empty");
    assert!(opened.recovered.image.entries.is_empty());
}

#[test]
fn req_edg_030_a_failed_commit_is_merged_into_the_next_one() {
    let older = Changes {
        puts: [(1, sample("zone.a", None, Quality::Bad, 1, false)), (2, sample("zone.a", None, Quality::Bad, 2, false))].into(),
        removes: [0].into(),
    };
    let mut newer = Changes { puts: [(3, sample("zone.a", None, Quality::Bad, 3, false))].into(), removes: [2].into() };
    newer.absorb_older(older);
    assert_eq!(newer.puts.keys().copied().collect::<Vec<_>>(), [1, 3]);
    assert_eq!(
        newer.removes.iter().copied().collect::<Vec<_>>(),
        [0],
        "a message put and removed before any commit never reaches the disk"
    );
}

#[test]
fn req_edg_032_opening_a_store_records_an_unclean_run_before_anything_else_is_written() {
    let dir = TempDir::new("store-clean");
    let path = dir.join("buffer.db");
    let mut store = Store::open(&path, at(0)).unwrap().store;
    store.write(&batch(Vec::new(), &[], None, 100, true)).unwrap();
    drop(store);
    let opened = Store::open(&path, at(0)).unwrap();
    assert!(opened.recovered.clean, "the previous run stopped cleanly");
    drop(opened);
    let opened = Store::open(&path, at(0)).unwrap();
    assert!(!opened.recovered.clean, "a run that wrote nothing after opening did not stop cleanly");
}

#[test]
fn req_edg_029_gap_areas_round_trip_whatever_they_contain() {
    for areas in [area_names(&[]), area_names(&["zone"]), area_names(&["a:b", "3:x", "line\nbreak", "é"])] {
        assert_eq!(split_areas(&join_areas(&areas)), Some(areas.clone()), "{areas:?}");
    }
    assert!(AreaName::parse("").is_err(), "an empty area is not an area");
    assert_eq!(split_areas("0:"), None);
    assert_eq!(split_areas("4:abc"), None);
    assert_eq!(split_areas("x:abc"), None);
    let dir = TempDir::new("store-areas");
    let path = dir.join("buffer.db");
    let empty = GapMarker { areas: Vec::new(), ..gap(&[], 1, 2, false) };
    let weird = gap(&["a:b", "line\nbreak"], 3, 4, true);
    let mut store = Store::open(&path, at(0)).unwrap().store;
    store.write(&batch(vec![(1, DataMessage::Gap(empty.clone()))], &[], Some(weird.clone()), 5, false)).unwrap();
    drop(store);
    let recovered = Store::open(&path, at(0)).unwrap().recovered;
    assert_eq!(recovered.image.entries, [(1, DataMessage::Gap(empty))]);
    assert_eq!(recovered.image.pending_gap, Some(weird));
}

#[test]
fn req_edg_021_one_agent_owns_the_store_and_a_reader_does_not_need_it_to_stop() {
    let dir = TempDir::new("store-owner");
    let path = dir.join("buffer.db");
    let owner = Store::open(&path, at(0)).unwrap();
    assert!(matches!(Store::open(&path, at(1)), Err(StoreError::Unavailable(_))));
    assert_eq!(iron_testkit::store::single_i64(&path, "SELECT count(*) FROM state"), 1);
    drop(owner);
    Store::open(&path, at(2)).unwrap();
}
