use iron_config::{validate, Files, Severity};
use iron_testkit::repo;
use std::collections::BTreeSet;

#[test]
fn req_alm_004_cfg_012_013_cmd_012_022_027_030_033_drv_001_014_028_034_036_037_038_exp_001_002_005_rws_002_sec_006_tag_002_to_007_015_vis_008_to_012_validate_vectors(
) {
    let src = std::fs::read_to_string(repo::path("conformance/validate.yaml")).unwrap();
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
        if let Some(warnings) = case.get("warnings") {
            let want: Vec<&str> = warnings.items().unwrap_or_default().iter().filter_map(|w| w.as_str()).collect();
            let warned = report.diagnostics.iter().filter(|d| d.severity == Severity::Warning);
            let got: Vec<&str> = warned.map(|d| d.location.path.as_str()).collect();
            assert_eq!(got, want, "case '{name}':\n{:#?}", report.diagnostics);
        }
    }
}

#[test]
fn greenhouse_example_is_valid() {
    let files = iron_config::load(&repo::path("examples/greenhouse")).unwrap();
    let report = validate(&files);
    assert!(report.is_valid(), "{:#?}", report.diagnostics);
    assert_eq!((report.tags, report.commands), (15, 2));
    assert!(report.diagnostics.is_empty(), "no warnings expected: {:#?}", report.diagnostics);
}

