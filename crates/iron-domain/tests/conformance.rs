use iron_domain::decode::{decode, ByteOrder};
use iron_domain::expr::{expand, parse, Param, Type};
use iron_domain::path::Alias;
use iron_domain::poll::{exception_effect, next_due, plan, Isolation, Limits, Outcome, PlanError, Point, QualityTracker};
use iron_domain::publish::{PublishFilter, Published, Stamp};
use iron_domain::scaling::{convert, Scaling};
use iron_domain::sim::{parse_sim, seed as sim_seed, Generator};
use iron_domain::source::{parse_modbus, SourceError, Table};
use iron_domain::time::{Millis, Timestamp};
use iron_domain::{Quality, Sample, TagType, Value};
use iron_testkit::repo::vector;
use serde_json::Value as J;
use std::time::Duration;

fn quality(j: &J) -> Quality {
    match j.as_str() {
        None | Some("GOOD") => Quality::Good,
        Some("UNCERTAIN") => Quality::Uncertain,
        Some("BAD") => Quality::Bad,
        Some(other) => panic!("unknown quality {other}"),
    }
}

fn value(j: &J) -> Value {
    match j {
        J::Bool(b) => Value::Bool(*b),
        J::Number(n) => Value::Number(n.as_f64().unwrap()),
        other => panic!("not a value: {other}"),
    }
}

fn close(case: &J, got: f64, want: f64, label: &str) {
    let tol = case["tol"].as_f64().or(case["expect"]["tol"].as_f64()).unwrap_or(1e-6);
    assert!((got - want).abs() <= tol, "{label}: got {got}, want {want} (tol {tol})");
}

fn label(case: &J) -> String {
    case["name"].as_str().or(case["expr"].as_str()).or(case["template"].as_str()).map_or_else(|| case.to_string(), str::to_string)
}

fn inputs(case: &J) -> impl Fn(&str) -> Option<Sample> + '_ {
    move |name| {
        let i = case["inputs"].get(name)?;
        Some(Sample { value: value(&i["value"]), quality: quality(&i["quality"]) })
    }
}

#[test]
fn expressions_runtime() {
    let doc = vector("expressions.yaml");
    let cases = doc["runtime"].as_array().unwrap();
    assert!(cases.len() >= 18);
    for case in cases {
        let name = label(case);
        let expr = parse(case["expr"].as_str().unwrap()).unwrap_or_else(|e| panic!("{name}: {e}"));
        let get = inputs(case);
        expr.check(&|n| get(n).map(|s| if matches!(s.value, Value::Bool(_)) { Type::Bool } else { Type::Number }))
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let got = expr.evaluate(&get);
        let want = &case["expect"];
        if !want["quality"].is_null() {
            assert_eq!(got.quality, quality(&want["quality"]), "{name}");
        }
        match &want["value"] {
            J::Null => {}
            J::Bool(b) => assert_eq!(got.value, Some(Value::Bool(*b)), "{name}"),
            n => match got.value {
                Some(Value::Number(g)) => close(case, g, n.as_f64().unwrap(), &name),
                other => panic!("{name}: got {other:?}"),
            },
        }
        if got.quality == Quality::Bad {
            assert_eq!(got.value, None, "{name}: a BAD result carries no value");
        }
    }
}

#[test]
fn req_exp_008_suppression_vectors() {
    let doc = vector("expressions.yaml");
    for case in doc["suppression"].as_array().unwrap() {
        let expr = parse(case["expr"].as_str().unwrap()).unwrap();
        let want = case["expect"]["value"].as_bool().unwrap();
        assert_eq!(expr.suppresses(&inputs(case)), want, "{}", label(case));
    }
}

