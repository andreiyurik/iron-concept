use iron_config::{validate, Files, Severity};
use std::collections::BTreeSet;
use std::path::PathBuf;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn req_alm_004_drv_014_028_exp_001_002_005_rws_002_tag_002_to_007_015_validate_vectors() {
    let src = std::fs::read_to_string(repo().join("conformance/validate.yaml")).unwrap();
    let (root, problems) = iron_config::yaml::parse(&src);
    assert!(problems.iter().all(|p| !p.syntax), "{problems:?}");
    let root = root.unwrap();
    let cases = root.get("cases").unwrap().items().unwrap();
    assert!(cases.len() >= 16, "expected at least 16 cases, found {}", cases.len());
    for case in cases {
        let name = case.get("name").unwrap().as_str().unwrap();
        let files: Files =
            case.get("files").unwrap().entries().unwrap().iter().map(|e| (e.key.clone(), e.value.as_str().unwrap().to_string())).collect();
        let report = validate(&files);
        let got: BTreeSet<(String, String)> = report
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| (d.location.path.clone(), d.requirement.unwrap_or("-").to_string()))
            .collect();
        let want: BTreeSet<(String, String)> = case
            .get("expect")
            .unwrap()
            .items()
            .unwrap_or_default()
            .iter()
            .map(|e| {
                assert_eq!(e.get("severity").unwrap().as_str(), Some("error"), "{name}");
                let field = |k: &str| e.get(k).and_then(|v| v.as_str()).unwrap_or("-").to_string();
                (field("path"), field("requirement"))
            })
            .collect();
        assert_eq!(got, want, "case '{name}':\n{:#?}", report.diagnostics);
    }
}

#[test]
fn greenhouse_example_is_valid() {
    let files = iron_config::load(&repo().join("examples/greenhouse")).unwrap();
    let report = validate(&files);
    assert!(report.is_valid(), "{:#?}", report.diagnostics);
    assert_eq!((report.tags, report.commands), (15, 1));
    assert!(report.diagnostics.is_empty(), "no warnings expected: {:#?}", report.diagnostics);
}

#[test]
fn req_alm_001_an_alarm_cannot_carry_an_action() {
    let mut files = Files::new();
    files.insert(
        "config/tags/a.yaml".into(),
        "a:\n  t:\n    source: \"modbus://h/holding/0\"\n    type: float32\n    unit: C\n    range: [0, 9]\n    alarms:\n      high: { limit: 5, priority: 1, message: m, action: stop }\n".into(),
    );
    let report = validate(&files);
    let codes: Vec<_> = report.diagnostics.iter().map(|d| (d.code, d.requirement)).collect();
    assert_eq!(codes, vec![("IRON-E043", Some("REQ-ALM-001"))]);
}

fn tags(body: &str) -> iron_config::Report {
    validate(&Files::from([("config/tags/a.yaml".to_string(), body.to_string())]))
}

#[test]
fn req_exp_003_cycles_are_found_in_linear_time_and_named_in_order() {
    let leaf = |n: &str| format!("  {n}: {{ source: \"sim://walk:5:1\", type: float32, unit: u, range: [0, 9] }}\n");
    let derived = |n: &str, e: &str| format!("  {n}: {{ derived: \"{e}\", type: float32, unit: u, range: [0, 9] }}\n");
    let mut dag = format!("z:\n{}{}", leaf("x0"), leaf("y0"));
    for i in 1..200 {
        dag += &derived(&format!("x{i}"), &format!("z.x{} + z.y{}", i - 1, i - 1));
        dag += &derived(&format!("y{i}"), &format!("z.x{} - z.y{}", i - 1, i - 1));
    }
    assert!(tags(&dag).is_valid());

    let ring = [("a", "z.c + 1"), ("b", "z.a + 1"), ("c", "z.b + 1"), ("s", "z.s + 1")];
    let report = tags(&format!("z:\n{}", ring.map(|(n, e)| derived(n, e)).concat()));
    let messages: Vec<&str> = report.diagnostics.iter().map(|d| d.message.as_str()).collect();
    assert_eq!(messages, ["derived tags depend on each other: z.a → z.c → z.b → z.a", "derived tags depend on each other: z.s → z.s"]);
}