#[test]
fn req_cmd_022_a_command_driven_by_rules_without_protection_is_warned() {
    let command = |protection: &str| {
        let mut files = Files::new();
        files.insert(
            "config/tags/t.yaml".into(),
            "zone:\n  temp: { source: \"modbus://plc/holding/0\", type: float32, unit: C, range: [0, 60] }\n".into(),
        );
        let source = format!("site:\n  vent:\n    target: \"modbus://plc/holding/0x0010\"\n    type: float32\n    unit: C\n{protection}    rules:\n      hot: {{ when: \"zone.temp > 28\", value: 50 }}\n");
        files.insert("config/commands/c.yaml".into(), source);
        validate(&files).diagnostics.iter().map(|d| (d.code, d.location.path.clone())).collect::<Vec<_>>()
    };
    assert_eq!(command(""), vec![("IRON-W004", "site.vent.rules".to_string())]);
    assert_eq!(command("    protection: \"  \"\n"), vec![("IRON-W004", "site.vent.rules".to_string())]);
    assert_eq!(command("    protection: \"end-stops\"\n"), vec![]);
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
    assert!(matches!(tag.source, Some(iron_config::model::Source::Device(_))), "the device source stays the source");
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
    use iron_domain::history::{Keep, Retention};
    use iron_domain::time::Millis;
    let mut files = Files::new();
    files
        .insert("config/tags/a.yaml".into(), "a:\n  t: { source: \"sim://sine:0:1:10s\", type: float32, unit: C, range: [0, 1] }\n".into());
    let without = iron_config::check(&files);
    assert!(without.report.diagnostics.is_empty(), "{:#?}", without.report.diagnostics);
    assert_eq!(without.project.historian, Retention::default());

    files.insert("config/historian.yaml".into(), "retention:\n  raw: 30d\n  aggregates_5m: 60d\n".into());
    let with = iron_config::check(&files);
    assert_eq!(with.project.historian.raw, Keep::For(Millis::from_days(30)));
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
    use iron_config::model::{Liveness, Notifications, Recipient, Step, DEFAULT_ALIVE_EVERY};
    use iron_domain::time::Millis;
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
            (
                1,
                vec![
                    Step { after: Millis::ZERO, notify: vec!["op".into()] },
                    Step { after: Millis::from_mins(5), notify: vec!["boss".into()] },
                ],
            ),
            (4, vec![Step { after: Millis::from_hours(1), notify: vec!["op".into()] }]),
        ]
        .into(),
        liveness: Liveness { every: DEFAULT_ALIVE_EVERY, notify: vec!["op".into()], ping_every: Millis::from_mins(1) },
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
    use iron_config::model::{Field, Position};
    use iron_config::yaml::{Member, Value};
    use iron_domain::time::Millis;
    let member = |k: &str, v: Value| Member { key: k.to_string(), value: v };
    let mut files = Files::new();
    files.insert(
        "config/tags/a.yaml".into(),
        "# header\na:\n  t:\n    source: \"modbus://h/holding/0\"\n    type: float32\n    unit: C\n    range: [0, 9]\n    signal: TT-101\n    alarms:\n      high: { limit: 5, priority: 1, message: m, on_delay: 2s }\n  d:\n    derived: \"a.t * 2\"\n    type: float32\n    unit: C\n    range: [0, 18]\n".into(),
    );
    files.insert("config/connections.yaml".into(), "h:\n  host: 10.0.0.5\n  timeout: 2s\n".into());
    let checked = iron_config::check(&files);
    assert!(checked.report.is_valid(), "{}", checked.report.text());
    let project = checked.project;
    let tag = &project.tags["a.t"];
    assert_eq!((tag.scan_rate, tag.deadband, tag.signal.as_deref()), (Some(Millis::from_secs(1)), 0.0, Some("TT-101")));
    assert_eq!(project.tags["a.d"].scan_rate, None);
    assert!(tag.alarm_info["high"].adjustable);
    let high = &tag.alarms[0].def;
    assert_eq!((high.on_delay, high.off_delay, high.deadband), (Millis::from_secs(2), Millis::ZERO, 0.0));
    let declared = &project.declared.tags["a.t"];
    assert_eq!(declared.at(), &Position { file: "config/tags/a.yaml".into(), line: 3, col: 3 });
    let keys: Vec<&str> = declared.written().iter().map(|m| m.key.as_str()).collect();
    assert_eq!(keys, ["source", "type", "unit", "range", "signal", "alarms"]);
    let raw = |t: &str| Value::Raw(t.into());
    let in_high = |field| Field::InAlarm { alarm: "high".into(), field };
    assert_eq!(
        declared.defaulted(),
        [in_high("adjustable"), in_high("off_delay"), in_high("deadband"), Field::Direct("scan_rate"), Field::Direct("deadband")]
    );
    let effective = declared.effective();
    let alarms = effective.iter().find(|m| m.key == "alarms").map(|m| m.value.clone());
    let Some(Value::Map(alarms)) = alarms else { panic!("{effective:?}") };
    let Value::Map(high) = &alarms[0].value else { panic!("{alarms:?}") };
    let tail: Vec<Member> = [("adjustable", "true"), ("off_delay", "0s"), ("deadband", "0")].map(|(k, v)| member(k, raw(v))).to_vec();
    assert_eq!(high[high.len() - 3..], tail[..]);
    assert_eq!(effective[effective.len() - 2..], [member("scan_rate", raw("1s")), member("deadband", raw("0"))]);
    let derived = &project.declared.tags["a.d"];
    assert_eq!(derived.defaulted(), [Field::Direct("deadband")]);
    let connection = &project.declared.connections["h"];
    let names: Vec<String> = connection.defaulted().iter().map(Field::dotted).collect();
    assert_eq!(names, ["port", "unit", "order", "retries", "max_block", "max_gap"]);
    let shown: Vec<Member> = connection.effective()[2..].to_vec();
    let want: Vec<Member> = [("port", "502"), ("unit", "1"), ("order", "ABCD"), ("retries", "1"), ("max_block", "125"), ("max_gap", "0")]
        .map(|(k, v)| member(k, raw(v)))
        .to_vec();
    assert_eq!(shown, want);
    let c = &project.connections["h"];
    assert_eq!(
        (c.settings.endpoint().as_str(), c.settings.modbus().map(|m| m.unit), c.timeout, c.retries),
        ("10.0.0.5:502", Some(1), Millis::from_secs(2), 1)
    );
}

#[test]
fn req_agt_006_a_value_that_cannot_be_placed_is_refused_never_dropped() {
    use iron_config::model::{Declaration, Field, Misplaced, Position, Setting};
    use iron_config::yaml::{Member, Value};
    let member = |k: &str, v: Value| Member { key: k.to_string(), value: v };
    let at = Position { file: "config/tags/a.yaml".into(), line: 2, col: 3 };
    let raw = |t: &str| Value::Raw(t.into());
    let in_high = Field::InAlarm { alarm: "high".into(), field: "adjustable" };
    let default = |field: &Field| vec![Setting { field: field.clone(), value: raw("true") }];
    let no_alarms = vec![member("type", raw("bool"))];
    assert_eq!(Declaration::new(at.clone(), no_alarms, default(&in_high), vec![]), Err(Misplaced::NoParent(in_high.clone())));
    let scalar_alarm = vec![member("alarms", Value::Map(vec![member("high", raw("5"))]))];
    assert_eq!(Declaration::new(at.clone(), scalar_alarm, default(&in_high), vec![]), Err(Misplaced::NoParent(in_high.clone())));
    let written = vec![member("deadband", raw("1"))];
    let deadband = Field::Direct("deadband");
    assert_eq!(Declaration::new(at.clone(), written.clone(), default(&deadband), vec![]), Err(Misplaced::AlreadyWritten(deadband.clone())));
    let scan_rate = Field::Direct("scan_rate");
    assert_eq!(Declaration::new(at.clone(), written.clone(), vec![], default(&scan_rate)), Err(Misplaced::NotWritten(scan_rate)));
    let placed = Declaration::new(at, written, vec![], vec![Setting { field: deadband, value: raw("0") }]).unwrap();
    assert_eq!(placed.effective(), &vec![member("deadband", raw("0"))]);
    assert_eq!(placed.written(), &vec![member("deadband", raw("1"))]);
}