#[test]
fn req_exp_004_expressions_expansion() {
    let doc = vector("expressions.yaml");
    for case in doc["expansion"].as_array().unwrap() {
        let name = label(case);
        let params = |p: &str| match case["params"].get(p)? {
            J::String(s) => Some(Param::Text(s.clone())),
            J::Number(n) => Some(Param::Number { value: n.as_f64().unwrap(), int: n.is_i64() || n.is_u64(), written: None }),
            J::Bool(b) => Some(Param::Bool(*b)),
            other => panic!("{name}: bad param {other}"),
        };
        let got = expand(case["template"].as_str().unwrap(), &params);
        if case["expect_error"].as_bool() == Some(true) {
            let rejected = match &got {
                Err(_) => true,
                Ok(Param::Text(uri)) => parse_modbus(uri).is_err(),
                Ok(Param::Number { int, .. }) => !int,
                Ok(Param::Bool(_)) => false,
            };
            assert!(rejected, "{name}: expected a rejection, got {got:?}");
            continue;
        }
        match (&case["expect"], got.unwrap_or_else(|e| panic!("{name}: {e}"))) {
            (J::String(want), Param::Text(text)) => assert_eq!(&text, want, "{name}"),
            (J::Number(want), Param::Number { value, .. }) => {
                close(case, value, want.as_f64().unwrap(), &name);
            }
            (J::Bool(want), Param::Bool(got)) => assert_eq!(got, *want, "{name}"),
            (want, got) => panic!("{name}: want {want}, got {got:?}"),
        }
    }
}

#[test]
fn decode_modbus() {
    let doc = vector("decode.yaml");
    let cases = doc["modbus"].as_array().unwrap();
    assert!(cases.len() >= 11);
    for case in cases {
        let ty = TagType::parse(case["type"].as_str().unwrap()).unwrap();
        let order = case["order"].as_str().map_or(ByteOrder::Abcd, |o| ByteOrder::parse(o).unwrap());
        let regs: Vec<u16> = case["registers"].as_array().unwrap().iter().map(|r| u16::try_from(r.as_u64().unwrap()).unwrap()).collect();
        let bit = case["bit"].as_u64().map(|b| b as u8);
        let got = decode(ty, order, &regs, bit).unwrap();
        match (&case["expect"], got) {
            (J::Bool(w), Value::Bool(g)) => assert_eq!(g, *w, "{case}"),
            (w, Value::Number(g)) => close(case, g, w.as_f64().unwrap(), &case.to_string()),
            (w, g) => panic!("{case}: want {w}, got {g:?}"),
        }
    }
}

#[test]
fn req_tag_009_011_012_scaling_vectors() {
    let doc = vector("decode.yaml");
    let pair = |j: &J| (j[0].as_f64().unwrap(), j[1].as_f64().unwrap());
    for case in doc["scaling"].as_array().unwrap() {
        let scaling = (!case["scaling"].is_null())
            .then(|| Scaling { raw: pair(&case["scaling"]["raw"]), engineering: pair(&case["scaling"]["engineering"]) });
        let range = (!case["range"].is_null()).then(|| pair(&case["range"]));
        let (v, q) = convert(case["raw"].as_f64().unwrap(), scaling, range);
        close(case, v, case["expect"]["value"].as_f64().unwrap(), &label(case));
        assert_eq!(q, quality(&case["expect"]["quality"]), "{}", label(case));
    }
}

fn optional(j: &J) -> Option<Value> {
    (!j.is_null()).then(|| value(j))
}

#[test]
fn req_edg_001_to_004_018_019_publish_filter() {
    let doc = vector("publish.yaml");
    for case in doc["cases"].as_array().unwrap() {
        let cfg = &case["config"];
        let last = &case["last_published"];
        let ms = |j: &J| (j.as_f64().unwrap() * 1000.0).round() as i64;
        let at = |j: &J| Timestamp::from_epoch_ms(ms(j));
        let mut filter = PublishFilter {
            deadband: cfg["deadband"].as_f64().unwrap(),
            max_interval: Millis::from_ms(ms(&cfg["max_publish_interval"])),
            alarm_limits: cfg["alarm_limits"].as_array().map(|a| a.iter().map(|l| l.as_f64().unwrap()).collect()).unwrap_or_default(),
            last: Some(Published { at: at(&last["t"]), value: optional(&last["value"]), quality: quality(&last["quality"]) }),
        };
        for step in case["steps"].as_array().unwrap() {
            let t = at(&step["t"]);
            let got = filter.offer(t, optional(&step["value"]), quality(&step["quality"]));
            assert_eq!(got.is_some(), step["publish"].as_bool().unwrap(), "{}: step {step}", label(case));
            if let Some(stamp) = got {
                let want = if step["stamped"].is_null() { t } else { at(&step["stamped"]) };
                assert_eq!(stamp, Stamp { at: want, restamped: want != t }, "{}: step {step}", label(case));
            }
        }
    }
}

