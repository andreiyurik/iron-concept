use iron_config::model::{Project, Source};
use iron_config::yaml::Node;
use iron_config::{check, Files};
use iron_core::manifest::{self, Evaluated, Manifest};
use iron_domain::alarm::Condition;
use iron_domain::decode::ByteOrder;
use serde_json::Value as Json;
use std::path::PathBuf;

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

fn number(v: &Json) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"))
}

fn disagreements(project: &Project, m: &Manifest) -> Vec<String> {
    let mut found = Vec::new();
    let mut differ = |what: String| found.push(what);
    if m.tags.keys().ne(project.tags.keys()) {
        differ("the manifest lists other tags than the project".into());
    }
    let on_edge = project.derived_evaluated_by(&project.areas());
    for (path, tag) in &project.tags {
        let Some(entry) = m.tags.get(path) else { continue };
        let doc = entry.to_json();
        let config = &doc["config"];
        let shown = config["scan_rate"].as_str().and_then(iron_domain::duration_ms);
        if shown != tag.scan_rate_ms {
            differ(format!("{path}: scan_rate shown {shown:?}, run {:?}", tag.scan_rate_ms));
        }
        if number(&config["deadband"]) != tag.deadband {
            differ(format!("{path}: deadband shown {}, run {}", config["deadband"], tag.deadband));
        }
        if config["unit"].as_str() != tag.unit.as_deref() || config["description"].as_str() != tag.description.as_deref() {
            differ(format!("{path}: unit or description differ"));
        }
        if let Some((min, max)) = tag.range {
            if (number(&config["range"][0]), number(&config["range"][1])) != (min, max) {
                differ(format!("{path}: range differs"));
            }
        }
        if matches!(tag.source, Some(Source::Modbus(_))) != config["source"].as_str().is_some_and(|s| s.starts_with("modbus://")) {
            differ(format!("{path}: source differs"));
        }
        for (name, def) in &tag.alarms {
            let shown = &config["alarms"][name];
            let info = &tag.alarm_info[name];
            if shown["adjustable"].as_bool() != Some(info.adjustable) {
                differ(format!("{path}.alarms.{name}: adjustable shown {}, model {}", shown["adjustable"], info.adjustable));
            }
            if number(&shown["priority"]) != f64::from(info.priority) {
                differ(format!("{path}.alarms.{name}: priority differs"));
            }
            if let Condition::High(limit) | Condition::Low(limit) = def.condition {
                if number(&shown["limit"]) != limit || number(&shown["deadband"]) != def.deadband {
                    differ(format!("{path}.alarms.{name}: limit or deadband differs"));
                }
            }
            let delay = |key: &str| shown[key].as_str().and_then(iron_domain::duration_ms);
            if (delay("on_delay"), delay("off_delay")) != (Some(def.on_delay_ms), Some(def.off_delay_ms)) {
                differ(format!("{path}.alarms.{name}: delays differ"));
            }
        }
        let inputs: Vec<String> = tag.derived.iter().flat_map(|e| e.refs()).map(str::to_string).collect();
        let evaluated = tag.derived.as_ref().map(|_| if on_edge.contains(path) { Evaluated::Edge } else { Evaluated::Server });
        if entry.inputs != inputs || entry.evaluated != evaluated {
            differ(format!("{path}: inputs or evaluation differ"));
        }
        let declared = &project.declared.tags[path];
        if (entry.at.file.as_str(), entry.at.line) != (declared.at().file.as_str(), declared.at().line) {
            differ(format!("{path}: declared at a different place"));
        }
    }
    if m.connections.keys().ne(project.declared.connections.keys()) {
        differ("the manifest lists other connections than the project".into());
    }
    for (name, connection) in &project.connections {
        let Some(entry) = m.connections.get(name) else { continue };
        let config = &entry.to_json()["config"];
        let shown = (
            config["host"].as_str(),
            number(&config["port"]),
            number(&config["unit"]),
            config["order"].as_str().and_then(ByteOrder::parse),
            config["timeout"].as_str().and_then(iron_domain::duration_ms),
            number(&config["retries"]),
            number(&config["max_block"]),
            number(&config["max_gap"]),
        );
        let run = (
            Some(connection.host.as_str()),
            f64::from(connection.port),
            f64::from(connection.unit),
            Some(connection.order),
            Some(connection.timeout_ms),
            f64::from(connection.retries),
            f64::from(connection.max_block),
            f64::from(connection.max_gap),
        );
        if shown != run {
            differ(format!("connection {name}: shown {shown:?}, run {run:?}"));
        }
    }
    for (path, tag) in &project.tags {
        if let Some(Source::Modbus(source)) = &tag.source {
            if let Some(c) = m.connections.get(&source.host) {
                if !c.tags.contains(path) {
                    differ(format!("{path}: polled through {} but not listed as its user", source.host));
                }
            }
        }
    }
    found
}

#[test]
fn req_agt_006_the_manifest_shows_what_the_runtime_runs() {
    let mut compared = 0;
    for (name, files) in projects() {
        let checked = check(&files);
        if !checked.report.is_valid() {
            continue;
        }
        let m = manifest::build(&files).unwrap();
        assert_eq!(m, manifest::derive(&checked.project), "{name}");
        let found = disagreements(&checked.project, &m);
        assert!(found.is_empty(), "{name}:\n{}", found.join("\n"));
        compared += 1;
    }
    assert!(compared >= 20, "only {compared} valid projects compared");
}

#[test]
fn req_agt_006_a_model_value_the_manifest_does_not_show_is_found() {
    let files = iron_config::load(&repo("examples/greenhouse")).unwrap();
    let mut project = check(&files).project;
    let m = manifest::derive(&project);
    assert_eq!(disagreements(&project, &m), Vec::<String>::new());
    let tag = project.tags.values_mut().find(|t| t.source.is_some()).unwrap();
    tag.deadband += 0.25;
    tag.scan_rate_ms = tag.scan_rate_ms.map(|ms| ms + 1);
    let alarm = tag.alarm_info.values_mut().next();
    if let Some(info) = alarm {
        info.adjustable = !info.adjustable;
    }
    assert!(disagreements(&project, &m).len() >= 2);
}
