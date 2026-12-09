use iron_domain::path::{Alias, AreaName, CommandPath, EdgeId, Leaf, PathError, TagPath};
use iron_domain::time::{Millis, Timestamp};
use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::ops::{Add, Sub};

struct Probe<T>(PhantomData<T>);

trait Absent {
    const PRESENT: bool = false;
}

impl<T> Absent for Probe<T> {}

struct Adds;
struct Subtracts;
struct Becomes;

impl<T: Add<U>, U> Probe<(Adds, T, U)> {
    const PRESENT: bool = true;
}

impl<T: Sub<U>, U> Probe<(Subtracts, T, U)> {
    const PRESENT: bool = true;
}

impl<T, U: From<T>> Probe<(Becomes, T, U)> {
    const PRESENT: bool = true;
}

#[test]
fn timestamps_cannot_be_added_or_mixed_with_durations_by_operator_or_conversion() {
    const { assert!(Probe::<(Adds, i64, i64)>::PRESENT, "the probe sees an operator that exists") };
    const { assert!(Probe::<(Subtracts, i64, i64)>::PRESENT, "the probe sees a difference that exists") };
    const { assert!(Probe::<(Becomes, i32, i64)>::PRESENT, "the probe sees a conversion that exists") };
    const { assert!(!Probe::<(Adds, Timestamp, Timestamp)>::PRESENT, "two instants have no sum") };
    const { assert!(!Probe::<(Subtracts, Timestamp, Timestamp)>::PRESENT, "the difference of two instants is named: saturating_since") };
    const { assert!(!Probe::<(Adds, Timestamp, Millis)>::PRESENT, "an instant moves only through a named, saturating method") };
    const { assert!(!Probe::<(Adds, Timestamp, i64)>::PRESENT, "a bare number is not a duration") };
    const { assert!(!Probe::<(Becomes, Timestamp, Millis)>::PRESENT, "an instant is not a duration") };
    const { assert!(!Probe::<(Becomes, Millis, Timestamp)>::PRESENT, "a duration is not an instant") };
    const { assert!(!Probe::<(Becomes, i64, Millis)>::PRESENT, "a bare number does not silently become a duration") };
}

#[test]
fn an_unchecked_string_never_becomes_a_path_or_an_edge_id() {
    const { assert!(!Probe::<(Becomes, String, TagPath)>::PRESENT) };
    const { assert!(!Probe::<(Becomes, &str, TagPath)>::PRESENT) };
    const { assert!(!Probe::<(Becomes, String, EdgeId)>::PRESENT) };
    const { assert!(!Probe::<(Becomes, String, AreaName)>::PRESENT) };
}

#[test]
fn timestamp_minus_timestamp_is_a_duration_and_saturates() {
    let start = Timestamp::from_epoch_ms(1_000);
    let end = start.saturating_add(Millis::from_secs(5));
    let elapsed: Millis = end.saturating_since(start);
    assert_eq!(elapsed, Millis::from_ms(5_000));
    assert_eq!(start.saturating_since(end), Millis::from_ms(-5_000));
    assert_eq!(Timestamp::MAX.saturating_add(Millis::ONE), Timestamp::MAX);
    assert_eq!(Timestamp::MIN.saturating_since(Timestamp::MAX), Millis::from_ms(i64::MIN));
    assert_eq!(Timestamp::MAX.checked_add(Millis::ONE), None);
}

#[test]
fn a_duration_round_trips_through_its_text_and_std() {
    assert_eq!(Millis::parse("1.5s"), Some(Millis::from_ms(1_500)));
    assert_eq!(Millis::from_mins(90).text(), "90m");
    assert_eq!(Millis::from_ms(-3).to_duration(), std::time::Duration::ZERO);
    assert_eq!(Millis::from_duration(std::time::Duration::from_millis(250)), Millis::from_ms(250));
}

#[test]
fn a_tag_path_has_an_area_and_a_name() {
    assert_eq!(TagPath::parse("zone_1"), Err(PathError::OneSegment));
    assert_eq!(TagPath::parse(""), Err(PathError::Empty));
    for bad in [".temp", "zone_1.", "zone_1..temp"] {
        assert_eq!(TagPath::parse(bad), Err(PathError::EmptySegment), "{bad}");
    }
    let path: TagPath = "zone_1.air.temperature".parse().unwrap();
    assert_eq!(path.area(), AreaName::parse("zone_1").unwrap());
    assert!(path.in_area(&AreaName::parse("zone_1").unwrap()));
    assert!(!path.is_system());
    assert_eq!(path.to_string(), "zone_1.air.temperature");
    let by_text: BTreeMap<TagPath, u8> = [(path.clone(), 1)].into();
    assert_eq!(by_text.get("zone_1.air.temperature"), Some(&1));
}

#[test]
fn system_paths_are_built_from_typed_parts_only() {
    let edge = EdgeId::parse("edge_01").unwrap();
    let alias = Alias::of_host("192.168.10.20");
    let online = TagPath::system(&edge).leaf(Leaf::new("connections")).segment(&alias).leaf(Leaf::new("online"));
    assert_eq!(online.as_str(), "_iron.edge_01.connections.ip_192_168_10_20.online");
    assert!(online.is_system());
    assert_eq!(online.system_owner(), Some("edge_01"));
    assert_eq!(TagPath::parse("_iron.edge_01").unwrap().system_owner(), None);
}

#[test]
fn an_edge_id_and_an_alias_are_one_lowercase_segment() {
    for bad in ["", "Edge", "edge-01", "1edge", "_iron", "a.b"] {
        assert!(EdgeId::parse(bad).is_err(), "{bad}");
        assert!(Alias::parse(bad).is_err(), "{bad}");
    }
    assert!(EdgeId::parse("edge_01").is_ok());
    assert!(AreaName::parse("a.b").is_err());
    assert!(AreaName::system().is_system());
    assert_eq!(CommandPath::parse("zone_1.vent").unwrap().area(), AreaName::parse("zone_1").unwrap());
}