#[test]
fn req_drv_009_datasheet_address_notation_is_rejected() {
    use iron_domain::source::SourceError;
    assert_eq!(parse_modbus("modbus://10.0.0.5/holding/40001"), Err(SourceError::DatasheetNotation { suggested: 0 }));
    assert_eq!(parse_modbus("modbus://plc/holding/0x9C41").unwrap().address, 0x9C41);
    assert_eq!(parse_modbus("modbus://plc/holding/0x1000?bit=3").unwrap().bit, Some(3));
    assert!(parse_modbus("modbus://plc/holding/256.5").is_err());
    assert_eq!(parse_modbus("modbus://plc/holding/4x0001"), Err(SourceError::DatasheetNotation { suggested: 0 }));
    for bad in ["holding/0x+10", "holding/1?bit=+3", "holding/1?bit=1&bit=2", "coil/1?bit=1"] {
        assert!(parse_modbus(&format!("modbus://plc/{bad}")).is_err(), "{bad}");
    }
}

#[test]
fn size_is_bounded_for_nesting_and_flat_chains() {
    use iron_domain::expr::{ErrorKind, MAX_DEPTH, MAX_TOKENS};
    let nested = |n: usize| format!("{}1{}", "(".repeat(n), ")".repeat(n));
    assert!(parse(&nested(MAX_DEPTH)).is_ok(), "exactly {MAX_DEPTH} levels are allowed");
    assert_eq!(parse(&nested(MAX_DEPTH + 1)).unwrap_err().kind, ErrorKind::TooDeep);
    let chain = |terms: usize| vec!["1"; terms].join("+");
    let longest = parse(&chain(MAX_TOKENS / 2)).unwrap();
    assert_eq!(longest.check(&|_| None), Ok(Type::Number));
    assert_eq!(parse(&chain(5000)).unwrap_err().kind, ErrorKind::TooLong);
}

#[test]
fn req_exp_006_a_non_finite_operand_is_no_value() {
    let nan = |_: &str| Some(Sample { value: Value::Number(f64::NAN), quality: Quality::Good });
    for src in ["a.x", "max(a.x, 1)", "a.x + 1"] {
        let got = parse(src).unwrap().evaluate(&nan);
        assert_eq!((got.value, got.quality), (None, Quality::Bad), "{src}");
    }
}

#[test]
fn req_edg_001_to_004_the_first_sample_always_publishes() {
    let mut f = PublishFilter { deadband: 5.0, max_interval: Millis::from_mins(1), alarm_limits: vec![], last: None };
    assert!(f.offer(Timestamp::from_epoch_ms(0), Some(Value::Number(1.0)), Quality::Good).is_some());
    assert!(f.offer(Timestamp::from_epoch_ms(1), Some(Value::Number(1.0)), Quality::Good).is_none());
}