#[test]
fn req_edg_019_a_bool_tag_runs_with_deadband_zero_and_a_written_one_is_iron_w003() {
    let mut files = Files::new();
    files.insert(
        "config/tags/a.yaml".into(),
        "a:\n  b:\n    source: \"modbus://h/coil/0\"\n    type: bool\n    deadband: 0.5\n  z:\n    source: \"modbus://h/coil/1\"\n    type: bool\n    deadband: 0\n".into(),
    );
    let checked = iron_config::check(&files);
    assert!(checked.report.is_valid(), "{}", checked.report.text());
    let codes: Vec<(&str, &str)> = checked.report.diagnostics.iter().map(|d| (d.code, d.location.path.as_str())).collect();
    assert_eq!(codes, [("IRON-W003", "a.b.deadband")]);
    assert_eq!(checked.report.diagnostics[0].severity, Severity::Warning);
    assert!(checked.report.diagnostics[0].hint.contains("Remove"));
    assert_eq!((checked.project.tags["a.b"].deadband, checked.project.tags["a.z"].deadband), (0.0, 0.0));
    let effective = checked.project.declared.tags["a.b"].effective();
    let zero = iron_config::yaml::Member { key: "deadband".to_string(), value: iron_config::yaml::Value::Raw("0".into()) };
    assert!(effective.contains(&zero), "{effective:?}");
}

#[test]
fn req_tag_006_a_tag_whose_path_has_an_empty_segment_is_refused_and_kept_out_of_the_model() {
    let mut files = Files::new();
    files.insert(
        "config/tags/a.yaml".into(),
        "a:\n  \"\": { source: \"sim://sine:0:1:10s\", type: float32, unit: C, range: [0, 1] }\n".into(),
    );
    let checked = iron_config::check(&files);
    let errors: Vec<(&str, &str)> =
        checked.report.diagnostics.iter().filter(|d| d.severity == Severity::Error).map(|d| (d.code, d.location.path.as_str())).collect();
    assert_eq!(errors, [("IRON-E004", "a.")]);
    assert!(checked.project.tags.is_empty());
}

#[test]
fn req_cmd_012_a_command_becomes_a_typed_definition_with_its_defaults_recorded() {
    use iron_config::model::{Field, COMMAND_TTL, DEFAULT_FEEDBACK_TIMEOUT, DEFAULT_REQUIRES_CONFIRM, DEFAULT_REQUIRES_ROLE};
    use iron_domain::time::Millis;
    let mut files = Files::new();
    files.insert(
        "config/tags/s.yaml".into(),
        "site:\n  position: { source: \"modbus://plc/holding/14\", type: float32, unit: \"%\", range: [0, 100] }\n".into(),
    );
    files.insert(
        "config/commands/c.yaml".into(),
        "site:\n  vent:\n    target: modbus://plc/holding/0x0010?order=CDAB\n    type: float32\n    unit: \"%\"\n    limits: [0, 100]\n    max_step: 50\n    cooldown: 2s\n    feedback_tag: site.position\n".into(),
    );
    let checked = iron_config::check(&files);
    assert!(checked.report.is_valid(), "{}", checked.report.text());
    let command = &checked.project.commands["site.vent"];
    let def = &command.def;
    assert!(
        matches!(command.target.device().and_then(|a| a.modbus()), Some(m) if m.address == 0x10 && m.order == Some(iron_domain::decode::ByteOrder::Cdab))
    );
    assert_eq!((def.requires_role, def.requires_confirm), (DEFAULT_REQUIRES_ROLE, DEFAULT_REQUIRES_CONFIRM));
    assert_eq!((def.cooldown, def.feedback_timeout, def.ttl), (Some(Millis::from_secs(2)), DEFAULT_FEEDBACK_TIMEOUT, COMMAND_TTL));
    assert_eq!(
        (def.limits, def.max_step, def.feedback_tag.as_ref().map(|t| t.as_str())),
        (Some((0.0, 100.0)), Some(50.0), Some("site.position"))
    );
    assert_eq!(def.tolerance(), 1.0);
    let declared = &checked.project.declared.commands["site.vent"];
    let defaulted: Vec<String> = declared.defaulted().iter().map(Field::dotted).collect();
    assert_eq!(defaulted, ["requires_role", "requires_confirm", "feedback_timeout", "feedback_tolerance"]);

    let mut bad = Files::new();
    bad.insert("config/commands/c.yaml".into(), "site:\n  flag:\n    target: modbus://plc/holding/1?bit=2\n    type: bool\n".into());
    let report = validate(&bad);
    let found: Vec<_> = report.diagnostics.iter().map(|d| (d.code, d.location.line, d.requirement)).collect();
    assert_eq!(found, [("IRON-E051", 3, Some("REQ-CMD-012"))]);
    assert!(report.diagnostics[0].hint.contains("read-modify-write"));
    assert!(iron_config::check(&bad).project.commands.is_empty(), "a command that cannot be written stays out of the model");
}

