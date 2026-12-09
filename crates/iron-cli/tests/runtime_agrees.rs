use iron_config::model::Project;
use iron_config::yaml::Node;
use iron_config::{check, Files};
use iron_core::manifest::{self, Manifest};
use iron_domain::alarm::{Condition, NamedAlarm};
use iron_domain::path::{EdgeId, Segment};
use iron_domain::time::Millis;
use iron_edge::{EdgeConfig, Plan};
use iron_server::TagEngine;
use serde_json::Value as Json;
use std::path::PathBuf;
use std::time::Duration;

const EDGE: Segment = Segment::new("edge_01");
const HEARTBEAT: Millis = Millis::from_mins(1);

fn repo(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join(rel)
}

fn projects() -> Vec<(String, Files)> {
    let mut out = vec![("examples/greenhouse".to_string(), iron_config::load(&repo("examples/greenhouse")).unwrap())];
    let mut vectors: Vec<PathBuf> = std::fs::read_dir(repo("conformance"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "yaml"))
        .collect();
    vectors.sort();
    for vector in vectors {
        let src = std::fs::read_to_string(&vector).unwrap();
        let Some(root) = iron_config::yaml::parse(&src).0 else { continue };
        for case in root.get("cases").and_then(Node::items).unwrap_or_default() {
            let Some(entries) = case.get("files").and_then(Node::entries) else { continue };
            let files: Option<Files> = entries.iter().map(|e| Some((e.key.clone(), e.value.as_str()?.to_string()))).collect();
            let name = format!("{}: {}", vector.display(), case.get("name").and_then(Node::as_str).unwrap_or("?"));
            out.extend(files.map(|f| (name, f)));
        }
    }
    out
}

fn number(v: &Json) -> Option<f64> {
    v.as_f64()
}

fn duration(v: &Json) -> Option<Duration> {
    v.as_str().and_then(Millis::parse).and_then(|span| u64::try_from(span.as_ms()).ok()).map(Duration::from_millis)
}

fn config(m: &Manifest, path: &str) -> Json {
    m.tags[path].to_json()["config"].clone()
}

fn alarms_differ(path: &str, shown: &Json, alarms: &[NamedAlarm]) -> Vec<String> {
    let mut found = Vec::new();
    for alarm in alarms {
        let (name, def) = (&alarm.name, &alarm.def);
        let a = &shown["alarms"][name];
        let delay = |key: &str| a[key].as_str().and_then(Millis::parse);
        if (delay("on_delay"), delay("off_delay")) != (Some(def.on_delay), Some(def.off_delay)) {
            found.push(format!(
                "{path}.alarms.{name}: delays shown {} / {}, run {} / {}",
                a["on_delay"],
                a["off_delay"],
                def.on_delay.as_ms(),
                def.off_delay.as_ms()
            ));
        }
        match def.condition {
            Condition::High(limit) | Condition::Low(limit) => {
                if (number(&a["limit"]), number(&a["deadband"])) != (Some(limit), Some(def.deadband)) {
                    found.push(format!(
                        "{path}.alarms.{name}: limit/deadband shown {} / {}, run {limit} / {}",
                        a["limit"], a["deadband"], def.deadband
                    ));
                }
            }
            Condition::State(state) => {
                if a["state"].as_bool() != Some(state) {
                    found.push(format!("{path}.alarms.{name}: state shown {}, run {state}", a["state"]));
                }
            }
        }
    }
    found
}

fn edge_differs(project: &Project, m: &Manifest) -> Option<Vec<String>> {
    let plan = Plan::new(project, &EdgeConfig::new(&EdgeId::from(EDGE), project.areas(), "hash")).ok()?;
    let mut found = Vec::new();
    for spec in &plan.tags {
        let shown = config(m, spec.path.as_str());
        if number(&shown["deadband"]) != Some(spec.deadband) {
            found.push(format!("{}: deadband shown {}, edge runs {}", spec.path, shown["deadband"], spec.deadband));
        }
        found.extend(alarms_differ(spec.path.as_str(), &shown, &spec.alarms));
    }
    for modbus in &plan.modbus {
        for (point, index) in modbus.points.iter().zip(&modbus.tags) {
            let path = &plan.tags[*index].path;
            let shown = duration(&config(m, path.as_str())["scan_rate"]);
            if shown != Some(point.scan_rate) {
                found.push(format!("{path}: scan_rate shown {shown:?}, edge polls every {:?}", point.scan_rate));
            }
        }
        let Some(connection) = m.connections.get(modbus.config.alias.as_str()) else { continue };
        let c = connection.to_json()["config"].clone();
        let shown = (c["host"].as_str(), number(&c["port"]), number(&c["unit"]), duration(&c["timeout"]), number(&c["retries"]));
        let run = (
            Some(modbus.host.as_str()),
            Some(f64::from(modbus.port)),
            Some(f64::from(modbus.config.unit)),
            Some(modbus.config.timeout),
            Some(f64::from(modbus.config.retries)),
        );
        if shown != run {
            found.push(format!("connection {}: shown {shown:?}, edge runs {run:?}", modbus.config.alias));
        }
    }
    for (point, index) in plan.sim.iter().zip(&plan.sim_tags) {
        let path = &plan.tags[*index].path;
        let shown = duration(&config(m, path.as_str())["scan_rate"]);
        if shown != Some(point.scan_rate) {
            found.push(format!("{path}: scan_rate shown {shown:?}, simulator samples every {:?}", point.scan_rate));
        }
    }
    Some(found)
}

fn server_differs(project: &Project, m: &Manifest) -> Vec<String> {
    let engine = TagEngine::new(project, &[], HEARTBEAT);
    let mut found = Vec::new();
    for path in engine.server_derived() {
        let Some((filter, alarms)) = engine.derived_publishing(path) else {
            found.push(format!("{path}: evaluated by the server but not configured"));
            continue;
        };
        let shown = config(m, path.as_str());
        if number(&shown["deadband"]) != Some(filter.deadband) {
            found.push(format!("{path}: deadband shown {}, server runs {}", shown["deadband"], filter.deadband));
        }
        if !shown["scan_rate"].is_null() {
            found.push(format!("{path}: a derived tag shows a scan_rate"));
        }
        found.extend(alarms_differ(path.as_str(), &shown, alarms));
    }
    found
}

#[test]
fn req_agt_006_007_the_runtime_runs_the_values_the_manifest_shows() {
    let (mut on_edge, mut on_server) = (0, 0);
    for (name, files) in projects() {
        let checked = check(&files);
        if !checked.report.is_valid() {
            continue;
        }
        let m = manifest::derive(&checked.project);
        if let Some(found) = edge_differs(&checked.project, &m) {
            assert!(found.is_empty(), "{name}:\n{}", found.join("\n"));
            on_edge += 1;
        }
        let found = server_differs(&checked.project, &m);
        assert!(found.is_empty(), "{name}:\n{}", found.join("\n"));
        on_server += 1;
    }
    assert!(on_edge >= 20 && on_server >= 20, "only {on_edge} edge plans and {on_server} server engines compared");
}
