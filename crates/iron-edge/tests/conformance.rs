use std::collections::BTreeSet;

use iron_config::{check, Files};
use iron_domain::alarm::{AlarmKey, Detector};
use iron_domain::path::{AreaName, EdgeId, TagPath};
use iron_domain::poll::Outcome;
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage, GapMarker, SampleMessage};
use iron_domain::{Quality, Value};
use iron_edge::buffer::{Buffer, Flight, Key};
use iron_edge::{EdgeConfig, Pipeline, Plan};
use iron_testkit::repo::vector;
use serde_json::Value as J;

const EDGE: &str = "edge_01";

fn edge() -> EdgeId {
    EdgeId::parse(EDGE).unwrap()
}

fn path(text: &str) -> TagPath {
    TagPath::parse(text).unwrap()
}

fn at(ms: i64) -> Timestamp {
    Timestamp::from_epoch_ms(ms)
}

fn areas(names: &[J]) -> Vec<AreaName> {
    names.iter().map(|a| AreaName::parse(a.as_str().unwrap()).unwrap()).collect()
}

fn quality(j: &J) -> Quality {
    match j.as_str() {
        Some("GOOD") => Quality::Good,
        Some("UNCERTAIN") => Quality::Uncertain,
        Some("BAD") => Quality::Bad,
        other => panic!("unknown quality {other:?}"),
    }
}

fn value(j: &J) -> Option<Value> {
    match j {
        J::Null => None,
        J::Bool(b) => Some(Value::Bool(*b)),
        J::Number(n) => Some(Value::Number(n.as_f64().unwrap())),
        other => panic!("not a value: {other}"),
    }
}

fn outcome(j: &J) -> Outcome {
    match j.as_str() {
        Some("timeout") => Outcome::Timeout,
        Some("exception") => Outcome::Exception(2),
        Some("unreachable") => Outcome::Unreachable,
        Some("undecodable") => Outcome::Undecodable,
        Some(other) => panic!("unknown outcome {other}"),
        None => Outcome::Value(value(j).unwrap()),
    }
}

fn pipeline(case: &J) -> Pipeline {
    let files: Files = case["files"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string())).collect();
    let checked = check(&files);
    assert!(checked.report.is_valid(), "{}: {:?}", case["name"], checked.report.diagnostics);
    let owned: Vec<AreaName> = match case["areas"].as_array() {
        Some(a) => areas(a),
        None => checked.project.tags.keys().map(TagPath::area).collect::<BTreeSet<_>>().into_iter().collect(),
    };
    let mut config = EdgeConfig::new(&edge(), owned, "h");
    if let Some(h) = case["heartbeat"].as_str() {
        config.publish_heartbeat = Millis::parse(h).unwrap();
    }
    let plan = Plan::new(&checked.project, &config).unwrap();
    let key = |entry: &J| AlarmKey { tag: path(entry[0].as_str().unwrap()), alarm: entry[1].as_str().unwrap().to_string() };
    let standing = case["standing"].as_array().into_iter().flatten().map(|pair| (key(pair), Detector::resumed(true, None)));
    let journaled = case["journaled"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| (key(entry), Detector::resumed(entry[2].as_bool().unwrap(), Some(at(entry[3].as_i64().unwrap())))));
    Pipeline::new(plan, config.publish_heartbeat).journaled(&standing.chain(journaled).collect())
}

fn expected(step: &J, t: i64) -> DataMessage {
    let ts = at(step["ts"].as_i64().unwrap_or(t));
    if let Some(tag) = step["sample"].as_str() {
        return DataMessage::Sample(SampleMessage {
            tag: path(tag),
            value: value(&step["value"]),
            quality: quality(&step["quality"]),
            ts,
            clock_suspect: step["clock_suspect"].as_bool().unwrap_or(false),
        });
    }
    let transition = match step["transition"].as_str() {
        Some("ACTIVE") => AlarmTransition::Active,
        Some("RTN") => AlarmTransition::Rtn,
        other => panic!("unknown transition {other:?}"),
    };
    DataMessage::Alarm(AlarmEvent {
        tag: path(step["alarm"].as_str().unwrap()),
        alarm: step["name"].as_str().unwrap().to_string(),
        transition,
        ts,
    })
}

fn same(got: &DataMessage, want: &DataMessage) -> bool {
    match (got, want) {
        (DataMessage::Sample(g), DataMessage::Sample(w)) => {
            let value = match (g.value, w.value) {
                (Some(Value::Number(a)), Some(Value::Number(b))) => (a - b).abs() <= 1e-6,
                (a, b) => a == b,
            };
            value && g.tag == w.tag && g.quality == w.quality && g.ts == w.ts && g.clock_suspect == w.clock_suspect
        }
        (g, w) => g == w,
    }
}