#[test]
fn req_cfg_013_evidence_changes_nothing_the_runtime_is_built_from() {
    let project = |evidence: &str, alarm_evidence: &str| {
        let tags = format!(
            "a:\n  t:\n    source: \"modbus://plc_01/holding/0\"\n    type: float32\n    unit: C\n    range: [0, 9]\n{evidence}    alarms:\n      high:\n        limit: 5\n        priority: 2\n        message: m\n{alarm_evidence}"
        );
        let commands = format!("a:\n  s:\n    target: \"modbus://plc_01/holding/4\"\n    type: float32\n    unit: C\n{evidence}");
        let connections = format!("plc_01:\n  host: 10.0.0.5\n{}", evidence.replacen("    ", "  ", 1));
        let files = Files::from([
            ("config/tags/a.yaml".to_string(), tags),
            ("config/commands/a.yaml".to_string(), commands),
            ("config/connections.yaml".to_string(), connections),
        ]);
        let checked = iron_config::check(&files);
        assert!(checked.report.diagnostics.is_empty(), "{:#?}", checked.report.diagnostics);
        let p = checked.project;
        format!("{:?}", (p.tags, p.commands, p.connections, p.derived_order, p.historian, p.notifications))
    };
    let cited = project(
        "    evidence: { document: \"docs/manual.pdf\", at: \"p. 4\", quote: \"40001 setpoint\" }\n",
        "        evidence: { document: d }\n",
    );
    assert_eq!(cited, project("", ""));
}

fn files_of(node: &iron_config::yaml::Node) -> Files {
    node.entries().unwrap().iter().map(|e| (e.key.clone(), e.value.as_str().unwrap().to_string())).collect()
}

fn hash_of_valid(name: &str, files: &Files) -> String {
    let checked = iron_config::check(files);
    assert!(checked.report.is_valid(), "case '{name}' is not a valid project: {:#?}", checked.report.diagnostics);
    iron_config::config_hash(&checked.project)
}

#[test]
fn req_cfg_014_015_cosmetic_edits_keep_the_config_hash_and_meaningful_edits_change_it() {
    let src = std::fs::read_to_string(repo::path("conformance/config-hash.yaml")).unwrap();
    let (root, problems) = iron_config::yaml::parse(&src);
    assert!(problems.iter().all(|p| !p.syntax), "{problems:?}");
    let cases = root.as_ref().and_then(|r| r.get("cases")).and_then(|c| c.items()).unwrap();
    assert!(cases.len() >= 10, "expected at least 10 cases, found {}", cases.len());
    for case in cases {
        let name = case.get("name").unwrap().as_str().unwrap();
        let same = case.get("same").unwrap().as_str() == Some("true");
        let (a, b) = (hash_of_valid(name, &files_of(case.get("a").unwrap())), hash_of_valid(name, &files_of(case.get("b").unwrap())));
        assert_eq!(a == b, same, "case '{name}': {a} and {b}");
    }
}

fn mimic_project(drawing: &str) -> Files {
    let svg = format!("<svg xmlns=\"http://www.w3.org/2000/svg\"><title>Plant</title>{drawing}</svg>");
    Files::from([
        ("config/tags/a.yaml".to_string(), "a:\n  level: { source: \"modbus://h/input/0\", type: float32, range: [0, 100] }\n".to_string()),
        ("config/mimics/plant.svg".to_string(), svg),
    ])
}

