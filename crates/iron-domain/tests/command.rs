use iron_domain::auth::Role;
use iron_domain::command::{
    admit, check, may_have_happened, CommandDef, EdgeCheck, Execution, Recorded, Request, Tracker, OUTCOME_UNKNOWN, READBACK_FAILED,
};
use iron_domain::decode::{decode, encode, ByteOrder};
use iron_domain::path::{CommandPath, TagPath};
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::{Command, CommandState, Issuer};
use iron_domain::{Quality, Sample, TagType, Value};
use iron_testkit::repo::vector;
use serde_json::Value as J;

fn value(j: &J) -> Value {
    match j {
        J::Bool(b) => Value::Bool(*b),
        J::Number(n) => Value::Number(n.as_f64().unwrap()),
        other => panic!("not a value: {other}"),
    }
}

fn seconds(j: &J) -> Timestamp {
    Timestamp::from_epoch_ms((j.as_f64().unwrap() * 1000.0).round() as i64)
}

fn sample(j: &J) -> Option<Sample> {
    if j.is_null() {
        return None;
    }
    let quality = match j["quality"].as_str() {
        Some("GOOD") | None => Quality::Good,
        Some("UNCERTAIN") => Quality::Uncertain,
        Some("BAD") => Quality::Bad,
        Some(other) => panic!("unknown quality {other}"),
    };
    Some(Sample { value: value(&j["value"]), quality })
}

fn merged(base: &J, over: &J) -> J {
    let mut out = base.clone();
    if let (Some(target), Some(extra)) = (out.as_object_mut(), over.as_object()) {
        for (k, v) in extra {
            target.insert(k.clone(), v.clone());
        }
    }
    out
}

fn definition(j: &J) -> CommandDef {
    let mut def = CommandDef::new(TagType::parse(j["type"].as_str().unwrap_or("float32")).unwrap());
    if let Some(role) = j["requires_role"].as_str() {
        def.requires_role = Role::parse(role).unwrap();
    }
    def.requires_confirm = j["requires_confirm"].as_bool().unwrap_or(false);
    def.cooldown = j["cooldown"].as_f64().map(|s| Millis::from_ms((s * 1000.0) as i64));
    def.limits = j["limits"].as_array().map(|l| (l[0].as_f64().unwrap(), l[1].as_f64().unwrap()));
    def.max_step = j["max_step"].as_f64();
    def.feedback_tag = j["feedback_tag"].as_str().map(|t| TagPath::parse(t).unwrap());
    def.feedback_tolerance = j["feedback_tolerance"].as_f64();
    def
}

#[test]
fn req_cmd_001_005_006_req_rws_008_the_edge_admits_only_a_fresh_declared_matching_command() {
    let doc = vector("commands.yaml");
    let base = &doc["edge"]["state"];
    let cases = doc["edge"]["cases"].as_array().unwrap();
    assert!(cases.len() >= 6);
    for case in cases {
        let state = merged(base, &case["state"]);
        let c = &case["command"];
        let command = Command {
            id: c["id"].as_str().unwrap().to_string(),
            command: CommandPath::parse(c["command"].as_str().unwrap()).unwrap(),
            value: value(&c["value"]),
            issued_at: seconds(&c["issued_at"]),
            ttl: Millis::from_secs(c["ttl"].as_i64().unwrap()),
            config_hash: c["config_hash"].as_str().unwrap().to_string(),
            issuer: Issuer { identity: "local".into(), role: "operator".into() },
            awaits_feedback: false,
        };
        let declared: Vec<&str> = state["declared"].as_array().unwrap().iter().map(|d| d.as_str().unwrap()).collect();
        let seen = state["seen_ids"].as_array().unwrap().iter().any(|s| s.as_str() == Some(command.id.as_str()));
        let def = declared.contains(&command.command.as_str()).then(|| {
            let mut def = CommandDef::new(TagType::Float32);
            def.limits = Some((0.0, 100.0));
            def
        });
        let edge = EdgeCheck {
            server_now: state["offset_known"].as_bool().unwrap().then(|| seconds(&state["now"])),
            config_hash: state["config_hash"].as_str().unwrap(),
            started_at: Timestamp::EPOCH,
        };
        let got = admit(&command, &edge, seen, def.as_ref());
        let name = case["name"].as_str().unwrap();
        match case["expect"]["state"].as_str().unwrap() {
            "DELIVERED" => assert!(got.is_ok(), "{name}: {got:?}"),
            state => {
                let refused = got.expect_err(name);
                assert_eq!(refused.state.name(), state, "{name}");
                assert_eq!(Some(refused.reason.as_str()), case["expect"]["reason"].as_str(), "{name}");
            }
        }
    }
}

