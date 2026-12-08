use iron_domain::transport::{
    negotiate, AlarmEvent, AlarmTransition, CommandResult, CommandState, DataMessage, GapMarker, HeartbeatExchange, Identity, SampleMessage,
};
use iron_domain::{Quality, Value};
use serde_json::Value as J;

fn load() -> J {
    let path = format!("{}/../../conformance/transport.yaml", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    oneyaml::from_str(&text).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn text(j: &J, key: &str) -> String {
    j[key].as_str().unwrap_or_default().to_string()
}

fn value(j: &J) -> Option<Value> {
    match j {
        J::Bool(b) => Some(Value::Bool(*b)),
        J::Number(n) => Some(Value::Number(n.as_f64().unwrap())),
        _ => None,
    }
}

fn state(j: &J) -> CommandState {
    match j.as_str().unwrap() {
        "DELIVERED" => CommandState::Delivered,
        "EXECUTED" => CommandState::Executed,
        "CONFIRMED" => CommandState::Confirmed,
        "REJECTED" => CommandState::Rejected,
        "FAILED" => CommandState::Failed,
        "EXPIRED" => CommandState::Expired,
        other => panic!("unknown state {other}"),
    }
}

fn data(j: &J) -> DataMessage {
    match j["kind"].as_str().unwrap() {
        "sample" => DataMessage::Sample(SampleMessage {
            tag: text(j, "tag"),
            value: value(&j["value"]),
            quality: match j["quality"].as_str() {
                None | Some("GOOD") => Quality::Good,
                Some("UNCERTAIN") => Quality::Uncertain,
                Some(_) => Quality::Bad,
            },
            ts: j["ts"].as_i64().unwrap_or_default(),
            clock_suspect: false,
        }),
        "alarm" => DataMessage::Alarm(AlarmEvent {
            tag: text(j, "tag"),
            alarm: text(j, "alarm"),
            transition: if j["transition"] == "RTN" { AlarmTransition::Rtn } else { AlarmTransition::Active },
            ts: j["ts"].as_i64().unwrap_or_default(),
        }),
        "gap" => DataMessage::Gap(GapMarker {
            edge: text(j, "edge"),
            areas: j["areas"].as_array().unwrap().iter().map(|a| a.as_str().unwrap().to_string()).collect(),
            from: j["from"].as_i64().unwrap_or_default(),
            to: j["to"].as_i64().unwrap_or_default(),
            alarm_events_lost: false,
        }),
        other => panic!("not a data message: {other}"),
    }
}

fn identity(j: &J) -> Identity {
    if j["kind"] == "result" {
        CommandResult {
            id: text(j, "id"),
            state: state(&j["state"]),
            observed: value(&j["observed"]),
            reason: None,
            ts: j["ts"].as_i64().unwrap(),
        }
        .identity()
    } else {
        data(j).identity()
    }
}

#[test]
fn req_trn_003_message_identity_vectors() {
    let doc = load();
    let cases = doc["identity"].as_array().unwrap();
    assert!(cases.len() >= 13);
    for case in cases {
        let same = identity(&case["a"]) == identity(&case["b"]);
        assert_eq!(same, case["same"].as_bool().unwrap(), "{}", case["name"]);
    }
}

#[test]
fn req_trn_006_007_version_negotiation_vectors() {
    let doc = load();
    for case in doc["versions"].as_array().unwrap() {
        let server = u32::try_from(case["server"].as_u64().unwrap()).unwrap();
        let offered = u32::try_from(case["offered"].as_u64().unwrap()).unwrap();
        let got = negotiate(server, offered);
        match case["expect"].as_u64() {
            Some(v) => assert_eq!(got, Ok(u32::try_from(v).unwrap()), "{}", case["name"]),
            None => {
                assert_eq!(case["expect"], "refused");
                let refusal = got.expect_err(case["name"].as_str().unwrap());
                let diagnostic = refusal.to_string();
                assert!(diagnostic.contains(&offered.to_string()) && diagnostic.contains(&server.to_string()), "{diagnostic}");
            }
        }
    }
}

#[test]
fn req_trn_011_area_ownership_vectors() {
    let doc = load();
    let own = &doc["ownership"];
    let edge = own["edge"].as_str().unwrap();
    let areas: Vec<String> = own["areas"].as_array().unwrap().iter().map(|a| a.as_str().unwrap().to_string()).collect();
    for case in own["cases"].as_array().unwrap() {
        let mut message = case["message"].clone();
        if message["kind"] == "alarm" {
            message["alarm"] = J::from("high");
        }
        assert_eq!(data(&message).sent_by_owner(edge, &areas), case["allowed"].as_bool().unwrap(), "{}", case["name"]);
    }
}

#[test]
fn req_trn_018_edge_id_vectors() {
    let doc = load();
    let cases = doc["edge_ids"].as_array().unwrap();
    assert!(cases.len() >= 9);
    for case in cases {
        let id = case["id"].as_str().unwrap();
        assert_eq!(iron_domain::is_path_segment(id), case["valid"].as_bool().unwrap(), "{id}");
    }
}

#[test]
fn req_trn_015_clock_offset_vectors() {
    let doc = load();
    for case in doc["clock_offset"].as_array().unwrap() {
        let t = |k: &str| case[k].as_i64().unwrap();
        let exchange = HeartbeatExchange { t0: t("t0"), t1: t("t1"), t2: t("t2"), t3: t("t3") };
        assert_eq!(exchange.clock_offset_ms(), t("offset"), "{}", case["name"]);
    }
}

#[test]
fn req_cmd_008_final_state_vectors() {
    let doc = load();
    let cases = doc["final_states"].as_array().unwrap();
    assert!(cases.len() >= 12);
    for case in cases {
        let awaits_feedback = case["awaits_feedback"].as_bool().unwrap();
        let s = state(&case["state"]);
        let allowed = case["allowed"].as_bool().unwrap_or(true);
        assert_eq!(s.allowed(awaits_feedback), allowed, "{case}");
        if allowed {
            assert_eq!(s.is_final(awaits_feedback), case["final"].as_bool().unwrap(), "{case}");
        }
    }
}
