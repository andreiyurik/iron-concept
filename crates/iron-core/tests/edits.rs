//! Runs `conformance/edits.yaml` through the edit operations (REQ-CFG-006, REQ-CFG-007, REQ-CFG-008).

use iron_core::edit::{apply, path, Edit, Value};
use iron_core::yaml::{Kind, Node};
use iron_core::{Files, Severity};
use std::collections::BTreeSet;
use std::path::PathBuf;

fn value(n: &Node) -> Value {
    match &n.kind {
        Kind::Scalar { text, quoted: true } => Value::Text(text.clone()),
        Kind::Scalar { text, quoted: false } => Value::Raw(text.clone()),
        Kind::Seq(items) => Value::Seq(items.iter().map(value).collect()),
        Kind::Map(entries) => Value::Map(entries.iter().map(|e| (e.key.clone(), value(&e.value))).collect()),
    }
}

fn files(n: Option<&Node>) -> Files {
    n.and_then(Node::entries).unwrap_or_default().iter().map(|e| (e.key.clone(), e.value.as_str().unwrap().to_string())).collect()
}

fn edit(n: &Node) -> Edit {
    let field = |k: &str| n.get(k).and_then(Node::as_str).unwrap_or_default().to_string();
    let (file, at) = (field("file"), path(&field("path")));
    match field("op").as_str() {
        "set" => Edit::Set { file, path: at, value: value(n.get("value").unwrap()) },
        "add" => Edit::Add { file, path: at, key: field("key"), value: value(n.get("value").unwrap()) },
        "remove" => Edit::Remove { file, path: at },
        op => panic!("unknown op {op}"),
    }
}

#[test]
fn edit_vectors() {
    let src = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../conformance/edits.yaml")).unwrap();
    let (root, problems) = iron_core::yaml::parse(&src);
    assert!(problems.iter().all(|p| !p.syntax), "{problems:?}");
    let root = root.unwrap();
    let cases = root.get("cases").unwrap().items().unwrap();
    assert!(cases.len() >= 9, "expected at least 9 cases, found {}", cases.len());
    for case in cases {
        let name = case.get("name").unwrap().as_str().unwrap();
        let edits: Vec<Edit> = case.get("edits").unwrap().items().unwrap_or_default().iter().map(edit).collect();
        let expect = case.get("expect").unwrap();
        match (apply(&files(case.get("files")), &edits), expect.get("diagnostics")) {
            (Ok(changed), None) => {
                let want = files(expect.get("files"));
                for (file, text) in &want {
                    assert_eq!(changed.get(file), Some(text), "case '{name}', {file}:\n{}", changed.get(file).map_or("", String::as_str));
                }
                assert_eq!(changed.keys().collect::<Vec<_>>(), want.keys().collect::<Vec<_>>(), "case '{name}'");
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
                    .map(|d| {
                        let field = |k: &str| d.get(k).and_then(Node::as_str).unwrap_or("-").to_string();
                        (field("path"), field("requirement"))
                    })
                    .collect();
                assert_eq!(got, want, "case '{name}':\n{:#?}", report.diagnostics);
            }
            (Ok(changed), Some(_)) => panic!("case '{name}': expected a refusal, got {changed:#?}"),
            (Err(report), None) => panic!("case '{name}': refused:\n{:#?}", report.diagnostics),
        }
    }
}
