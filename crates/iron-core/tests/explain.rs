mod common;

use common::{refusals, Refusals};
use iron_core::explain::{explain, Query};
use iron_core::manifest;
use iron_core::Files;
use iron_testkit::json::contains;
use iron_testkit::repo::{self, vector};
use serde_json::Value as Json;

fn files(j: &Json) -> Files {
    j.as_object().into_iter().flatten().map(|(file, text)| (file.clone(), text.as_str().unwrap().to_string())).collect()
}

fn query(j: &Json) -> Query {
    match (j.as_str(), j.as_object().and_then(|o| o.iter().next())) {
        (Some("overview"), _) => Query::Overview,
        (Some("manifest"), _) => Query::Manifest,
        (Some("effective"), _) => Query::Effective(None),
        (_, Some((key, value))) => {
            let arg = value.as_str().unwrap().to_string();
            match key.as_str() {
                "ref" => Query::Ref(arg),
                "area" => Query::Area(arg),
                "mimic" => Query::Mimic(arg),
                "effective" => Query::Effective(Some(arg)),
                other => panic!("unknown query {other}"),
            }
        }
        _ => panic!("unknown query {j}"),
    }
}

#[test]
fn req_agt_002_005_to_009_014_021_cli_029_typ_018_explain_vectors() {
    let doc = vector("explain.yaml");
    let cases = doc["cases"].as_array().unwrap();
    assert!(cases.len() >= 10, "expected at least 10 cases, found {}", cases.len());
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let expect = &case["expect"];
        match (explain(&files(&case["files"]), &query(&case["query"])), expect.get("diagnostics")) {
            (Ok(answer), None) => {
                if let Some(want) = expect.get("json") {
                    contains(&answer.json, want, "").unwrap_or_else(|e| panic!("case '{name}': {e}\n{:#}", answer.json));
                }
                for present in expect["present"].as_array().into_iter().flatten() {
                    let present = present.as_str().unwrap();
                    assert!(answer.text.contains(present), "case '{name}': '{present}' missing from\n{}", answer.text);
                }
                let text = format!("{}{}", answer.json, answer.text);
                for absent in expect["absent"].as_array().into_iter().flatten() {
                    let absent = absent.as_str().unwrap();
                    assert!(!text.contains(absent), "case '{name}': '{absent}' appears in\n{text}");
                }
            }
            (Err(report), Some(want)) => {
                let got = refusals(&report);
                let want: Refusals = want
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|d| (d["path"].as_str().unwrap().into(), d["requirement"].as_str().unwrap().into()))
                    .collect();
                assert_eq!(got, want, "case '{name}'");
            }
            (Ok(answer), Some(_)) => panic!("case '{name}': expected diagnostics, got {:#}", answer.json),
            (Err(report), None) => panic!("case '{name}': unexpected diagnostics {:#?}", report.diagnostics),
        }
    }
}

fn round_trip(project: &Files) {
    let answer = explain(project, &Query::Effective(None)).unwrap();
    let (tags, commands) = answer.text.split_once("\n# config/commands\n").unwrap();
    let tags = tags.strip_prefix("# config/tags\n").unwrap();
    let written: Files = [("config/tags/effective.yaml", tags), ("config/commands/effective.yaml", commands)]
        .into_iter()
        .map(|(f, t)| (f.to_string(), t.to_string()))
        .collect();
    let report = iron_core::validate(&written);
    assert!(report.is_valid(), "{:#?}\n{}", report.diagnostics, answer.text);
    let (before, after) = (manifest::build(project).unwrap(), manifest::build(&written).unwrap());
    assert_eq!(before.tags.keys().collect::<Vec<_>>(), after.tags.keys().collect::<Vec<_>>());
    for (path, t) in &before.tags {
        assert_eq!(t.to_json()["config"], after.tags[path].to_json()["config"], "{path}");
        assert!(after.tags[path].defaults.is_empty(), "{path}");
    }
    assert_eq!(before.commands.keys().collect::<Vec<_>>(), after.commands.keys().collect::<Vec<_>>());
    for (path, c) in &before.commands {
        assert_eq!(c.to_json()["config"], after.commands[path].to_json()["config"], "{path}");
    }
    assert_eq!(explain(&written, &Query::Effective(None)).unwrap().text, answer.text);
}

#[test]
fn req_agt_009_effective_config_written_back_validates_with_the_same_fields() {
    round_trip(&iron_core::project::load(&repo::path("examples/greenhouse")).unwrap());
    let tricky = [
        "boiler:",
        "  temperature:",
        "    source: \"modbus://plc_01/holding/0x0000\"",
        "    type: float32",
        "    unit: \"°C\"",
        "    description: \"Line: one # two\"",
        "    signal: \"- leading dash\"",
        "    range: [0, 200]",
        "    alarms:",
        "      high: { limit: 180, priority: 1, message: \"Hot, very hot\" }",
        "      low: { limit: 5, priority: 3, message: \"yes\", adjustable: false }",
        "  pump: { source: \"modbus://plc_01/coil/0x0001\", type: bool, description: \"007\", alarms: {} }",
        "",
    ]
    .join("\n");
    let more = "boiler:\n  pressure: { source: \"modbus://plc_01/holding/0x0002\", type: float32, unit: \"null\", range: [0, 10] }\n";
    let commands =
        "boiler:\n  pump: { target: \"modbus://plc_01/coil/0x0001\", type: bool, description: \"1e3\", feedback_tag: boiler.pump }\n";
    let project: Files = [
        ("config/tags/a.yaml".to_string(), tricky.to_string()),
        ("config/tags/b.yaml".to_string(), more.to_string()),
        ("config/commands/a.yaml".to_string(), commands.to_string()),
    ]
    .into();
    round_trip(&project);
}

#[test]
fn req_agt_005_every_form_refuses_an_invalid_project() {
    let project: Files = [("config/tags/a.yaml".to_string(), "a:\n  t:\n    type: float32\n".to_string())].into();
    for q in
        [Query::Manifest, Query::Ref("a.t".into()), Query::Area("a".into()), Query::Effective(None), Query::Effective(Some("a".into()))]
    {
        assert!(explain(&project, &q).is_err(), "{q:?}");
    }
}

#[test]
fn req_agt_004_the_manifest_depends_only_on_the_files() {
    let project = iron_core::project::load(&repo::path("examples/greenhouse")).unwrap();
    let first = explain(&project, &Query::Manifest).unwrap().text;
    assert_eq!(first, explain(&project, &Query::Manifest).unwrap().text);
    let root = repo::path("").canonicalize().unwrap();
    assert!(!first.contains(root.to_str().unwrap()));
    let doc: Json = serde_json::from_str(&first).unwrap();
    assert_eq!(doc["tags"].as_object().unwrap().len(), 15);
    assert_eq!(doc["tags"]["zone_1.vpd"]["evaluated_on"], "edge");
}
