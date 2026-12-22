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
