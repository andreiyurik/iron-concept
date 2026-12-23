use iron_config::model::Project;
use iron_config::Files;
use iron_domain::history::Keep;
use iron_domain::time::Millis;

const TAGS: &str = "plant:\n  level: { source: \"modbus://plc_01/holding/0\", type: float64, unit: \"%\", range: [0, 100] }\n  doubled: { derived: \"plant.level * 2\", type: float64, unit: \"%\", range: [0, 200] }\n";
const COMMANDS: &str = "plant:\n  start: { target: \"modbus://plc_01/coil/0\", type: bool }\n";
const CONNECTIONS: &str = "plc_01:\n  host: 127.0.0.1\n";
const NOTIFICATIONS: &str = "recipients:\n  op:\n    telegram: 42\npolicies:\n  critical:\n    - notify: [op]\n";
const DASHBOARD: &str = "widgets: [{ type: numeric, tag: plant.level }]\n";
const MIMIC: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\"><title>Plant</title></svg>";

fn running() -> Project {
    let files: Files = [
        ("config/tags/plant.yaml", TAGS),
        ("config/commands/plant.yaml", COMMANDS),
        ("config/connections.yaml", CONNECTIONS),
        ("config/notifications.yaml", NOTIFICATIONS),
        ("config/mimics/plant.svg", MIMIC),
        ("config/dashboards/plant.yaml", DASHBOARD),
    ]
    .into_iter()
    .map(|(file, text)| (file.to_string(), text.to_string()))
    .collect();
    let checked = iron_config::check(&files);
    assert!(checked.report.is_valid(), "{}", checked.report.text());
    checked.project
}

type Change = fn(&mut Project);

fn with_new_mimic(project: &Project) -> Project {
    let mut changed = project.clone();
    changed.mimics.values_mut().for_each(|m| m.svg = m.svg.replace("Plant", "Plant, redrawn"));
    changed
}

#[test]
fn req_cli_018_only_screens_differ_is_false_when_any_other_part_of_the_project_changes_with_them() {
    let before = running();
    assert!(before.only_screens_differ(&with_new_mimic(&before)), "a change of mimics alone is swapped in place");
    let mut retitled = before.clone();
    retitled.dashboards.values_mut().for_each(|d| d.title = Some("Plant".into()));
    assert!(before.only_screens_differ(&retitled), "so is a change of dashboards alone");
    assert!(!before.only_screens_differ(&before.clone()), "no change is no apply");
    let changes: [(&str, Change); 7] = [
        ("tags", |p| p.tags.values_mut().for_each(|t| t.unit = Some("bar".into()))),
        ("commands", |p| p.commands.clear()),
        ("derived_order", |p| p.derived_order.clear()),
        ("connections", |p| p.connections.clear()),
        ("historian", |p| p.historian.raw = Keep::For(Millis::from_days(1))),
        ("notifications", |p| p.notifications = None),
        ("declared", |p| p.declared.tags.clear()),
    ];
    for (part, change) in changes {
        let mut after = with_new_mimic(&before);
        change(&mut after);
        assert!(!before.only_screens_differ(&after), "a change of {part} with a mimic restarts");
    }
}

#[test]
fn req_vis_043_decimals_come_from_the_deadband_then_the_range_and_an_integer_has_none() {
    let decimals = |fields: &str| {
        let tag = format!("a:\n  t: {{ source: \"modbus://h/holding/0\", {fields} }}\n");
        let files: Files = [("config/tags/a.yaml".to_string(), tag)].into();
        let checked = iron_config::check(&files);
        assert!(checked.report.is_valid(), "{fields}: {}", checked.report.text());
        checked.project.tags["a.t"].decimals()
    };
    let cases = [
        ("type: float32, deadband: 0.5, range: [0, 100]", Some(1)),
        ("type: float32, deadband: 0.05, range: [0, 10]", Some(2)),
        ("type: float32, deadband: 0.1, range: [0, 10]", Some(1)),
        ("type: float32, deadband: 0.001, range: [0, 10]", Some(3)),
        ("type: float32, deadband: 5, range: [0, 1000]", Some(0)),
        ("type: float32, deadband: 0.000000001, range: [0, 1]", Some(6)),
        ("type: float32, range: [0, 100]", Some(1)),
        ("type: float32, range: [0, 5000]", Some(0)),
        ("type: uint16, deadband: 0.5, range: [0, 100]", Some(0)),
        ("type: uint16, deadband: 0.5, range: [0, 100], scaling: { raw: [0, 1000], engineering: [0, 100] }", Some(1)),
        ("type: bool", None),
    ];
    for (fields, expected) in cases {
        assert_eq!(decimals(fields), expected, "{fields}");
    }
}

#[test]
fn req_edg_036_two_names_for_one_device_are_the_same_device() {
    let device = |source: &str, fields: &str| {
        let tag = format!("a:\n  t: {{ source: \"{source}\", type: int16, range: [0, 100] }}\n");
        let connection = format!("plc: {{ {fields} }}\n");
        let files: Files = [("config/tags/a.yaml".to_string(), tag), ("config/connections.yaml".to_string(), connection)].into();
        let checked = iron_config::check(&files);
        assert!(checked.report.is_valid(), "{fields}: {}", checked.report.text());
        checked.project.connections["plc"].settings.device()
    };
    let modbus = "modbus://plc/holding/1";
    let same = [
        (modbus, "host: PLC-1.plant", "host: plc-1.plant., port: 502, unit: 1, retries: 0"),
        ("s7://plc/DB1.DBW0", "host: 10.0.0.1, rack: 0, slot: 1", "host: 10.0.0.1, port: 102, timeout: 5s"),
        ("mqtt://plc/level", "host: Broker", "host: broker, port: 1883, client_id: other"),
        ("opcua://plc/ns=2;s=Level", "host: ua", "host: UA, path: /b"),
    ];
    for (source, a, b) in same {
        assert_eq!(device(source, a), device(source, b));
    }
    for (a, b) in [("host: a", "host: b"), ("host: a, unit: 1", "host: a, unit: 2"), ("host: a, port: 502", "host: a, port: 503")] {
        assert_ne!(device(modbus, a), device(modbus, b));
    }
    let behind_one_address = |port| device("s7://plc/DB1.DBW0", &format!("host: gateway, port: {port}, rack: 0, slot: 1"));
    assert_ne!(behind_one_address(10201), behind_one_address(10202));
}

#[test]
fn a_word_in_place_of_a_logical_operator_is_answered_with_the_operator() {
    let hint = |derived: &str| {
        let tags =
            format!("a:\n  q: {{ source: \"modbus://10.0.0.5/coil/0\", type: bool }}\n  p: {{ derived: \"{derived}\", type: bool }}\n");
        let report = iron_config::validate(&Files::from([("config/tags/a.yaml".to_string(), tags)]));
        report.diagnostics.iter().find(|d| d.code == "IRON-E020").unwrap_or_else(|| panic!("{derived}: {report:?}")).hint.clone()
    };
    for (derived, instead) in [
        ("a.q and a.q", "`&&` in place of `and`"),
        ("(a.q OR a.q)", "`||` in place of `or`"),
        ("not a.q", "`!` in place of `not`"),
        ("not(a.q)", "`!` in place of `not`"),
        ("if(a.q and a.q, a.q, a.q)", "`&&` in place of `and`"),
    ] {
        assert!(hint(derived).contains(instead), "{derived}: {}", hint(derived));
    }
    assert!(hint("a.q a.q").contains("expressions.md"));
}