#[test]
fn req_vis_008_a_valid_mimic_joins_the_model_sanitized_and_an_invalid_one_does_not() {
    let valid = iron_config::check(&mimic_project("<text data-iron-tag=\"a.level\">--</text><!-- note -->"));
    assert!(valid.report.is_valid(), "{:#?}", valid.report.diagnostics);
    let mimic = &valid.project.mimics["plant"];
    assert_eq!(mimic.title.as_deref(), Some("Plant"));
    assert!(mimic.svg.contains("data-iron-tag=\"a.level\"") && !mimic.svg.contains("note"));
    let invalid = iron_config::check(&mimic_project("<script>alert(1)</script>"));
    assert!(!invalid.report.is_valid());
    assert!(invalid.project.mimics.is_empty());
}

#[test]
fn req_cfg_014_a_mimic_edit_changes_the_config_hash() {
    let hash = |drawing: &str| hash_of_valid("mimic", &mimic_project(drawing));
    assert_ne!(hash("<rect id=\"a\"/>"), hash("<rect id=\"b\"/>"));
    assert_eq!(hash("<rect id=\"a\"/>"), hash("<rect id=\"a\"/>"));
}

fn s7_site(connections: &str, area: &str, commands: &str) -> iron_config::Checked {
    let files = [("config/tags/a.yaml", area), ("config/connections.yaml", connections), ("config/commands/a.yaml", commands)];
    iron_config::check(&files.into_iter().filter(|(_, text)| !text.is_empty()).map(|(f, t)| (f.to_string(), t.to_string())).collect())
}

fn hint_at(report: &iron_config::Report, path: &str) -> String {
    let hints = report.diagnostics.iter().filter(|d| d.location.path == path && d.severity == Severity::Error);
    hints.map(|d| format!("{} {}", d.code, d.hint)).collect::<Vec<_>>().join("\n")
}

#[test]
fn req_drv_060_s7_addresses_are_read_as_an_engineer_writes_them_and_refused_with_the_correction() {
    let vector = repo::vector("s7.yaml");
    let s7 = iron_config::protocol::Protocol::of_scheme("s7").unwrap();
    for case in vector["addresses"].as_array().unwrap() {
        let text = case["text"].as_str().unwrap();
        let parsed = s7.parse(&format!("s7://plc/{text}"));
        match case["types"].as_array() {
            Some(types) => {
                let item = parsed.unwrap_or_else(|p| panic!("{text}: {p:?}")).s7().unwrap().item;
                assert_eq!(item.to_string(), text);
                let got: Vec<&str> = item.size.types().iter().map(|t| t.name()).collect();
                assert_eq!(got, types.iter().map(|t| t.as_str().unwrap()).collect::<Vec<_>>(), "{text}");
            }
            None => {
                let hint = parsed.expect_err(text).hint;
                assert!(hint.contains(case["hint"].as_str().unwrap()), "{text}: {hint}");
            }
        }
    }
}

#[test]
fn req_drv_061_a_type_the_address_cannot_hold_and_a_command_to_an_input_are_refused() {
    let tags = "a:\n  narrow: { source: \"s7://plc/DB1.DBW4\", type: float32, unit: C, range: [0, 9] }\n  long: { source: \"s7://plc/DB1.DBD8\", type: float64, unit: C, range: [0, 9] }\n  flag: { source: \"s7://plc/DB1.DBB2\", type: bool }\n  good: { source: \"s7://plc/DB1.DBD0\", type: float32, unit: C, range: [0, 9] }\n";
    let commands = "a:\n  into_input: { target: \"s7://plc/I0.1\", type: bool }\n  bit: { target: \"s7://plc/DB1.DBX0.1\", type: bool }\n";
    let report = s7_site("", tags, commands).report;
    assert!(hint_at(&report, "a.narrow.source").contains("s7://plc/DB1.DBD4"), "{:#?}", report.diagnostics);
    assert!(hint_at(&report, "a.long.source").contains("64 bits"));
    assert!(hint_at(&report, "a.flag.source").contains("s7://plc/DB1.DBX2.0"));
    assert!(hint_at(&report, "a.into_input.target").contains("output (Q)"));
    assert_eq!(report.diagnostics.iter().filter(|d| d.severity == Severity::Error).count(), 4, "{:#?}", report.diagnostics);
}

