mod common;

use common::*;
use iron_domain::transport::{AlarmTransition, DataMessage, SampleMessage};
use iron_domain::{Quality, Value};
use iron_server::{TagEngine, TagState};

fn engine() -> TagEngine {
    TagEngine::new(&project(), &ownership(), ms(60_000))
}

fn number(engine: &TagEngine, tag: &str) -> Option<f64> {
    match engine.current(tag)?.value? {
        Value::Number(n) => Some(n),
        Value::Bool(_) => None,
    }
}

fn produced_samples(messages: &[DataMessage]) -> Vec<SampleMessage> {
    messages
        .iter()
        .filter_map(|m| match m {
            DataMessage::Sample(s) => Some(s.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn req_eng_001_only_a_later_sample_changes_the_current_state() {
    let mut e = engine();
    e.apply(&[sample("zone_1.temp", 20.0, 200)], at(0));
    let applied = e.apply(&[sample("zone_1.temp", 99.0, 100), sample("zone_1.temp", 55.0, 200)], at(0));
    assert!(applied.changed.is_empty());
    assert_eq!(number(&e, "zone_1.temp"), Some(20.0));
    assert_eq!(e.counts().not_newer, 2);
    e.apply(&[sample("zone_1.temp", 21.0, 201)], at(0));
    assert_eq!(e.current("zone_1.temp").map(|s| (s.value, s.ts)), Some((Some(Value::Number(21.0)), at(201))));
}

#[test]
fn req_eng_002_clock_suspect_is_held_and_passed_to_server_derived_results() {
    let mut e = engine();
    let applied = e.apply(&[suspect("zone_1.temp", 30.0, 100), sample("zone_2.temp", 10.0, 90)], at(0));
    assert!(e.current("zone_1.temp").unwrap().clock_suspect);
    assert!(!e.current("zone_2.temp").unwrap().clock_suspect);
    let spread = produced_samples(&applied.produced).into_iter().find(|s| s.tag == "zone_1.spread").unwrap();
    assert!(spread.clock_suspect);
    assert!(e.current("zone_1.spread").unwrap().clock_suspect);
    let applied = e.apply(&[sample("zone_1.temp", 35.0, 200)], at(0));
    assert!(!e.current("zone_1.temp").unwrap().clock_suspect);
    let spread = produced_samples(&applied.produced).into_iter().find(|s| s.tag == "zone_1.spread").unwrap();
    assert!(!spread.clock_suspect);
}

#[test]
fn req_eng_003_unknown_tags_are_counted_and_not_held_but_system_tags_are() {
    let mut e = engine();
    e.apply(&[sample("zone_9.ghost", 1.0, 100), flag("_iron.edge_1.link.online", true, 100)], at(0));
    assert_eq!(e.current("zone_9.ghost"), None);
    assert_eq!(e.counts().unknown_tags, 1);
    assert_eq!(e.current("_iron.edge_1.link.online").and_then(|s| s.value), Some(Value::Bool(true)));
}

#[test]
fn req_eng_004_the_server_evaluates_exactly_the_derived_tags_no_edge_evaluates() {
    let e = engine();
    assert_eq!(e.server_derived(), vec!["zone_1.spread", "zone_1.spread_doubled"]);
    let one_edge = vec![iron_domain::transport::Ownership { edge: edge_id("edge_1"), areas: vec![area("zone_1"), area("zone_2")] }];
    assert!(TagEngine::new(&project(), &one_edge, ms(60_000)).server_derived().is_empty());
    let p = project();
    assert_eq!(p.derived_evaluated_by(&[area("zone_1")]).into_iter().collect::<Vec<_>>(), vec![path("zone_1.local_sum")]);
}

#[test]
fn req_eng_005_server_derived_quality_follows_its_inputs() {
    let mut e = engine();
    let applied = e.apply(&[sample("zone_1.temp", 30.0, 100)], at(0));
    let spread = produced_samples(&applied.produced).into_iter().find(|s| s.tag == "zone_1.spread").unwrap();
    assert_eq!((spread.value, spread.quality), (None, Quality::Bad));
    let applied = e.apply(&[sample("zone_2.temp", 20.0, 110)], at(0));
    let produced = produced_samples(&applied.produced);
    assert_eq!(produced.iter().map(|s| s.tag.as_str()).collect::<Vec<_>>(), vec!["zone_1.spread", "zone_1.spread_doubled"]);
    assert_eq!((produced[0].value, produced[0].quality), (Some(Value::Number(10.0)), Quality::Good));
    assert_eq!(produced[1].value, Some(Value::Number(20.0)));
    let applied = e.apply(&[sample("zone_1.temp", 90.0, 120), sample("zone_2.temp", 5.0, 120)], at(0));
    let produced = produced_samples(&applied.produced);
    assert_eq!(produced.iter().filter(|s| s.tag == "zone_1.spread").count(), 1, "evaluated once per batch");
    assert_eq!((produced[0].value, produced[0].quality), (Some(Value::Number(85.0)), Quality::Uncertain));
    let applied = e.apply(&[bad("zone_2.temp", 130)], at(0));
    let produced = produced_samples(&applied.produced);
    assert_eq!((produced[0].value, produced[0].quality), (None, Quality::Bad));
}

#[test]
fn req_eng_006_server_derived_timestamps_strictly_increase() {
    let mut e = engine();
    let applied = e.apply(&[sample("zone_1.temp", 25.0, 100), sample("zone_2.temp", 20.0, 150)], at(0));
    let first = produced_samples(&applied.produced).into_iter().find(|s| s.tag == "zone_1.spread").unwrap();
    assert_eq!((first.ts, first.clock_suspect), (at(150), false));
    let applied = e.apply(&[sample("zone_1.temp", 40.0, 120)], at(0));
    let second = produced_samples(&applied.produced).into_iter().find(|s| s.tag == "zone_1.spread").unwrap();
    assert_eq!((second.ts, second.clock_suspect), (at(151), true));
    assert!(applied.produced.contains(&alarm("zone_1.spread", "high", AlarmTransition::Active, 151)), "{:?}", applied.produced);
    assert_eq!(e.current("zone_1.spread").map(|s: TagState| s.ts), Some(at(151)));
}

#[test]
fn req_eng_007_alm_009_server_derived_alarms_see_every_result_before_the_publish_filter() {
    let mut e = engine();
    e.apply(&[sample("zone_1.temp", 30.0, 100), sample("zone_2.temp", 20.5, 100)], at(0));
    let applied = e.apply(&[sample("zone_1.temp", 30.4, 200)], at(0));
    assert!(applied.produced.is_empty(), "within the deadband, nothing published and no alarm: {:?}", applied.produced);
    assert_eq!(number(&e, "zone_1.spread"), Some(9.5));
    let applied = e.apply(&[sample("zone_2.temp", 20.4, 300)], at(0));
    assert!(applied.produced.contains(&alarm("zone_1.spread", "high", AlarmTransition::Active, 300)), "{:?}", applied.produced);
    assert_eq!(e.current("zone_1.spread").map(|s| s.ts), Some(at(300)));
    let applied = e.apply(&[sample("zone_2.temp", 20.45, 400)], at(0));
    assert!(applied.produced.contains(&alarm("zone_1.spread", "high", AlarmTransition::Rtn, 400)), "{:?}", applied.produced);
}

const DELAYED: &str = r#"
zone_1:
  x:
    source: modbus://plc_1/holding/0
    type: float32
    range: [0, 100]
  sum:
    derived: "zone_1.x + zone_2.y"
    type: float64
    deadband: 5
    range: [0, 200]
    alarms:
      high:
        limit: 50
        on_delay: 1s
        priority: 3
        message: "Sum high"
zone_2:
  y:
    source: modbus://plc_2/holding/0
    type: float32
    range: [0, 100]
"#;

#[test]
fn req_alm_009_eng_007_detection_runs_on_results_the_filter_holds_back() {
    let mut e = TagEngine::new(&project_of(DELAYED), &ownership(), ms(60_000));
    let applied = e.apply(&[sample("zone_1.x", 30.0, 0), sample("zone_2.y", 21.0, 0)], at(0));
    assert_eq!(produced_samples(&applied.produced).len(), 1);
    let applied = e.apply(&[sample("zone_1.x", 30.5, 1_500)], at(1_500));
    assert_eq!(applied.produced, vec![alarm("zone_1.sum", "high", AlarmTransition::Active, 1_000)]);
    assert_eq!(e.current("zone_1.sum").map(|s| s.ts), Some(at(0)), "held back by the deadband");
}

#[test]
fn req_eng_013_his_009_a_value_lapses_after_its_in_force_period() {
    let mut e = engine();
    e.apply(&[sample("zone_1.temp", 30.0, 1_000)], at(1_000));
    let in_force = 2 * 60_000;
    assert!(e.tick(at(1_000 + in_force - 1)).became_unknown.is_empty());
    assert!(e.current("zone_1.temp").is_some());
    let ticked = e.tick(at(1_000 + in_force));
    assert!(ticked.became_unknown.contains("zone_1.temp"));
    assert!(ticked.became_unknown.contains("zone_1.spread"), "a server-derived result lapses like any value");
    assert_eq!(e.current("zone_1.temp"), None);
    assert_eq!(e.last_received("zone_1.temp").map(|s| s.ts), Some(at(1_000)));
    let applied = e.apply(&[sample("zone_2.temp", 10.0, 200_000)], at(200_000));
    let spread = produced_samples(&applied.produced).into_iter().find(|s| s.tag == "zone_1.spread").unwrap();
    assert_eq!(spread.quality, Quality::Bad, "a lapsed input counts as no value");
    let applied = e.apply(&[sample("zone_1.temp", 31.0, 200_001)], at(200_001));
    assert!(applied.changed.contains("zone_1.temp"));
    assert!(e.current("zone_1.temp").is_some());
    let replayed = e.apply(&[sample("zone_2.temp", 11.0, 200_002 - in_force)], at(400_000));
    assert!(!replayed.changed.contains("zone_2.temp"), "a sample already past its period is not current");
}

#[test]
fn req_eng_013_his_009_a_gap_hides_the_value_until_the_next_sample() {
    let mut e = engine();
    e.apply(&[sample("zone_1.temp", 30.0, 1_000), sample("zone_2.temp", 20.0, 1_000)], at(1_000));
    let applied = e.apply(&[gap("edge_1", &["zone_1"], 100, 500, false)], at(2_000));
    assert!(applied.became_unknown.is_empty(), "a gap before the sample hides nothing");
    let applied = e.apply(&[gap("edge_1", &["zone_1"], 900, 1_500, false)], at(2_000));
    assert!(applied.became_unknown.contains("zone_1.temp"));
    assert!(!applied.became_unknown.contains("zone_2.temp"));
    assert_eq!(e.current("zone_1.temp"), None);
    e.apply(&[sample("zone_1.temp", 30.5, 2_000)], at(2_000));
    assert!(e.current("zone_1.temp").is_some());
}

const CHAIN: &str = r#"
zone_1:
  temp:
    source: modbus://plc_1/holding/0
    type: float32
    range: [0, 100]
  a_doubled:
    derived: "zone_1.z_spread * 2"
    type: float64
    range: [-200, 200]
  z_spread:
    derived: "zone_1.temp - zone_2.temp"
    type: float64
    range: [-100, 100]
zone_2:
  temp:
    source: modbus://plc_2/holding/0
    type: float32
    range: [0, 100]
"#;

#[test]
fn req_eng_005_exp_003_a_chain_is_evaluated_in_dependency_order_within_one_batch() {
    let mut e = TagEngine::new(&project_of(CHAIN), &ownership(), ms(60_000));
    assert_eq!(e.server_derived(), vec!["zone_1.z_spread", "zone_1.a_doubled"]);
    e.apply(&[sample("zone_1.temp", 30.0, 100), sample("zone_2.temp", 20.0, 100)], at(0));
    let applied = e.apply(&[sample("zone_1.temp", 35.0, 200)], at(0));
    let produced: Vec<(String, Option<Value>)> =
        produced_samples(&applied.produced).into_iter().map(|s| (s.tag.into_string(), s.value)).collect();
    assert_eq!(
        produced,
        vec![("zone_1.z_spread".to_string(), Some(Value::Number(15.0))), ("zone_1.a_doubled".to_string(), Some(Value::Number(30.0)))]
    );
}
