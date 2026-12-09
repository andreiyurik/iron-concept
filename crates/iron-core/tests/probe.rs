use iron_core::ops::{self, Context, Scope};
use iron_domain::probe::{Answer, Job, Scan, Scanner, Target};
use iron_testkit::dir::TempDir;
use serde_json::{json, Map, Value as Json};

const RAW_WORD: u16 = 0x0102;

fn level_device(_: &Target, job: Job) -> Scan {
    let mut scanner = Scanner::new(job);
    while let Some(request) = scanner.next_request() {
        scanner.answer(request, Answer::Registers(vec![RAW_WORD; usize::from(request.count)]));
    }
    scanner.finish()
}

fn project() -> TempDir {
    let dir = TempDir::new("core-probe");
    std::fs::create_dir_all(dir.join("config/tags")).unwrap();
    std::fs::write(dir.join("config/connections.yaml"), "dev:\n  host: 127.0.0.1\n").unwrap();
    std::fs::write(
        dir.join("config/tags/tank.yaml"),
        "tank:\n  level:\n    source: modbus://dev/holding/7\n    type: uint16\n    unit: \"%\"\n    range: [0, 100]\n    scaling: { raw: [0, 1000], engineering: [0, 100] }\n",
    )
    .unwrap();
    dir
}

fn probe(dir: &TempDir, args: &Json) -> ops::Outcome {
    let op = ops::find("probe").unwrap();
    let context = Context::new(Scope::Project(dir.path()), Some(level_device));
    let args: Map<String, Json> = args.as_object().unwrap().clone();
    ops::run(op, &context, &args).unwrap()
}

#[test]
fn req_fld_004_a_configured_tag_is_ranked_in_engineering_units_through_its_scaling() {
    let dir = project();
    let outcome = probe(&dir, &json!({ "host": "dev", "expect": "tank.level=51.3" }));
    let pair = &outcome.json["pair"];
    assert_eq!(pair["registers"], json!([RAW_WORD]));
    assert_eq!(pair["best"]["order"], "BADC", "{pair:#}");
    assert!((pair["best"]["value"].as_f64().unwrap() - 51.3).abs() < 1e-9, "{pair:#}");
    assert_eq!(pair["candidates"][1]["value"], 25.8);
    assert_eq!(pair["snippet"], "source: modbus://dev/holding/7?order=BADC\ntype: uint16\n");
}

#[test]
fn req_fld_005_write_puts_the_scaled_match_s_order_on_the_tag_source() {
    let dir = project();
    let outcome = probe(&dir, &json!({ "host": "dev", "expect": "tank.level=51.3", "write": true }));
    assert!(outcome.ok, "{}", outcome.text);
    assert_eq!(outcome.json["written"], json!(["config/tags/tank.yaml"]));
    let written = std::fs::read_to_string(dir.join("config/tags/tank.yaml")).unwrap();
    assert!(written.contains("modbus://dev/holding/7?order=BADC"), "{written}");
}

#[test]
fn a_tag_on_another_host_names_the_probe_to_run_and_a_build_without_a_device_says_so() {
    let dir = project();
    let op = ops::find("probe").unwrap();
    let context = Context::new(Scope::Project(dir.path()), Some(level_device));
    let args = |v: Json| v.as_object().unwrap().clone();
    let other = ops::run(op, &context, &args(json!({ "host": "elsewhere", "expect": "tank.level=1" }))).unwrap_err();
    assert!(other.contains("iron probe dev --expect tank.level=VALUE"), "{other}");
    let none = ops::run(op, &Context::new(Scope::Project(dir.path()), None), &args(json!({ "host": "dev" }))).unwrap_err();
    assert!(none.contains("no device access"), "{none}");
}