#[test]
fn req_drv_062_the_cpu_family_gives_the_slot_and_an_s7_400_must_state_it() {
    let tag = "a:\n  x: { source: \"s7://plc/M0.0\", type: bool }\n";
    let place = |connections: &str| {
        let checked = s7_site(connections, tag, "");
        let project = checked.project;
        assert!(checked.report.is_valid(), "{:#?}", checked.report.diagnostics);
        let settings = project.connections["plc"].settings.s7().unwrap().clone();
        (settings.port, settings.rack, settings.slot)
    };
    assert_eq!(place("plc: { host: 10.0.0.8 }"), (102, 0, 1));
    assert_eq!(place("plc: { host: 10.0.0.8, cpu: s7-1200 }"), (102, 0, 1));
    assert_eq!(place("plc: { host: 10.0.0.8, cpu: s7-300 }"), (102, 0, 2));
    assert_eq!(place("plc: { host: 10.0.0.8, cpu: s7-400, rack: 1, slot: 4, port: 1102 }"), (1102, 1, 4));
    let refused = |connections: &str, path: &str| hint_at(&s7_site(connections, tag, "").report, path);
    assert!(refused("plc: { host: 10.0.0.8, cpu: s7-400 }", "plc.cpu").contains("slot: 3"));
    assert!(refused("plc: { host: 10.0.0.8, cpu: S7-1500T }", "plc.cpu").contains("s7-1500"));
    assert!(refused("plc: { host: 10.0.0.8, unit: 1 }", "plc.unit").starts_with("IRON-E121"));
}

#[test]
fn req_drv_041_one_connection_speaks_one_protocol_and_takes_only_its_fields() {
    let tags = "a:\n  x: { source: \"s7://plc/M0.0\", type: bool }\n  y: { source: \"modbus://plc/coil/1\", type: bool }\n";
    let report = s7_site("plc: { host: 10.0.0.8 }", tags, "").report;
    assert!(hint_at(&report, "a.y.source").starts_with("IRON-E120"), "{:#?}", report.diagnostics);
    let one = "a:\n  x: { source: \"s7://plc/M0.0\", type: bool }\n";
    let connections =
        "plc: { host: 10.0.0.8, unit: 3 }\nspare_s7: { host: 10.0.0.9, slot: 2 }\nspare_modbus: { host: 10.0.0.10, unit: 2 }\n";
    let report = s7_site(connections, one, "").report;
    let found: Vec<(&str, &str)> = report.diagnostics.iter().map(|d| (d.code, d.location.path.as_str())).collect();
    assert_eq!(found, [("IRON-E121", "plc.unit")]);
}

fn found(report: &iron_config::Report) -> Vec<(&str, &str)> {
    report.diagnostics.iter().map(|d| (d.code, d.location.path.as_str())).collect()
}

fn opcua_site(connections: &str, host: &str) -> iron_config::Checked {
    let tags =
        format!("a:\n  x: {{ source: \"opcua://{host}/ns=2;s=x\", type: bool }}\n  y: {{ source: \"opcua://{host}/i=7\", type: bool }}\n");
    let files = [("config/tags/a.yaml".to_string(), tags), ("config/connections.yaml".to_string(), connections.to_string())];
    iron_config::check(&files.into_iter().filter(|(_, text)| !text.is_empty()).collect())
}

const PINNED: &str = "server_certificate: 9F86D081884C7D659A2FEAA0C55AD015A3BF4F1B2B0B822CD15D6C15B0F00A08";

#[test]
fn req_drv_044_045_an_open_or_unpinned_connection_is_one_warning_and_a_sealed_one_is_none() {
    let warned = |connections: &str, host: &str| {
        let checked = opcua_site(connections, host);
        found(&checked.report).into_iter().map(|(code, path)| format!("{code} {path}")).collect::<Vec<_>>()
    };
    assert_eq!(warned("", "10.0.0.8"), ["IRON-W120 a.x.source"], "a literal host is reported once, where it is first used");
    assert_eq!(warned("plc: { host: 10.0.0.8 }", "plc"), ["IRON-W120 plc"]);
    assert_eq!(warned(&format!("plc: {{ host: 10.0.0.8, security: Basic256Sha256, {PINNED} }}"), "plc"), ["IRON-W120 plc"], "anonymous");
    assert_eq!(warned("plc: { host: 10.0.0.8, security: Basic256Sha256, user: iron }", "plc"), ["IRON-W121 plc"]);
    let sealed = format!("plc: {{ host: 10.0.0.8, security: Aes256_Sha256_RsaPss, user: iron, {PINNED} }}");
    assert_eq!(warned(&sealed, "plc"), Vec::<String>::new());
}

