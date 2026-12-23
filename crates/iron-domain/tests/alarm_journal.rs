use iron_domain::alarm_state::{Action, AlarmState, Applied, Change, FloodWindow, Lifecycle, SuppressionGate};
use iron_domain::auth::Role;
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::AlarmTransition;

fn at(j: &J) -> Timestamp {
    Timestamp::from_epoch_ms(j.as_i64().unwrap())
}
use iron_testkit::repo::vector;
use serde_json::Value as J;

fn transition(j: &J) -> AlarmTransition {
    match j.as_str() {
        Some("ACTIVE") => AlarmTransition::Active,
        Some("RTN") => AlarmTransition::Rtn,
        other => panic!("unknown transition {other:?}"),
    }
}

fn action(j: &J) -> Action {
    let reason = j["reason"].as_str().unwrap_or_default().to_string();
    match j["action"].as_str().unwrap() {
        "acknowledge" => Action::Acknowledge,
        "shelve" => Action::Shelve { duration: Millis::from_ms(j["duration"].as_i64().unwrap()), reason },
        "unshelve" => Action::Unshelve,
        "remove" => Action::RemoveFromService { reason },
        "return" => Action::ReturnToService,
        other => panic!("unknown action {other}"),
    }
}

fn step(state: &mut AlarmState, priority: u8, s: &J) -> Result<Vec<Applied>, &'static str> {
    let now = at(&s["now"]);
    let mut applied: Vec<Applied> = state.expire(now).into_iter().collect();
    if let Some(e) = s.get("event") {
        applied.push(state.apply(transition(&e["transition"]), at(&e["ts"])));
    } else if let Some(a) = s.get("act") {
        let role = Role::parse(a["role"].as_str().unwrap()).unwrap();
        applied.push(state.act(&action(a), role, priority, now).map_err(|r| r.code())?);
    } else if let Some(suppressed) = s.get("suppressed") {
        applied.extend(state.set_suppressed(suppressed.as_bool().unwrap()));
    } else {
        assert!(s["tick"].as_bool().unwrap(), "unknown step {s}");
    }
    Ok(applied)
}

fn check_entry(label: &str, got: &Applied, want: &J) {
    assert_eq!(got.change.kind(), want["kind"].as_str().unwrap(), "{label}");
    assert_eq!(got.annunciate, want["annunciate"].as_bool().unwrap_or(false), "{label}: annunciate");
    match &got.change {
        Change::Event { late, .. } => assert_eq!(*late, want["late"].as_bool().unwrap_or(false), "{label}: late"),
        Change::Shelved { until } => assert_eq!(Some(until.epoch_ms()), want["until"].as_i64(), "{label}: until"),
        Change::ShelveExpired { at } => assert_eq!(Some(at.epoch_ms()), want["at"].as_i64(), "{label}: at"),
        _ => {}
    }
}

#[test]
fn req_alm_002_011_012_016_to_019_023_alarm_journal_vectors() {
    let doc = vector("alarm-journal.yaml");
    for case in doc["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let priority = u8::try_from(case["priority"].as_u64().unwrap()).unwrap();
        let mut state = AlarmState::default();
        for (i, s) in case["steps"].as_array().unwrap().iter().enumerate() {
            let label = format!("{name}, step {i}");
            let expect = &s["expect"];
            let before = state;
            match step(&mut state, priority, s) {
                Err(code) => {
                    assert_eq!(Some(code), expect["refused"].as_str(), "{label}: refused");
                    let mut unchanged = before;
                    let _ = unchanged.expire(at(&s["now"]));
                    assert_eq!(state, unchanged, "{label}: a refusal changes nothing");
                }
                Ok(applied) => {
                    assert!(expect.get("refused").is_none(), "{label}: expected a refusal, got {applied:?}");
                    let want = expect["entries"].as_array().cloned().unwrap_or_default();
                    assert_eq!(applied.len(), want.len(), "{label}: entries {applied:?}");
                    for (got, want) in applied.iter().zip(&want) {
                        check_entry(&label, got, want);
                    }
                }
            }
            assert_eq!(Some(state.lifecycle()), Lifecycle::parse(expect["state"].as_str().unwrap()), "{label}: state");
            if let Some(a) = expect.get("annunciated") {
                assert_eq!(state.annunciated(), a.as_bool().unwrap(), "{label}: annunciated");
            }
            if let Some(until) = expect.get("shelved_until") {
                assert_eq!(state.shelved_until.map(Timestamp::epoch_ms), until.as_i64(), "{label}: shelved_until");
            }
            if let Some(oos) = expect.get("out_of_service") {
                assert_eq!(state.out_of_service, oos.as_bool().unwrap(), "{label}: out_of_service");
            }
            if let Some(suppressed) = expect.get("suppressed") {
                assert_eq!(state.suppressed, suppressed.as_bool().unwrap(), "{label}: suppressed");
            }
        }
    }
}

#[test]
fn req_alm_018_an_alarm_leaves_suppression_when_it_was_free_and_readable_for_its_on_delay() {
    let doc = vector("alarm-journal.yaml");
    for case in doc["suppression"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let on_delay = Millis::from_ms(case["on_delay"].as_i64().unwrap());
        let (mut gate, mut suppressed) = (SuppressionGate::default(), case["stored"].as_bool().unwrap());
        for (i, s) in case["steps"].as_array().unwrap().iter().enumerate() {
            let [condition, readable, want] = ["condition", "readable", "suppressed"].map(|field| s[field].as_bool().unwrap());
            suppressed = gate.judge(at(&s["now"]), condition, readable, on_delay).unwrap_or(suppressed);
            assert_eq!(suppressed, want, "{name}, step {i}");
        }
    }
}

#[test]
fn req_alm_022_flood_vectors() {
    let doc = vector("alarm-journal.yaml");
    for case in doc["flood"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let mut window = FloodWindow::default();
        for (i, s) in case["steps"].as_array().unwrap().iter().enumerate() {
            let changes: Vec<bool> = match s.get("annunciate") {
                Some(times) => times.as_array().unwrap().iter().filter_map(|t| window.record(at(t))).collect(),
                None => window.tick(at(&s["tick"])).into_iter().collect(),
            };
            let in_flood = s["in_flood"].as_bool().unwrap();
            assert_eq!(window.in_flood, in_flood, "{name}, step {i}");
            let changed = s["changed"].as_bool().unwrap_or(false);
            assert_eq!(changes, if changed { vec![in_flood] } else { vec![] }, "{name}, step {i}: changes");
        }
    }
}
