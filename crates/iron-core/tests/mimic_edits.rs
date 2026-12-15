mod common;

use common::{refusals, Refusals};
use iron_config::mimic::is_mimic_file;
use iron_core::edit::apply_json;
use iron_core::Files;
use iron_testkit::repo;
use serde_json::Value;

fn shaped(case: &Value, files: &Value) -> Files {
    let crlf = case["line_endings"] == "crlf";
    let bom = if case["bom"] == true { "\u{feff}" } else { "" };
    files
        .as_object()
        .into_iter()
        .flatten()
        .map(|(file, text)| {
            let text = text.as_str().unwrap_or_default();
            let text = if is_mimic_file(file) && crlf { text.replace('\n', "\r\n") } else { text.to_string() };
            let text = if is_mimic_file(file) { format!("{bom}{text}") } else { text };
            (file.clone(), text)
        })
        .collect()
}

fn expected_refusals(want: &Value) -> Refusals {
    let field = |d: &Value, k: &str| d[k].as_str().unwrap_or("-").to_string();
    want.as_array().into_iter().flatten().map(|d| (field(d, "path"), field(d, "requirement"))).collect()
}

fn project(case: &Value) -> Files {
    match case["project"].as_str() {
        Some(example) => iron_config::load(&repo::path(example)).unwrap(),
        None => shaped(case, &case["files"]),
    }
}

#[test]
fn req_cfg_016_017_018_019_mimic_edit_vectors() {
    let doc = repo::vector("mimic-edits.yaml");
    let cases = doc["cases"].as_array().unwrap();
    assert!(cases.len() >= 39, "expected at least 39 cases, found {}", cases.len());
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let files = project(case);
        let edits = case["edits"].as_array().unwrap();
        let expect = &case["expect"];
        match apply_json(&files, edits) {
            Ok(changed) if !expect["replace"].is_null() => {
                let replace = &expect["replace"];
                let file = replace["file"].as_str().unwrap();
                let (from, to) = (replace["from"].as_str().unwrap(), replace["to"].as_str().unwrap());
                assert_eq!(files[file].matches(from).count(), 1, "case '{name}': '{from}' must occur once");
                assert_eq!(changed.get(file), Some(&files[file].replacen(from, to, 1)), "case '{name}'");
                assert_eq!(changed.len(), 1, "case '{name}'");
            }
            Ok(changed) if expect["diagnostics"].is_null() => {
                assert_eq!(changed, shaped(case, &expect["files"]), "case '{name}'");
            }
            Ok(changed) => panic!("case '{name}': expected a refusal, got {changed:#?}"),
            Err(report) if !expect["diagnostics"].is_null() => {
                assert_eq!(refusals(&report), expected_refusals(&expect["diagnostics"]), "case '{name}':\n{:#?}", report.diagnostics);
            }
            Err(report) => panic!("case '{name}': refused:\n{:#?}", report.diagnostics),
        }
    }
}