#[test]
fn req_drv_041_043_045_protocol_mistakes_have_their_own_codes() {
    let codes = |connections: &str, host: &str| {
        found(&opcua_site(connections, host).report).into_iter().map(|(code, _)| code.to_string()).collect::<Vec<_>>()
    };
    assert!(codes("plc: { host: 10.0.0.8, unit: 3 }", "plc").contains(&"IRON-E121".to_string()));
    assert!(codes("plc: { host: 10.0.0.8, user: iron }", "plc").contains(&"IRON-E122".to_string()));
    assert!(codes("plc: { host: 10.0.0.8, password: hunter2 }", "plc").contains(&"IRON-E124".to_string()));
    let both = "a:\n  x: { source: \"opcua://h/i=1\", type: bool }\n  y: { source: \"modbus://h/coil/1\", type: bool }\n";
    let files = [("config/tags/a.yaml".to_string(), both.to_string())];
    let report = iron_config::validate(&files.into_iter().collect());
    assert!(found(&report).contains(&("IRON-E120", "a.y.source")), "{:?}", found(&report));
    let node = iron_config::protocol::Protocol::of_scheme("opcua").unwrap();
    assert!(node.parse("opcua://plc/ns=3;s=Reactor/Temp;1=x").is_ok());
    assert!(node.parse("opcua://plc/Reactor.Temp").is_err());
}

#[test]
fn req_drv_067_mqtt_addresses_are_read_and_refused_as_the_vectors_say() {
    let mqtt = iron_config::protocol::Protocol::of_scheme("mqtt").unwrap();
    for case in repo::vector("mqtt.yaml")["addresses"].as_array().unwrap() {
        let parsed = mqtt.parse(case["text"].as_str().unwrap());
        assert_eq!(parsed.is_ok(), case["valid"].as_bool().unwrap(), "{case}: {parsed:?}");
    }
    let uri = "mqtt://broker/stat/node/POWER?field=a.0&true=ON&false=OFF&availability=tele/node/LWT&max_age=15m";
    let address = mqtt.parse(uri).unwrap().mqtt().unwrap().clone();
    assert_eq!((address.host.as_str(), address.topic.as_str(), address.field.join("/").as_str()), ("broker", "stat/node/POWER", "a/0"));
    assert_eq!(address.availability.as_deref(), Some("tele/node/LWT"));
    assert_eq!(address.words.map(|w| (w.yes, w.no)), Some(("ON".to_string(), "OFF".to_string())));
}

#[test]
fn req_drv_069_072_073_mqtt_mistakes_have_their_own_codes_and_an_open_broker_is_a_warning() {
    let site = |connection: &str, source: &str, command: &str| {
        let files = [
            ("config/connections.yaml", format!("broker: {{ host: 10.0.0.5{connection} }}\n")),
            ("config/tags/a.yaml", format!("a:\n  x: {{ source: \"mqtt://broker/{source}\", type: bool }}\n")),
            ("config/commands/a.yaml", format!("a:\n  c: {{ target: \"mqtt://broker/set\", type: bool{command} }}\n")),
        ];
        let report = iron_config::validate(&files.into_iter().map(|(file, text)| (file.to_string(), text)).collect());
        found(&report).into_iter().map(|(code, path)| format!("{code} {path}")).collect::<Vec<_>>()
    };
    let (sealed, confirmed) = (", security: tls, user: iron", ", feedback_tag: a.x");
    assert_eq!(site(sealed, "x", confirmed), Vec::<String>::new());
    assert_eq!(site("", "x", confirmed), ["IRON-W120 broker"]);
    assert_eq!(site(", user: iron", "x", confirmed), ["IRON-W120 broker"], "the password can be read on the way");
    assert_eq!(site(", security: tls", "x", confirmed), ["IRON-W120 broker"], "anonymous");
    assert_eq!(site(sealed, "x?max_age=none", confirmed), ["IRON-E128 a.x.source"]);
    assert_eq!(site(sealed, "x", ""), ["IRON-E129 a.c"]);
    assert_eq!(site(sealed, "set", confirmed), ["IRON-E129 a.c.feedback_tag"]);
    let pinned = format!(", {PINNED}");
    assert_eq!(site(&pinned, "x", confirmed), ["IRON-E130 broker.server_certificate"]);
}

