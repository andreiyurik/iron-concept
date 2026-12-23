use iron_core::ops::{self, Context, EquipmentChanges, Scope};
use iron_domain::probe::{Answer, Job, Scan, Scanner, Target};
use iron_testkit::dir::TempDir;
use serde_json::{json, Map, Value as Json};

const RAW_WORD: u16 = 0x0102;

const ACCEPTED: EquipmentChanges = EquipmentChanges::AcceptedBy(|_| ops::Answer::Accepted);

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

fn probe(dir: &TempDir, args: &Json, equipment: EquipmentChanges) -> ops::Outcome {
    let op = ops::find("probe").unwrap();
    let context = Context::new(Scope::Project(dir.path()), Some(level_device), equipment);
    let args: Map<String, Json> = args.as_object().unwrap().clone();
    ops::run(op, &context, &args).unwrap()
}

#[test]
fn req_fld_004_a_configured_tag_is_ranked_in_engineering_units_through_its_scaling() {
    let dir = project();
    let outcome = probe(&dir, &json!({ "host": "dev", "expect": "tank.level=51.3" }), ACCEPTED);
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
    let outcome = probe(&dir, &json!({ "host": "dev", "expect": "tank.level=51.3", "write": true }), ACCEPTED);
    assert!(outcome.ok, "{}", outcome.text);
    assert_eq!(outcome.json["written"], json!(["config/tags/tank.yaml"]));
    let written = std::fs::read_to_string(dir.join("config/tags/tank.yaml")).unwrap();
    assert!(written.contains("modbus://dev/holding/7?order=BADC"), "{written}");
}

#[test]
fn a_tag_on_another_host_names_the_probe_to_run_and_a_build_without_a_device_says_so() {
    let dir = project();
    let op = ops::find("probe").unwrap();
    let context = Context::new(Scope::Project(dir.path()), Some(level_device), ACCEPTED);
    let args = |v: Json| v.as_object().unwrap().clone();
    let other = ops::run(op, &context, &args(json!({ "host": "elsewhere", "expect": "tank.level=1" }))).unwrap_err();
    assert!(other.contains("iron probe dev --expect tank.level=VALUE"), "{other}");
    let none = ops::run(op, &Context::new(Scope::Project(dir.path()), None, ACCEPTED), &args(json!({ "host": "dev" }))).unwrap_err();
    assert!(none.contains("no device access"), "{none}");
}

#[test]
fn req_fld_003_a_word_that_is_no_connection_and_no_host_names_the_file_and_the_closest_connection() {
    let dir = project();
    std::fs::write(dir.join("config/connections.yaml"), "sensor_1: { host: 127.0.0.1 }\nboiler: { host: 127.0.0.1 }\n").unwrap();
    let context = Context::new(Scope::Project(dir.path()), Some(level_device), ACCEPTED);
    let run = |host: &str| ops::run(ops::find("probe").unwrap(), &context, json!({ "host": host }).as_object().unwrap());
    let near = run("sensor_9").unwrap_err();
    assert!(near.contains("config/connections.yaml has no connection 'sensor_9'") && near.contains("did you mean sensor_1?"), "{near}");
    let far = run("no_such_device").unwrap_err();
    assert!(far.contains("no connection 'no_such_device'") && far.contains("192.168.1.50") && !far.contains("did you mean"), "{far}");
    let elsewhere = TempDir::new("core-probe-no-project");
    let nowhere = Context::new(Scope::Project(elsewhere.path()), Some(level_device), ACCEPTED);
    let lost = ops::run(ops::find("probe").unwrap(), &nowhere, json!({ "host": "sensor_9" }).as_object().unwrap()).unwrap_err();
    assert!(lost.contains("no connections here") && !lost.contains("connections.yaml"), "{lost}");
    for host in ["sensor_1", "localhost", "127.0.0.1", "127.0.0.1:1502", "plc.invalid"] {
        assert!(run(host).is_ok(), "{host}");
    }
}

#[test]
fn req_agt_019_a_byte_order_a_rule_depends_on_is_left_to_a_person() {
    let dir = project();
    std::fs::create_dir_all(dir.join("config/commands")).unwrap();
    let command = "tank:\n  drain:\n    target: modbus://dev/coil/1\n    type: bool\n    protection: \"overflow pipe\"\n    rules:\n      full: { when: \"tank.level > 90\", until: \"tank.level < 80\", value: true, release: false }\n";
    std::fs::write(dir.join("config/commands/tank.yaml"), command).unwrap();
    let args = json!({ "host": "dev", "expect": "tank.level=51.3", "write": true });
    let outcome = probe(&dir, &args, EquipmentChanges::LeftToAPerson);
    assert_eq!((&outcome.json["status"], &outcome.json["written"]), (&json!("needs_person"), &json!([])), "{}", outcome.text);
    assert_eq!(outcome.json["equipment"][0]["commands"], json!(["tank.drain"]));
    assert_eq!(outcome.json["apply"], "iron probe dev --expect tank.level=51.3 --write");
    assert!(!std::fs::read_to_string(dir.join("config/tags/tank.yaml")).unwrap().contains("order="));
}

#[test]
fn req_fld_003_a_probe_of_a_serial_device_goes_through_its_connection_and_names_port_and_unit() {
    let dir = project();
    std::fs::write(dir.join("config/connections.yaml"), "dev: { serial: /dev/ttyUSB7, parity: even, unit: 4 }\n").unwrap();
    let outcome = probe(&dir, &json!({ "host": "dev", "at": "holding/7", "expect": "51.3" }), ACCEPTED);
    let target = json!({ "serial": "/dev/ttyUSB7", "baud": 9600, "parity": "even", "stop_bits": 1, "unit": 4 });
    assert_eq!(outcome.json["target"], target);
    assert!(outcome.json["notice"].as_str().unwrap().contains("/dev/ttyUSB7 (9600 8E1), unit 4"), "{}", outcome.json);
    let refused = |args: Json| {
        let context = Context::new(Scope::Project(dir.path()), Some(level_device), ACCEPTED);
        ops::run(ops::find("probe").unwrap(), &context, args.as_object().unwrap()).unwrap_err()
    };
    assert!(refused(json!({ "host": "/dev/ttyUSB7" })).contains("meter_1: { serial: /dev/ttyUSB7"));
    assert!(refused(json!({ "host": "dev", "unit_id": "0" })).contains("broadcast"));
}