#[test]
fn req_exp_006_007_evaluation_is_total_for_generated_expressions() {
    const PIECES: [&str; 40] = [
        "a.x", "a.y", "a.b", "0", "1", "2.5", "0x10", "1000", "true", "false", "+", "-", "*", "/", "%", "==", "!=", "<", "<=", ">", ">=",
        "&&", "||", "!", "(", ")", ",", "abs(", "min(", "max(", "clamp(", "sqrt(", "pow(", "exp(", "ln(", "log10(", "if(", "round(",
        "floor(", "ceil(",
    ];
    const NUMS: [f64; 6] = [0.0, -1.0, 1e308, -1e308, 0.5, 1000.0];
    const QUALS: [Quality; 3] = [Quality::Good, Quality::Uncertain, Quality::Bad];
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let (mut parsed, mut evaluated) = (0, 0);
    for _ in 0..200_000 {
        let len = 1 + next(9);
        let src: Vec<&str> = (0..len).map(|_| PIECES[next(PIECES.len())]).collect();
        let Ok(expr) = parse(&src.join(" ")) else {
            continue;
        };
        parsed += 1;
        let (x, y, b) = (NUMS[next(6)], NUMS[next(6)], next(2) == 0);
        let (qx, qy, qb) = (QUALS[next(3)], QUALS[next(3)], QUALS[next(3)]);
        let get = |name: &str| match name {
            "a.x" => Some(Sample { value: Value::Number(x), quality: qx }),
            "a.y" => Some(Sample { value: Value::Number(y), quality: qy }),
            "a.b" => Some(Sample { value: Value::Bool(b), quality: qb }),
            _ => None,
        };
        let got = expr.evaluate(&get);
        let worst = expr.refs().iter().map(|n| get(n).unwrap().quality).fold(Quality::Good, Quality::worst);
        assert!(got.quality >= worst, "{src:?}");
        match got.value {
            Some(Value::Number(n)) => assert!(n.is_finite(), "{src:?} gave {n}"),
            Some(Value::Bool(_)) => {}
            None => assert_eq!(got.quality, Quality::Bad, "{src:?}"),
        }
        evaluated += usize::from(got.value.is_some());
    }
    assert!(parsed > 1_000 && evaluated > 500, "generator too weak: {parsed}/{evaluated}");
}

#[test]
fn req_alm_005_to_008_alarm_detection() {
    use iron_domain::alarm::{AlarmDef, Condition, Detector};
    let doc = vector("alarms.yaml");
    let cases = doc["cases"].as_array().unwrap();
    assert!(cases.len() >= 9);
    let ms = |j: &J| (j.as_f64().unwrap_or(0.0) * 1000.0).round() as i64;
    for case in cases {
        let (name, a) = (label(case), &case["alarm"]);
        let condition = match a["state"].as_bool() {
            Some(state) => Condition::State(state),
            None => AlarmDef::level(a["name"].as_str().unwrap(), a["limit"].as_f64().unwrap()).unwrap(),
        };
        let def = AlarmDef {
            condition,
            deadband: a["deadband"].as_f64().unwrap_or(0.0),
            on_delay: Millis::from_ms(ms(&a["on_delay"])),
            off_delay: Millis::from_ms(ms(&a["off_delay"])),
        };
        let mut detector = Detector::default();
        for step in case["steps"].as_array().unwrap() {
            let t = Timestamp::from_epoch_ms(ms(&step["t"]));
            let transitions = if step["poll"].as_bool() == Some(true) {
                [detector.poll(&def, t), None]
            } else {
                detector.update(&def, t, value(&step["value"]), quality(&step["quality"]))
            };
            assert_eq!(detector.active, step["active"].as_bool().unwrap(), "{name}: step {step}");
            if let Some(want) = step["transitions"].as_array() {
                let got: Vec<i64> = transitions.iter().flatten().map(|x| x.at.epoch_ms()).collect();
                assert_eq!(got, want.iter().map(&ms).collect::<Vec<_>>(), "{name}: step {step}");
            }
        }
    }
}

fn span(ms: u64) -> Millis {
    Millis::from_ms(i64::try_from(ms).unwrap())
}

fn ms(j: &J) -> u64 {
    u64::try_from(Millis::parse(j.as_str().unwrap()).unwrap().as_ms()).unwrap()
}

fn same(case: &J, got: Value, want: &J, label: &str) {
    match (want, got) {
        (J::Bool(w), Value::Bool(g)) => assert_eq!(g, *w, "{label}"),
        (w, Value::Number(g)) if w.is_number() => close(case, g, w.as_f64().unwrap(), label),
        (w, g) => panic!("{label}: want {w}, got {g:?}"),
    }
}

fn kind_of(generator: &Generator) -> Type {
    generator.kind().unwrap_or_else(|| generator.expression().unwrap().check(&|_| Some(Type::Number)).unwrap())
}