#[test]
fn req_drv_030_simulate_is_parsed_beside_the_source_and_misplaced_ones_are_iron_e026() {
    let text = "a:\n  t: { source: \"modbus://h/holding/0\", simulate: \"walk:24:0.5:18:32\", type: float32, unit: C, range: [0, 50] }\n  d: { derived: \"a.t\", simulate: \"sine:0:1:1s\", type: float32, unit: C, range: [0, 50] }\n";
    let files: Files = [("config/tags/a.yaml".to_string(), text.to_string())].into();
    let checked = iron_config::check(&files);
    let codes: Vec<&str> = checked.report.diagnostics.iter().map(|d| d.code).collect();
    assert_eq!(codes, ["IRON-E026"], "{:#?}", checked.report.diagnostics);
    let tag = &checked.project.tags["a.t"];
    assert!(matches!(tag.source, Some(iron_config::model::Source::Modbus(_))), "the device source stays the source");
    assert_eq!(tag.simulate, Some(iron_domain::sim::Generator::parse("walk:24:0.5:18:32").unwrap()));
}

#[test]
fn a_derived_tag_may_be_named_like_a_field() {
    let report = tags("z:\n  suppressed_when: { derived: \"z.suppressed_when + 1\", type: float32, unit: u, range: [0, 9] }\n");
    assert_eq!(report.diagnostics[0].location.path, "z.suppressed_when.derived");
    assert_eq!(report.diagnostics[0].requirement, Some("REQ-EXP-003"));
}

#[test]
fn malformed_values_are_reported_not_defaulted() {
    let alarms = "      high: { limit: 5, priority: 1, message: m, deadband: abc, adjustable: maybe }\n      low: { limit: 2, priority: 2, message: m, deadband: -3 }\n";
    let report = tags(&format!(
        "z:\n  t:\n    source: \"sim://sine:0:10:60s\"\n    type: float32\n    unit: C\n    range: [0, 10]\n    alarms:\n{alarms}"
    ));
    let paths: Vec<&str> = report.diagnostics.iter().map(|d| d.location.path.as_str()).collect();
    assert_eq!(paths, ["z.t.alarms.high.deadband", "z.t.alarms.high.adjustable", "z.t.alarms.low.deadband"]);

    let files = Files::from([
        ("config/tags/a.yaml".to_string(), "z:\n  t: { source: \"sim://cycle:10s:false:true\", type: bool }\n".to_string()),
        ("config/commands/c.yaml".to_string(), "q: 5\n_s:\n  x: { target: \"modbus://h/coil/2\", type: bool }\n".to_string()),
        (
            "config/connections.yaml".to_string(),
            "plc_01:\n  host: 10.0.0.1\n  prot: 502\n  port: abc\n  max_block: 9999\nplc_03: 5\n".to_string(),
        ),
    ]);
    let paths: Vec<String> = validate(&files).diagnostics.iter().map(|d| d.location.path.clone()).collect();
    assert_eq!(paths, ["q", "_s", "plc_01.prot", "plc_01.port", "plc_01.max_block", "plc_03"]);
}

#[test]
fn req_his_013_014_historian_retention_is_loaded_with_defaults_and_checked() {
    use iron_domain::history::{Keep, Retention, DAY_MS};
    let mut files = Files::new();
    files
        .insert("config/tags/a.yaml".into(), "a:\n  t: { source: \"sim://sine:0:1:10s\", type: float32, unit: C, range: [0, 1] }\n".into());
    let without = iron_config::check(&files);
    assert!(without.report.diagnostics.is_empty(), "{:#?}", without.report.diagnostics);
    assert_eq!(without.project.historian, Retention::default());

    files.insert("config/historian.yaml".into(), "retention:\n  raw: 30d\n  aggregates_5m: 100d\n".into());
    let with = iron_config::check(&files);
    assert_eq!(with.project.historian.raw, Keep::For(30 * DAY_MS));
    assert_eq!(with.project.historian.aggregates_1m, Retention::default().aggregates_1m);
    assert!(with.report.is_valid());
    let warnings: Vec<_> =
        with.report.diagnostics.iter().map(|d| (d.code, d.severity, d.location.path.as_str(), d.location.line)).collect();
    assert_eq!(warnings, vec![("IRON-W002", Severity::Warning, "retention.aggregates_5m", 3)]);

    let paths = |text: &str| {
        let mut files = files.clone();
        files.insert("config/historian.yaml".into(), text.into());
        let checked = iron_config::check(&files);
        let found: Vec<(String, Severity)> = checked.report.diagnostics.iter().map(|d| (d.location.path.clone(), d.severity)).collect();
        (found, checked.project.historian)
    };
    let (found, retention) = paths("retention:\n");
    assert!(found.is_empty(), "{found:?}");
    assert_eq!(retention, Retention::default());
    let (found, _) =
        paths("retention:\n  aggregates_1m: 3000d\n  aggregates_5m: forever\n  aggregates_1h: forever\n  aggregates_1d: 2000d\n");
    assert_eq!(found, vec![("retention.aggregates_1d".to_string(), Severity::Warning)]);
    let (found, _) = paths("retention:\n  aggregates_1m: 1000d\n  aggregates_5m: 5y\n");
    assert_eq!(found, vec![("retention.aggregates_5m".to_string(), Severity::Error)]);
}