#[test]
fn req_cmd_005_a_command_issued_before_the_executor_started_is_a_possible_duplicate() {
    let command = Command {
        id: "c-1".into(),
        command: CommandPath::parse("site.vent_setpoint").unwrap(),
        value: Value::Number(40.0),
        issued_at: Timestamp::from_epoch_ms(999),
        ttl: Millis::from_secs(10),
        config_hash: "h".into(),
        issuer: Issuer { identity: "local".into(), role: "operator".into() },
        awaits_feedback: false,
    };
    let edge =
        EdgeCheck { server_now: Some(Timestamp::from_epoch_ms(1_000)), config_hash: "h", started_at: Timestamp::from_epoch_ms(1_000) };
    let refused = admit(&command, &edge, false, Some(&CommandDef::new(TagType::Float32))).unwrap_err();
    assert_eq!((refused.state, refused.reason.as_str()), (CommandState::Rejected, "duplicate"));
}

#[test]
fn req_cmd_013_the_command_service_checks_every_request_before_issuing_it() {
    let doc = vector("commands.yaml");
    let base = &doc["request"]["definition"];
    let cases = doc["request"]["cases"].as_array().unwrap();
    assert!(cases.len() >= 23);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let def = definition(&merged(base, &case["definition"]));
        let r = &case["request"];
        let request = Request {
            value: value(&r["value"]),
            role: Role::parse(r["role"].as_str().unwrap()).unwrap(),
            confirmed: r["confirmed"].as_bool().unwrap_or(false),
            feedback: sample(&r["feedback"]),
            cooldown_since: r["issued"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|issue| def.cooldown_covers(value(&issue["value"])))
                .map(|issue| seconds(&issue["at"]))
                .max(),
            now: if r["now"].is_null() { Timestamp::from_epoch_ms(1_000_000) } else { seconds(&r["now"]) },
        };
        let got = check(&def, &request);
        match (&case["expect"]["accepted"], case["expect"]["refused"].as_str()) {
            (accepted @ (J::Number(_) | J::Bool(_)), None) => assert_eq!(got, Ok(value(accepted)), "{name}"),
            (_, Some(code)) => assert_eq!(got.map_err(|r| r.code()), Err(code), "{name}"),
            other => panic!("{name}: bad expectation {other:?}"),
        }
    }
}

#[test]
fn req_cmd_016_feedback_confirms_within_the_tolerance_and_only_when_good() {
    let doc = vector("commands.yaml");
    let cases = doc["feedback"].as_array().unwrap();
    assert!(cases.len() >= 6);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let def = definition(&case["definition"]);
        let reached = def.feedback_reached(value(&case["written"]), sample(&case["observed"]));
        assert_eq!(reached, case["expect"]["reached"].as_bool().unwrap(), "{name}");
    }
}

#[test]
fn req_cmd_007_011_the_execution_decides_the_result_and_never_calls_an_unknown_write_undone() {
    let mismatch = Execution::ReadBack { observed: Value::Number(0.0), matches: false };
    assert_eq!((mismatch.state(false), mismatch.reason().as_deref()), (CommandState::Failed, Some("readback_mismatch")));
    let ok = Execution::ReadBack { observed: Value::Number(40.0), matches: true };
    assert_eq!((ok.state(true), ok.reason()), (CommandState::Executed, None));
    assert_eq!(Execution::Unknown.reason().as_deref(), Some(OUTCOME_UNKNOWN));
    assert_eq!(Execution::Exception(2).reason().as_deref(), Some("exception_02"));
    assert_eq!(Execution::Exception(6).reason().as_deref(), Some("exception_06"));
    for may_have_executed in [0x04, 0x05, 0x0B] {
        assert_eq!(
            Execution::Exception(may_have_executed).reason().as_deref(),
            Some(OUTCOME_UNKNOWN),
            "exception {may_have_executed:#04x}"
        );
    }
    assert_eq!(Execution::Down.reason().as_deref(), Some("connection_down"));
    assert_eq!((Execution::Busy.state(true), Execution::Busy.reason().as_deref()), (CommandState::Failed, Some("write_queue_full")));
    assert_eq!((Execution::Superseded.state(true), Execution::Superseded.reason().as_deref()), (CommandState::Failed, Some("superseded")));
    assert_eq!((Execution::LineNoisy.state(true), Execution::LineNoisy.reason().as_deref()), (CommandState::Failed, Some("line_noisy")));
    assert_eq!((Execution::Expired.state(true), Execution::Expired.reason().as_deref()), (CommandState::Expired, Some("ttl")));
    assert_eq!(Execution::Unencodable.reason().as_deref(), Some("unencodable"));
}