#[test]
fn req_drv_013_sim_source_grammar() {
    let doc = vector("sim.yaml");
    let cases = doc["parse"].as_array().unwrap();
    assert!(cases.len() >= 30);
    for case in cases {
        let source = case["source"].as_str().unwrap();
        match (parse_sim(source), case["kind"].as_str()) {
            (Ok(g), Some(kind)) => {
                let want = if kind == "bool" { Type::Bool } else { Type::Number };
                assert_eq!(kind_of(&g), want, "{source}");
            }
            (Err(SourceError::Syntax(_)), None) => assert_eq!(case["valid"], J::Bool(false), "{source}"),
            (got, _) => panic!("{source}: got {got:?}"),
        }
    }
}

#[test]
fn req_drv_015_sim_values_are_deterministic() {
    let doc = vector("sim.yaml");
    let cases = doc["samples"].as_array().unwrap();
    assert!(cases.len() >= 10);
    for case in cases {
        let name = label(case);
        let generator = Generator::parse(case["generator"].as_str().unwrap()).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let seed = sim_seed(case["tag"].as_str().unwrap());
        let scan = ms(&case["scan_rate"]);
        for point in case["expect"].as_array().unwrap() {
            let t = ms(&point["t"]);
            same(case, generator.value_at(span(t), span(scan), seed).unwrap(), &point["value"], &format!("{name} at {t}ms"));
        }
        let mut points: Vec<&J> = case["expect"].as_array().unwrap().iter().collect();
        points.sort_by_key(|p| ms(&p["t"]));
        let mut stepper = generator.stepper(span(scan), seed);
        for point in points {
            let t = ms(&point["t"]);
            for k in 0..=t / scan.max(1) {
                let stepped = stepper.value(k, &|_| None);
                assert_eq!(stepped, generator.value_at(span(k * scan), span(scan), seed), "{name}: stepper at sample {k}");
            }
            same(case, stepper.value(t / scan.max(1), &|_| None).unwrap(), &point["value"], &format!("{name}: stepper at {t}ms"));
        }
        let back = stepper.value(0, &|_| None);
        assert_eq!(back, generator.value_at(Millis::ZERO, span(scan), seed), "{name}: a stepper moved back starts over");
    }
}

#[test]
fn req_drv_035_process_generators_follow_their_inputs_deterministically() {
    let doc = vector("sim.yaml");
    let cases = doc["process"].as_array().unwrap();
    assert!(cases.len() >= 5);
    for case in cases {
        let name = label(case);
        let generator = Generator::parse(case["generator"].as_str().unwrap()).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let scan = ms(&case["scan_rate"]);
        let mut stepper = generator.stepper(span(scan), sim_seed(case["tag"].as_str().unwrap()));
        for step in case["steps"].as_array().unwrap() {
            let t = ms(&step["t"]);
            let read = |tag: &str| step["inputs"].get(tag).map(value);
            let got = stepper.value(t / scan, &read).unwrap_or_else(|| panic!("{name} at {t}ms: no value"));
            same(case, got, &step["value"], &format!("{name} at {t}ms"));
        }
    }
}

#[test]
fn req_drv_035_a_process_generator_without_a_value_yields_none_until_it_has_one() {
    let follow = Generator::parse("follow:a.x:10s").unwrap();
    let mut stepper = follow.stepper(span(1000), 0);
    assert_eq!(stepper.value(0, &|_| None), None);
    assert_eq!(stepper.value(1, &|_| Some(Value::Number(4.0))), Some(Value::Number(4.0)));
    assert_eq!(stepper.value(2, &|_| None), Some(Value::Number(4.0)));
}

#[test]
fn req_drv_038_ranks_put_every_generator_after_the_ones_it_reads() {
    use iron_domain::sim::ranks;
    assert_eq!(ranks(&[vec![1], vec![2], vec![], vec![0, 2]]), Ok(vec![2, 1, 0, 3]));
    assert_eq!(ranks(&[vec![], vec![]]), Ok(vec![0, 0]));
    assert_eq!(ranks(&[vec![1], vec![0], vec![]]), Err(vec![0, 1]));
    assert_eq!(ranks(&[vec![0]]), Err(vec![0]));
}

