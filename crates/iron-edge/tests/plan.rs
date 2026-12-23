mod common;

use common::project;
use iron_domain::path::{AreaName, EdgeId, TagPath};
use iron_edge::{EdgeConfig, Plan, PlanError};

const TAGS: &str = r#"
north:
  flow:
    source: modbus://plc_01/holding/0
    type: int16
    unit: "l/s"
    range: [0, 100]
  remote:
    source: spi://plc_02/flow
    type: float32
    unit: "l/s"
    range: [0, 100]
  level:
    source: sim://sine:0:10:1m
    type: float32
    unit: "m"
    range: [0, 10]
south:
  flow:
    source: modbus://10.0.0.9/holding/0
    type: int16
    unit: "l/s"
    range: [0, 100]
"#;

fn config(edge: &str, areas: &[&str]) -> EdgeConfig {
    EdgeConfig::new(&EdgeId::parse(edge).unwrap(), areas.iter().map(|a| AreaName::parse(a).unwrap()).collect(), "h")
}

fn whatever_validate_says(tags: &str) -> iron_config::Project {
    iron_config::check(&[("config/tags/t.yaml".to_string(), tags.to_string())].into()).project
}

#[test]
fn req_trn_018_an_edge_refuses_an_edge_id_that_is_not_a_path_segment() {
    let project = project(&[(
        "config/tags/s.yaml",
        "south:\n  flow:\n    source: sim://step:0:1:1s\n    type: int16\n    unit: \"1\"\n    range: [0, 1]\n",
    )]);
    let refused = EdgeId::parse("edge-01").unwrap_err();
    assert!(refused.to_string().contains("edge_01"));
    assert!(Plan::new(&project, &config("edge_01", &["south"])).is_ok());
}

#[test]
fn req_edg_026_an_edge_refuses_a_source_it_has_no_driver_for_and_names_the_tag() {
    let project = whatever_validate_says(TAGS);
    let errors = Plan::new(&project, &config("edge_01", &["north"])).unwrap_err();
    assert_eq!(errors, [PlanError::UnsupportedSource { tag: TagPath::parse("north.remote").unwrap(), source: "spi://plc_02/flow".into() }]);
}

#[test]
fn req_drv_019_an_edge_acquires_only_its_areas_and_names_literal_hosts_by_their_segment() {
    let project = whatever_validate_says(TAGS);
    let plan = Plan::new(&project, &config("edge_02", &["south"])).unwrap();
    assert_eq!(plan.tags.iter().map(|t| t.path.as_str()).collect::<Vec<_>>(), ["south.flow"]);
    assert_eq!(plan.connections.len(), 1);
    assert_eq!(
        (plan.connections[0].alias.as_str(), plan.connections[0].connection.endpoint()),
        ("ip_10_0_0_9", "10.0.0.9:502".to_string())
    );
    assert!(plan.sim.is_empty());
}

#[test]
fn req_drv_038_an_edge_refuses_a_plan_whose_process_generators_read_each_other() {
    let cycle = "north:\n  a: { source: \"sim://follow:north.b:5s\", type: float32, unit: m, range: [0, 9] }\n  b: { source: \"sim://follow:north.a:5s\", type: float32, unit: m, range: [0, 9] }\n  c: { source: \"sim://follow:north.a:5s\", type: float32, unit: m, range: [0, 9] }\n  d: { source: \"sim://sine:0:1:1m\", type: float32, unit: m, range: [0, 9] }\n";
    let project = whatever_validate_says(cycle);
    let errors = Plan::new(&project, &config("edge_01", &["north"])).unwrap_err();
    let tags: Vec<String> = errors.iter().map(|e| e.to_string()).collect();
    assert_eq!(
        tags,
        [
            "north.a: process generators read each other in a cycle",
            "north.b: process generators read each other in a cycle",
            "north.c: process generators read each other in a cycle"
        ]
    );
}