#[test]
fn req_drv_046_067_a_host_is_only_a_name_for_every_protocol_and_a_password_in_it_is_not_repeated() {
    let rests = [("modbus", "holding/0x10"), ("s7", "DB1.DBW2"), ("opcua", "ns=2;s=X"), ("mqtt", "t")];
    assert_eq!(rests.len(), iron_config::protocol::Protocol::ALL.len());
    for (scheme, rest) in rests {
        let protocol = iron_config::protocol::Protocol::of_scheme(scheme).unwrap();
        assert!(protocol.parse(&format!("{scheme}://plc/{rest}")).is_ok(), "{scheme}");
        for host in ["iron:hunter2@plc", "hunter2@plc", "plc:1883", "iron:hunter2/x@plc"] {
            let problem = protocol.parse(&format!("{scheme}://{host}/{rest}")).expect_err(host);
            assert!(problem.message.contains("only a name") && problem.hint.contains("`port:`"), "{scheme} {host}: {problem:?}");
            assert!(!format!("{problem:?}").contains("hunter2"), "{problem:?}");
            assert_eq!(problem.hint.contains("`user:`"), protocol.password_prefix().is_some(), "{scheme}");
        }
    }
    let connections = "broker: { host: \"iron:hunter2@10.0.0.5\", security: tls, user: iron }\n";
    let tags = "a:\n  x: { source: \"mqtt://broker/x\", type: bool }\n";
    let files = [("config/connections.yaml", connections), ("config/tags/a.yaml", tags)];
    let report = iron_config::validate(&files.into_iter().map(|(file, text)| (file.to_string(), text.to_string())).collect());
    assert!(!hint_at(&report, "broker.host").is_empty() && !format!("{report:?}").contains("hunter2"), "{report:?}");
}

#[test]
fn req_drv_075_a_serial_connection_says_what_is_wrong_and_how_to_write_it() {
    let tag = "a:\n  x: { source: \"modbus://meter/holding/0\", type: int16, unit: C, range: [0, 9] }\n";
    let settings = |connections: &str| {
        let checked = s7_site(connections, tag, "");
        assert!(checked.report.is_valid(), "{:#?}", checked.report.diagnostics);
        checked.project.connections["meter"].settings.endpoint()
    };
    assert_eq!(settings("meter: { serial: /dev/ttyUSB0 }"), "/dev/ttyUSB0 (9600 8N1) unit 1");
    assert_eq!(
        settings("meter: { serial: /dev/ttyUSB0, baud: 19200, parity: even, stop_bits: 2, unit: 7 }"),
        "/dev/ttyUSB0 (19200 8E2) unit 7"
    );
    assert_eq!(settings("meter: { host: 10.0.0.5, port: 4001, framing: rtu }"), "10.0.0.5:4001 (RTU over TCP) unit 1");
    let refused = |connections: &str, path: &str| hint_at(&s7_site(connections, tag, "").report, path);
    assert!(refused("meter: { serial: ttyUSB0 }", "meter.serial").contains("/dev/ttyUSB0"));
    assert!(refused("meter: { serial: /dev/ttyUSB0, unit: 0 }", "meter.unit").contains("Correct"));
    assert!(refused("meter: { serial: /dev/ttyUSB0, parity: N }", "meter.parity").contains("none, even, or odd"));
    assert!(refused("meter: { serial: /dev/ttyUSB0, stop_bits: 3 }", "meter.stop_bits").contains("Correct"));
    assert!(refused("meter: { serial: /dev/ttyUSB0, baud: 9600.5 }", "meter.baud").contains("Correct"));
    let two = "meter: { serial: /dev/ttyUSB0, unit: 2 }\nsoil: { serial: /dev/ttyUSB0, unit: 2 }\n";
    let duplicate = refused(two, "soil.unit");
    assert!(duplicate.starts_with("IRON-E132") && duplicate.contains("`meter`"), "{duplicate}");
    let differs = refused(&two.replace("0, unit: 2 }\nsoil", "0, baud: 19200, unit: 3 }\nsoil"), "soil.baud");
    assert!(differs.starts_with("IRON-E131") && differs.contains("9600") && differs.contains("19200"), "{differs}");
    assert!(refused("meter: { host: 10.0.0.5, baud: 9600 }", "meter.baud").starts_with("IRON-E133"));
    let old_scheme = "a:\n  x: { source: \"modbus+rtu://meter/holding/0\", type: int16, unit: C, range: [0, 9] }\n";
    let hint = hint_at(&s7_site("meter: { serial: /dev/ttyUSB0 }", old_scheme, "").report, "a.x.source");
    assert!(hint.contains("modbus://<connection>") && hint.contains("serial:"), "{hint}");
}