#[test]
fn req_drv_017_sim_value_is_held_as_the_tag_type() {
    let doc = vector("sim.yaml");
    let cases = doc["hold"].as_array().unwrap();
    assert!(cases.len() >= 10);
    for case in cases {
        let ty = TagType::parse(case["type"].as_str().unwrap()).unwrap();
        same(case, ty.hold(value(&case["value"])), &case["expect"], &case.to_string());
    }
}

#[test]
fn req_tag_014_durations_are_exact_and_have_one_syntax() {
    let doc = vector("sim.yaml");
    let cases = doc["durations"].as_array().unwrap();
    assert!(cases.len() >= 20);
    for case in cases {
        let text = case["text"].as_str().unwrap();
        assert_eq!(Millis::parse(text).map(Millis::as_ms), case["ms"].as_i64(), "{text}");
        if let Some(ms) = case["ms"].as_i64() {
            assert_eq!(Millis::parse(&Millis::from_ms(ms).text()), Some(Millis::from_ms(ms)), "{text}");
        }
    }
    let shown: Vec<String> = [0, 250, 1_000, 1_500, 60_000, 90_000, 3_600_000, 86_400_000].map(|ms| Millis::from_ms(ms).text()).to_vec();
    assert_eq!(shown, ["0s", "250ms", "1s", "1500ms", "1m", "90s", "1h", "1d"]);
}

fn table(j: &J) -> Table {
    match j.as_str() {
        Some("coil") => Table::Coil,
        Some("discrete") => Table::Discrete,
        Some("holding") => Table::Holding,
        Some("input") => Table::Input,
        other => panic!("unknown table {other:?}"),
    }
}

fn plan_points(case: &J) -> Vec<Point> {
    let mut points = Vec::new();
    for p in case["points"].as_array().unwrap() {
        let table = table(&p["table"]);
        let ty = TagType::parse(p["type"].as_str().unwrap()).unwrap();
        let width = if matches!(table, Table::Coil | Table::Discrete) { 1 } else { u16::try_from(ty.register_count()).unwrap() };
        let mut address = u16::try_from(p["address"].as_u64().unwrap()).unwrap();
        for _ in 0..p["count"].as_u64().unwrap_or(1) {
            points.push(Point { table, address, width, alone: p["alone"].as_bool().unwrap_or(false) });
            address = address.wrapping_add(width);
        }
    }
    points
}

#[test]
fn req_drv_002_003_004_020_021_polling_plan() {
    let doc = vector("polling.yaml");
    let cases = doc["plan"].as_array().unwrap();
    assert!(cases.len() >= 15);
    for case in cases {
        let name = label(case);
        let limits = Limits {
            max_block: u16::try_from(case["limits"]["max_block"].as_u64().unwrap()).unwrap(),
            max_gap: u16::try_from(case["limits"]["max_gap"].as_u64().unwrap()).unwrap(),
        };
        let got = plan(&plan_points(case), limits);
        if let Some(errors) = case["errors"].as_array() {
            let got = got.expect_err(&name);
            let got: Vec<(Option<u64>, &str)> = got
                .iter()
                .map(|e| match e {
                    PlanError::MaxBlock { .. } => (None, "max-block"),
                    PlanError::WiderThanBlock { point, .. } => (Some(*point as u64), "wider-than-block"),
                    PlanError::PastAddressSpace { point } => (Some(*point as u64), "past-address-space"),
                })
                .collect();
            let want: Vec<(Option<u64>, &str)> = errors.iter().map(|e| (e["point"].as_u64(), e["kind"].as_str().unwrap())).collect();
            assert_eq!(got, want, "{name}");
            continue;
        }
        let got = got.unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let want = case["expect"].as_array().unwrap();
        assert_eq!(got.len(), want.len(), "{name}: {got:?}");
        for (block, w) in got.iter().zip(want) {
            assert_eq!(block.table, table(&w["table"]), "{name}");
            assert_eq!(u64::from(block.start), w["start"].as_u64().unwrap(), "{name}");
            assert_eq!(u64::from(block.count), w["count"].as_u64().unwrap(), "{name}");
            if let Some(points) = w["points"].as_array() {
                let points: Vec<usize> = points.iter().map(|p| usize::try_from(p.as_u64().unwrap()).unwrap()).collect();
                assert_eq!(block.points, points, "{name}");
            }
        }
    }
}

