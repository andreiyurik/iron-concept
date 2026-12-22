use iron_config::system_alarms::system_alarms;
use iron_config::yaml::{self, Node};
use iron_config::{check, config_hash, Files};
use iron_testkit::repo;

fn files(node: &Node) -> Files {
    node.entries().unwrap().iter().map(|e| (e.key.clone(), e.value.as_str().unwrap().to_string())).collect()
}

#[test]
fn req_typ_007_to_013_014_015_028_device_type_vectors() {
    run_vectors("conformance/device-types.yaml", 18);
}

#[test]
fn req_vis_003_033_034_035_typ_025_026_dashboard_vectors() {
    run_vectors("conformance/dashboards.yaml", 9);
}

fn run_vectors(file: &str, at_least: usize) {
    let src = std::fs::read_to_string(repo::path(file)).unwrap();
    let (root, problems) = yaml::parse(&src);
    assert!(problems.iter().all(|p| !p.syntax), "{problems:?}");
    let root = root.unwrap();
    let cases = root.get("cases").unwrap().items().unwrap();
    assert!(cases.len() >= at_least, "expected at least {at_least} cases, found {}", cases.len());
    for case in cases {
        let text = |node: &Node, key: &str| node.get(key).and_then(Node::as_str).unwrap_or_default().to_string();
        let name = text(case, "name");
        let checked = check(&files(case.get("files").unwrap()));
        let got = checked.report.diagnostics;
        let want = case.get("expect").and_then(Node::items).unwrap_or_default();
        assert_eq!(got.len(), want.len(), "case '{name}': {got:#?}");
        for w in want {
            let (code, at, path, message) = (text(w, "code"), text(w, "at"), text(w, "path"), text(w, "message"));
            let found = got.iter().any(|d| {
                let l = &d.location;
                d.code == code && format!("{}:{}", l.file, l.line) == at && l.path == path && d.message.contains(&message)
            });
            assert!(found, "case '{name}': no {code} at {at} {path} '{message}' in {got:#?}");
        }
        if let Some(by_hand) = case.get("equals") {
            let by_hand = check(&files(by_hand));
            assert!(by_hand.report.is_valid(), "case '{name}': {}", by_hand.report.text());
            assert_eq!(checked.project.tags, by_hand.project.tags, "case '{name}'");
            assert_eq!(checked.project.commands, by_hand.project.commands, "case '{name}'");
            let alarms = |project| system_alarms(project).into_iter().map(|(key, _)| key).collect::<Vec<_>>();
            assert_eq!(alarms(&checked.project), alarms(&by_hand.project), "case '{name}'");
            assert_eq!(config_hash(&checked.project), config_hash(&by_hand.project), "case '{name}'");
        }
    }
}

#[test]
fn req_typ_001_a_types_tags_and_commands_expand_into_their_own_trees() {
    let ty = "tags:\n  on: { source: \"modbus://plc/coil/0\", type: bool }\ncommands:\n  start: { target: \"modbus://plc/coil/1\", type: bool }\n";
    let project = |ty: &str| {
        check(&Files::from([
            ("config/types/fan.yaml".to_string(), ty.to_string()),
            ("config/tags/fans.yaml".to_string(), "instances:\n  fan_1: { type: fan }\n".to_string()),
        ]))
    };
    let checked = project(ty);
    assert_eq!(checked.report.diagnostics, []);
    assert_eq!(checked.project.tags.keys().map(|p| p.as_str()).collect::<Vec<_>>(), ["fan_1.on"]);
    assert_eq!(checked.project.commands.keys().map(|p| p.as_str()).collect::<Vec<_>>(), ["fan_1.start"]);
    let write_in_tags = project(&ty.replace("source:", "target:"));
    assert!(write_in_tags.report.diagnostics.iter().any(|d| d.code == "IRON-E016"));
    let read_in_commands = project(&ty.replace("target:", "source:"));
    assert!(read_in_commands.report.diagnostics.iter().any(|d| d.code == "IRON-E003" && d.location.path == "fan_1.start.source"));
}