#[test]
fn req_ntf_001_002_notification_configuration_becomes_the_model_and_refuses_secrets() {
    use iron_config::model::{Liveness, Notifications, Recipient, Step, DEFAULT_ALIVE_EVERY_MS};
    let mut files = Files::new();
    assert_eq!(iron_config::check(&files).project.notifications, None);
    files.insert(
        "config/notifications.yaml".into(),
        "recipients:\n  op:\n    telegram: 42\n  boss:\n    telegram: -100777\npolicies:\n  critical:\n    - notify: [op]\n    - after: 5m\n      notify: [boss]\n  low:\n    - after: 1h\n      notify: [op]\nliveness:\n  notify: [op]\n  ping_every: 1m\n".into(),
    );
    let checked = iron_config::check(&files);
    assert!(checked.report.diagnostics.is_empty(), "{:#?}", checked.report.diagnostics);
    let recipient = |address: &str| Recipient { channel: "telegram".into(), address: address.into() };
    let want = Notifications {
        recipients: [("boss".to_string(), recipient("-100777")), ("op".to_string(), recipient("42"))].into(),
        policies: [
            (1, vec![Step { after_ms: 0, notify: vec!["op".into()] }, Step { after_ms: 300_000, notify: vec!["boss".into()] }]),
            (4, vec![Step { after_ms: 3_600_000, notify: vec!["op".into()] }]),
        ]
        .into(),
        liveness: Liveness { every_ms: DEFAULT_ALIVE_EVERY_MS, notify: vec!["op".into()], ping_every_ms: 60_000 },
        link: None,
    };
    assert_eq!(checked.project.notifications, Some(want));

    files.insert("config/notifications.yaml".into(), "recipients:\n  op:\n    telegram: 42\n    token: \"123:secret\"\n".into());
    let report = validate(&files);
    let secret: Vec<_> = report.diagnostics.iter().map(|d| (d.code, d.location.path.as_str(), d.requirement)).collect();
    assert_eq!(secret, vec![("IRON-E091", "recipients.op.token", Some("REQ-NTF-002"))]);
    assert!(report.diagnostics[0].hint.contains("IRON_TELEGRAM_TOKEN"));
    assert!(!report.text().contains("123:secret"), "the refused secret is not echoed back");
}

#[test]
fn req_agt_006_a_declaration_carries_its_position_its_fields_as_written_and_the_defaults_it_took() {
    use iron_config::model::{Defaulted, Position};
    use iron_config::yaml::Value;
    let mut files = Files::new();
    files.insert(
        "config/tags/a.yaml".into(),
        "# header\na:\n  t:\n    source: \"modbus://h/holding/0\"\n    type: float32\n    unit: C\n    range: [0, 9]\n    signal: TT-101\n    alarms:\n      high: { limit: 5, priority: 1, message: m }\n".into(),
    );
    let project = iron_config::check(&files).project;
    let tag = &project.tags["a.t"];
    assert_eq!((tag.scan_rate_ms, tag.deadband, tag.signal.as_deref()), (1_000, 0.0, Some("TT-101")));
    assert!(tag.alarm_info["high"].adjustable);
    let declared = &project.declared.tags["a.t"];
    assert_eq!(declared.at, Position { file: "config/tags/a.yaml".into(), line: 3, col: 3 });
    let keys: Vec<&str> = declared.written.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, ["source", "type", "unit", "range", "signal", "alarms"]);
    let raw = |t: &str| Value::Raw(t.into());
    let field = |f: &str| f.split('.').map(str::to_string).collect::<Vec<_>>();
    assert_eq!(
        declared.defaults,
        vec![
            Defaulted { field: field("alarms.high.adjustable"), value: raw("true") },
            Defaulted { field: field("scan_rate"), value: raw("1s") },
            Defaulted { field: field("deadband"), value: raw("0") },
        ]
    );
    let effective = declared.effective();
    let alarms = effective.iter().find(|(k, _)| k == "alarms").map(|(_, v)| v.clone());
    let Some(Value::Map(alarms)) = alarms else { panic!("{effective:?}") };
    let Value::Map(high) = &alarms[0].1 else { panic!("{alarms:?}") };
    assert_eq!(high.last(), Some(&("adjustable".to_string(), raw("true"))));
    assert_eq!(effective[effective.len() - 2..], [("scan_rate".to_string(), raw("1s")), ("deadband".to_string(), raw("0"))]);
}
