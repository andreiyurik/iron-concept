use iron_core::explain::{explain, Query};
use iron_core::manifest::{self, to_json, value};
use iron_core::yaml::Node;
use iron_core::{Files, Severity};
use serde_json::Value as Json;
use std::collections::BTreeSet;
use std::path::PathBuf;

fn repo(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join(rel)
}

fn files(n: Option<&Node>) -> Files {
    n.and_then(Node::entries).unwrap_or_default().iter().map(|e| (e.key.clone(), e.value.as_str().unwrap().to_string())).collect()
}

fn query(n: &Node) -> Query {
    match (n.as_str(), n.entries().and_then(<[_]>::first)) {
        (Some("manifest"), _) => Query::Manifest,
        (Some("effective"), _) => Query::Effective(None),
        (_, Some(e)) => {
            let arg = e.value.as_str().unwrap().to_string();
            match e.key.as_str() {
                "ref" => Query::Ref(arg),
                "area" => Query::Area(arg),
                "effective" => Query::Effective(Some(arg)),
                other => panic!("unknown query {other}"),
            }
        }
        _ => panic!("unknown query {n:?}"),
    }
}

fn contains(got: &Json, want: &Json, at: &str) -> Result<(), String> {
    match (got, want) {
        (Json::Object(g), Json::Object(w)) => w.iter().try_for_each(|(k, wv)| {
            let here = format!("{at}.{k}");
            g.get(k).ok_or(format!("{here} missing")).and_then(|gv| contains(gv, wv, &here))
        }),
        (Json::Array(g), Json::Array(w)) if g.len() == w.len() => {
            g.iter().zip(w).enumerate().try_for_each(|(i, (gv, wv))| contains(gv, wv, &format!("{at}[{i}]")))
        }
        (Json::Number(g), Json::Number(w)) if (g.as_f64().unwrap() - w.as_f64().unwrap()).abs() < 1e-9 => Ok(()),
        _ if got == want => Ok(()),
        _ => Err(format!("{at}: got {got}, want {want}")),
    }
}

#[test]
fn req_agt_002_005_to_009_explain_vectors() {
    let src = std::fs::read_to_string(repo("conformance/explain.yaml")).unwrap();
    let (root, problems) = iron_core::yaml::parse(&src);
    assert!(problems.iter().all(|p| !p.syntax), "{problems:?}");
    let root = root.unwrap();
    let cases = root.get("cases").unwrap().items().unwrap();
    assert!(cases.len() >= 10, "expected at least 10 cases, found {}", cases.len());
    for case in cases {
        let name = case.get("name").unwrap().as_str().unwrap();
        let expect = case.get("expect").unwrap();
        match (explain(&files(case.get("files")), &query(case.get("query").unwrap())), expect.get("diagnostics")) {
            (Ok(answer), None) => {
                if let Some(want) = expect.get("json") {
                    contains(&answer.json, &to_json(&value(want)), "").unwrap_or_else(|e| panic!("case '{name}': {e}\n{:#}", answer.json));
                }
                let text = format!("{}{}", answer.json, answer.text);
                for absent in expect.get("absent").and_then(Node::items).unwrap_or_default() {
                    let absent = absent.as_str().unwrap();
                    assert!(!text.contains(absent), "case '{name}': '{absent}' appears in\n{text}");
                }
            }
            (Err(report), Some(want)) => {
                let got: BTreeSet<(String, String)> = report
                    .diagnostics
                    .iter()
                    .filter(|d| d.severity == Severity::Error)
                    .map(|d| (d.location.path.clone(), d.requirement.unwrap_or("-").to_string()))
                    .collect();
                let want: BTreeSet<(String, String)> = want
                    .items()
                    .unwrap()
                    .iter()
                    .map(|d| (d.get("path").unwrap().as_str().unwrap().into(), d.get("requirement").unwrap().as_str().unwrap().into()))
                    .collect();
                assert_eq!(got, want, "case '{name}'");
            }
            (Ok(answer), Some(_)) => panic!("case '{name}': expected diagnostics, got {:#}", answer.json),
            (Err(report), None) => panic!("case '{name}': unexpected diagnostics {:#?}", report.diagnostics),
        }
    }
}

#[test]
fn req_agt_009_effective_config_written_back_validates_with_the_same_fields() {
    let project = iron_core::project::load(&repo("examples/greenhouse")).unwrap();
    let answer = explain(&project, &Query::Effective(None)).unwrap();
    let (tags, commands) = answer.text.split_once("\n# config/commands\n").unwrap();
    let tags = tags.strip_prefix("# config/tags\n").unwrap();
    let written: Files = [("config/tags/effective.yaml", tags), ("config/commands/effective.yaml", commands)]
        .into_iter()
        .map(|(f, t)| (f.to_string(), t.to_string()))
        .collect();
    let report = iron_core::validate(&written);
    assert!(report.diagnostics.is_empty(), "{:#?}", report.diagnostics);
    let (before, after) = (manifest::build(&project).unwrap(), manifest::build(&written).unwrap());
    assert_eq!(before.tags.keys().collect::<Vec<_>>(), after.tags.keys().collect::<Vec<_>>());
    for (path, t) in &before.tags {
        assert_eq!(to_json(&manifest_config(&t.at.config)), to_json(&manifest_config(&after.tags[path].at.config)), "{path}");
        assert!(after.tags[path].defaults.is_empty(), "{path}");
    }
    for (path, c) in &before.commands {
        assert_eq!(c.config, after.commands[path].config, "{path}");
    }
}

fn manifest_config(config: &[(String, iron_core::edit::Value)]) -> iron_core::edit::Value {
    iron_core::edit::Value::Map(config.to_vec())
}

#[test]
fn req_agt_004_the_manifest_depends_only_on_the_files() {
    let project = iron_core::project::load(&repo("examples/greenhouse")).unwrap();
    let first = explain(&project, &Query::Manifest).unwrap().text;
    assert_eq!(first, explain(&project, &Query::Manifest).unwrap().text);
    let root = repo("").canonicalize().unwrap();
    assert!(!first.contains(root.to_str().unwrap()));
    let doc: Json = serde_json::from_str(&first).unwrap();
    assert_eq!(doc["tags"].as_object().unwrap().len(), 15);
    assert_eq!(doc["tags"]["zone_1.vpd"]["evaluated_on"], "edge");
}