#[test]
fn req_drv_005_polling_schedule() {
    let doc = vector("polling.yaml");
    let cases = doc["schedule"].as_array().unwrap();
    assert!(cases.len() >= 6);
    for case in cases {
        let ms = |j: &J| Duration::from_millis(j.as_u64().unwrap());
        let got = next_due(ms(&case["due"]), ms(&case["period"]), ms(&case["finished"]));
        assert_eq!(got.due, ms(&case["expect"]["due"]), "{case}");
        assert_eq!(u64::from(got.skipped), case["expect"]["skipped"].as_u64().unwrap(), "{case}");
    }
}

#[test]
fn req_edg_013_acquisition_quality() {
    let doc = vector("polling.yaml");
    let cases = doc["quality"].as_array().unwrap();
    assert!(cases.len() >= 5);
    for case in cases {
        let name = label(case);
        let mut tracker = QualityTracker::default();
        let got: Vec<Quality> = case["outcomes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| {
                let outcome = match o.as_str().unwrap() {
                    "value" => Outcome::Value(Value::Number(1.0)),
                    "uncertain" => Outcome::Uncertain(Value::Number(1.0)),
                    "refused" => Outcome::Refused,
                    "silent" => Outcome::Silent,
                    "exception" => Outcome::Exception(2),
                    "timeout" => Outcome::Timeout,
                    "unreachable" => Outcome::Unreachable,
                    "undecodable" => Outcome::Undecodable,
                    other => panic!("{name}: unknown outcome {other}"),
                };
                tracker.observe(&outcome)
            })
            .collect();
        let want: Vec<Quality> = case["expect"].as_array().unwrap().iter().map(quality).collect();
        assert_eq!(got, want, "{name}");
    }
}

#[test]
fn req_drv_022_exception_effects() {
    let doc = vector("polling.yaml");
    let cases = doc["exceptions"].as_array().unwrap();
    assert!(cases.len() >= 10);
    for case in cases {
        let code = u8::try_from(case["code"].as_u64().unwrap()).unwrap();
        let effect = exception_effect(code);
        let want = match case["outcome"].as_str().unwrap() {
            "exception" => Outcome::Exception(code),
            "timeout" => Outcome::Timeout,
            "unreachable" => Outcome::Unreachable,
            other => panic!("unknown outcome {other}"),
        };
        assert_eq!(effect.outcome, want, "{case}");
        assert_eq!(effect.isolate, case["isolate"].as_bool().unwrap(), "{case}");
    }
}

#[test]
fn req_drv_023_isolated_points_rejoin() {
    let doc = vector("polling.yaml");
    let cases = doc["isolation"].as_array().unwrap();
    assert!(cases.len() >= 5);
    for case in cases {
        let name = label(case);
        let mut isolation = Isolation::default();
        let mut got = Vec::new();
        for step in case["steps"].as_array().unwrap() {
            let step = step.as_str().unwrap();
            let (kind, times) = step.split_once('*').map_or((step, 1), |(k, n)| (k, n.parse().unwrap()));
            for _ in 0..times {
                match kind {
                    "isolate" => isolation.isolate(),
                    "clean" => isolation.read_alone(true),
                    "failed" => isolation.read_alone(false),
                    other => panic!("{name}: unknown step {other}"),
                }
            }
            got.push(isolation.alone());
        }
        let want: Vec<bool> = case["alone"].as_array().unwrap().iter().map(|b| b.as_bool().unwrap()).collect();
        assert_eq!(got, want, "{name}");
    }
}

#[test]
fn req_drv_019_literal_host_segments() {
    let doc = vector("polling.yaml");
    let cases = doc["host_segment"].as_array().unwrap();
    assert!(cases.len() >= 7);
    for case in cases {
        assert_eq!(Alias::of_host(case["host"].as_str().unwrap()).as_str(), case["segment"].as_str().unwrap(), "{case}");
    }
}