#[test]
fn req_edg_014_to_019_034_035_pipeline_vectors() {
    let doc = vector("edge.yaml");
    let cases = doc["pipeline"].as_array().unwrap();
    assert!(cases.len() >= 9);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let mut pipeline = pipeline(case);
        for batch in case["batches"].as_array().unwrap() {
            let t = batch["t"].as_i64().unwrap();
            let outcomes: Vec<(usize, Outcome)> = batch["outcomes"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(tag, o)| {
                    (*pipeline.plan().index.get(tag.as_str()).unwrap_or_else(|| panic!("{name}: {tag} is not acquired")), outcome(o))
                })
                .collect();
            let mut got = pipeline.batch(at(t), &outcomes, false);
            for step in batch["expect"].as_array().unwrap() {
                let want = expected(step, t);
                let at = got.iter().position(|g| same(g, &want)).unwrap_or_else(|| panic!("{name} at {t}: missing {want:?} in {got:?}"));
                got.remove(at);
            }
            assert!(got.is_empty(), "{name} at {t}: unexpected {got:?}");
        }
    }
}

fn message(j: &J) -> DataMessage {
    let tag = path(j["tag"].as_str().unwrap());
    let ts = at(j["ts"].as_i64().unwrap());
    match j["kind"].as_str() {
        Some("sample") => {
            DataMessage::Sample(SampleMessage { tag, value: Some(Value::Number(0.0)), quality: Quality::Good, ts, clock_suspect: false })
        }
        Some("alarm") => DataMessage::Alarm(AlarmEvent { tag, alarm: "high".to_string(), transition: AlarmTransition::Active, ts }),
        other => panic!("unknown kind {other:?}"),
    }
}

fn gap(j: &J) -> GapMarker {
    GapMarker {
        edge: edge(),
        areas: areas(j["areas"].as_array().unwrap()),
        from: at(j["from"].as_i64().unwrap()),
        to: at(j["to"].as_i64().unwrap()),
        alarm_events_lost: j["alarm_events_lost"].as_bool().unwrap(),
    }
}

#[test]
fn req_edg_010_020_022_023_028_031_032_buffer_vectors() {
    let doc = vector("edge.yaml");
    let cases = doc["buffer"].as_array().unwrap();
    assert!(cases.len() >= 9);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let mut buffer = Buffer::new(&edge(), usize::try_from(case["capacity"].as_u64().unwrap()).unwrap());
        let mut seq = 0;
        for step in case["steps"].as_array().unwrap() {
            let session = step["session"].as_u64().unwrap_or(1);
            if !step["push"].is_null() {
                buffer.push(message(&step["push"]));
            } else if let Some(n) = step["hand_over"].as_u64() {
                for _ in 0..n {
                    let (key, _) = buffer.next_waiting().unwrap_or_else(|| panic!("{name}: nothing waiting"));
                    seq += 1;
                    buffer.sent(key, Flight { session, seq });
                }
            } else if let Some(areas) = step["owned"].as_array() {
                buffer.set_owned(self::areas(areas));
            } else if let Some(n) = step["refuse"].as_u64() {
                for _ in 0..n {
                    let (key, _) = buffer.next_waiting().unwrap_or_else(|| panic!("{name}: nothing waiting"));
                    buffer.refuse(key);
                }
            } else if !step["restart"].is_null() {
                let restart = &step["restart"];
                let capacity = usize::try_from(restart["capacity"].as_u64().unwrap()).unwrap();
                let downtime = (!restart["downtime"].is_null()).then(|| gap(&restart["downtime"]));
                buffer = Buffer::recover(&edge(), capacity, buffer.image(), downtime);
            } else if let Some(s) = step["ack"].as_u64() {
                assert!(buffer.ack(Flight { session, seq: s }), "{name}: nothing to acknowledge");
            } else if let Some(s) = step["end_session"].as_u64() {
                buffer.session_ended(s);
            } else {
                panic!("{name}: unknown step {step}");
            }
        }
        let want = &case["expect"];
        let waiting: Vec<DataMessage> = want["waiting"].as_array().unwrap().iter().map(message).collect();
        assert_eq!(buffer.waiting(), waiting, "{name}");
        assert_eq!(buffer.dropped(), want["dropped"].as_u64().unwrap(), "{name}");
        let held_gap = buffer.pending_gap().map(|g| {
            let mut g: GapMarker = g.clone();
            g.areas.sort();
            g
        });
        let want_gap = (!want["gap"].is_null()).then(|| gap(&want["gap"]));
        assert_eq!(held_gap, want_gap, "{name}");
        if let Some((Key::Gap, _)) = buffer.next_waiting() {
            assert!(want_gap.is_some(), "{name}: the pending gap goes first");
        }
    }
}