#[test]
fn req_cmd_007_a_read_back_that_fails_after_an_acknowledged_write_may_have_happened() {
    let failed = Execution::ReadBackFailed;
    assert_eq!((failed.state(true), failed.reason().as_deref()), (CommandState::Executed, Some(READBACK_FAILED)));
    assert_eq!(failed.state(false), CommandState::Failed);
    assert!(may_have_happened(failed.reason().as_deref()));
    assert!(!may_have_happened(Some("exception_02")));
    let mut t = Tracker::new(false, Timestamp::from_epoch_ms(19_000));
    assert_eq!(t.record(CommandState::Failed, Some(READBACK_FAILED)), Recorded::Final);
    assert!(t.outcome().unwrap().unknown(), "shown as unknown, and a later result is a correction");
    assert_eq!(t.record(CommandState::Executed, None), Recorded::Correction);
}

#[test]
fn req_cmd_009_010_the_tracker_keeps_the_first_final_state_and_turns_late_results_into_corrections() {
    let mut t = Tracker::new(false, Timestamp::from_epoch_ms(19_000));
    assert_eq!(t.record(CommandState::Delivered, None), Recorded::Transition);
    assert!(!t.lapse(Timestamp::from_epoch_ms(19_000)));
    assert!(t.lapse(Timestamp::from_epoch_ms(19_001)));
    assert!(t.outcome().unwrap().unknown());
    assert_eq!(t.record(CommandState::Executed, None), Recorded::Correction);
    let mut expired = Tracker::new(false, Timestamp::from_epoch_ms(19_000));
    assert_eq!(expired.record(CommandState::Expired, Some("edge_offline")), Recorded::Final);
    assert_eq!(expired.record(CommandState::Executed, None), Recorded::Correction);
    assert_eq!(expired.record(CommandState::Expired, Some("ttl")), Recorded::Ignored);
    let mut first = Tracker::new(true, Timestamp::from_epoch_ms(19_000));
    assert_eq!(first.record(CommandState::Executed, None), Recorded::Transition);
    assert_eq!(first.record(CommandState::Failed, Some("feedback_timeout")), Recorded::Final);
    assert_eq!(first.record(CommandState::Confirmed, None), Recorded::Ignored);
}

#[test]
fn req_drv_032_encoding_is_the_inverse_of_decoding_in_every_byte_order() {
    let orders = [ByteOrder::Abcd, ByteOrder::Cdab, ByteOrder::Badc, ByteOrder::Dcba];
    let cases = [
        (TagType::Int16, -1234.0),
        (TagType::Uint16, 65_535.0),
        (TagType::Int32, -123_456.0),
        (TagType::Uint32, 3e9),
        (TagType::Float32, 40.5),
        (TagType::Float64, -98_765.432_1),
    ];
    for (ty, n) in cases {
        for order in orders {
            let words = encode(ty, order, Value::Number(n)).unwrap();
            assert_eq!(decode(ty, order, &words, None), Ok(Value::Number(n)), "{ty:?} {order:?}");
        }
    }
    assert_eq!(encode(TagType::Float32, ByteOrder::Cdab, Value::Number(40.0)).unwrap(), vec![0x0000, 0x4220]);
    assert!(encode(TagType::Int16, ByteOrder::Abcd, Value::Number(2.5)).is_err());
    assert!(encode(TagType::Uint16, ByteOrder::Abcd, Value::Number(-1.0)).is_err());
    assert!(encode(TagType::Float32, ByteOrder::Abcd, Value::Bool(true)).is_err());
}