fn rule_def(r: &J) -> iron_domain::rule::RuleDef {
    use iron_domain::rule::{Condition, RuleDef, Trigger};
    use iron_domain::schedule::{At, Days, TimeOfDay, Window};
    let ms = |j: &J| (j.as_f64().unwrap_or(0.0) * 1000.0).round() as i64;
    let condition = |j: &J| Condition::parse(j.as_str().unwrap()).unwrap();
    let start = |j: &J| TimeOfDay::parse(j.as_str().unwrap()).unwrap();
    let end = |j: &J| TimeOfDay::parse_end(j.as_str().unwrap()).unwrap();
    let days = r.get("days").map_or(Days::EVERY, |d| Days::parse(d.as_str().unwrap()).unwrap());
    let trigger = match (r.get("when"), r.get("at")) {
        (Some(when), _) => Trigger::Condition { when: condition(when), until: r.get("until").map(condition) },
        (None, Some(at)) => Trigger::At(At { at: start(at), days }),
        (None, None) => Trigger::Window(Window { from: start(&r["from"]), to: end(&r["to"]), days }),
    };
    RuleDef {
        trigger,
        on_delay: Millis::from_ms(ms(&r["on_delay"])),
        off_delay: Millis::from_ms(ms(&r["off_delay"])),
        value: value(&r["value"]),
        release: r.get("release").map(value),
    }
}

fn local_time(j: &J) -> Option<iron_domain::schedule::LocalTime> {
    use iron_domain::schedule::{LocalTime, TimeOfDay};
    let text = j.as_str()?;
    let (date, time) = text.split_once('T').unwrap();
    let date: Vec<u32> = date.split('-').map(|n| n.parse().unwrap()).collect();
    let time: Vec<u32> = time.split(':').map(|n| n.parse().unwrap()).collect();
    let of_day = TimeOfDay::of_seconds(time[0] * 3600 + time[1] * 60 + time[2]).unwrap();
    Some(LocalTime::new(i64::from(date[0]), date[1], date[2], of_day))
}

fn rule_cases(requirement: &str) -> usize {
    use iron_domain::rule::{Now, RuleState};
    use std::collections::HashMap;
    let doc = vector("rules.yaml");
    let cases: Vec<&J> = doc["cases"].as_array().unwrap().iter().filter(|c| c["requirement"] == requirement).collect();
    let ms = |j: &J| (j.as_f64().unwrap_or(0.0) * 1000.0).round() as i64;
    for case in &cases {
        let (name, def) = (label(case), rule_def(&case["rule"]));
        let mut state = RuleState::default();
        let mut inputs: HashMap<String, Sample> = HashMap::new();
        for step in case["steps"].as_array().unwrap() {
            if let Some(given) = step.get("inputs") {
                inputs = given
                    .as_object()
                    .unwrap()
                    .iter()
                    .map(|(tag, i)| {
                        let sample = match i.get("value") {
                            Some(v) => Sample { value: value(v), quality: quality(&i["quality"]) },
                            None => Sample { value: value(i), quality: Quality::Good },
                        };
                        (tag.clone(), sample)
                    })
                    .collect();
            }
            let now = Now { at: Timestamp::from_epoch_ms(ms(&step["t"])), local: local_time(&step["local"]) };
            let sent = state.step(&def, now, &|tag| inputs.get(tag).copied());
            assert_eq!(state.active(), step["active"].as_bool().unwrap(), "{name}: step {step}");
            let expected: Vec<Value> = match step.get("sends") {
                None => Vec::new(),
                Some(J::Array(values)) => values.iter().map(value).collect(),
                Some(one) => vec![value(one)],
            };
            assert_eq!(sent, expected, "{name}: step {step}");
        }
    }
    cases.len()
}

#[test]
fn req_cmd_019_rule_evaluation() {
    assert!(rule_cases("REQ-CMD-019") >= 10);
}

#[test]
fn req_cmd_024_a_schedule_fires_once_at_its_boundary_and_follows_the_local_clock_through_dst() {
    assert!(rule_cases("REQ-CMD-024") >= 11);
}

#[test]
fn req_cmd_025_an_untrusted_clock_or_a_restart_never_fires_a_missed_at_and_a_window_reasserts_once() {
    assert!(rule_cases("REQ-CMD-025") >= 6);
}
