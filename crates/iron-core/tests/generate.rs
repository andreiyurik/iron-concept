mod common;

use common::{expected_refusals, files, refusals};
use iron_config::yaml::Node;
use iron_core::generate::{diff, generate, Primitive, Request, PRIMITIVES};
use iron_testkit::repo;
use std::collections::BTreeMap;

fn arguments(n: &Node) -> (String, String, BTreeMap<String, String>) {
    let mut args: BTreeMap<String, String> =
        n.entries().unwrap().iter().map(|e| (e.key.clone(), e.value.as_str().unwrap().to_string())).collect();
    let (what, name) = (args.remove("what").unwrap(), args.remove("name").unwrap());
    (what, name, args)
}

#[test]
fn req_cli_012_to_017_generate_vectors() {
    let src = std::fs::read_to_string(repo::path("conformance/generate.yaml")).unwrap();
    let (root, problems) = iron_config::yaml::parse(&src);
    assert!(problems.iter().all(|p| !p.syntax), "{problems:?}");
    let root = root.unwrap();
    let cases = root.get("cases").unwrap().items().unwrap();
    assert!(cases.len() >= 17, "expected at least 17 cases, found {}", cases.len());
    for case in cases {
        let name = case.get("name").unwrap().as_str().unwrap();
        let (what, entry, given) = arguments(case.get("generate").unwrap());
        let expect = case.get("expect").unwrap();
        let primitive = Primitive::find(&what).unwrap();
        let request = match (Request::new(primitive, &entry, &given), expect.get("error").and_then(Node::as_str)) {
            (Ok(request), None) => request,
            (Err(error), Some(want)) => {
                assert!(error.contains(want), "case '{name}': {error}");
                continue;
            }
            (Ok(request), Some(_)) => panic!("case '{name}': expected an argument error, got {request:#?}"),
            (Err(error), None) => panic!("case '{name}': {error}"),
        };
        match (generate(&files(case.get("files")), &request), expect.get("diagnostics")) {
            (Ok(done), None) => {
                let want = files(expect.get("files"));
                for (file, text) in &want {
                    assert_eq!(
                        done.changed.get(file),
                        Some(text),
                        "case '{name}', {file}:\n{}",
                        done.changed.get(file).map_or("", String::as_str)
                    );
                }
                assert_eq!(done.changed.keys().collect::<Vec<_>>(), want.keys().collect::<Vec<_>>(), "case '{name}'");
                assert!(done.report.is_valid(), "case '{name}': {}", done.report.text());
                let notes = expect.get("notes").and_then(Node::as_f64).unwrap() as usize;
                assert_eq!(request.notes.len(), notes, "case '{name}': {:?}", request.notes);
            }
            (Err(report), Some(want)) => assert_eq!(refusals(&report), expected_refusals(want), "case '{name}':\n{}", report.text()),
            (Ok(done), Some(_)) => panic!("case '{name}': expected a refusal, got {:#?}", done.changed),
            (Err(report), None) => panic!("case '{name}': refused:\n{}", report.text()),
        }
    }
}

#[test]
fn req_cli_015_a_diff_is_one_unified_hunk_with_three_lines_of_context() {
    let before = "a:\n  x: 1\n  y: 2\n";
    let after = "a:\n  x: 1\n  z: 3\n  y: 2\n";
    assert_eq!(diff("f.yaml", before, after), "--- a/f.yaml\n+++ b/f.yaml\n@@ -1,3 +1,4 @@\n a:\n   x: 1\n+  z: 3\n   y: 2\n");
    assert_eq!(diff("n.yaml", "", "a: 1\n"), "--- a/n.yaml\n+++ b/n.yaml\n@@ -0,0 +1,1 @@\n+a: 1\n");
    assert_eq!(diff("s.yaml", "a: 1\n", "a: 2\n"), "--- a/s.yaml\n+++ b/s.yaml\n@@ -1,1 +1,1 @@\n-a: 1\n+a: 2\n");
    let long = "1\n2\n3\n4\n5\n6\n7\n8\n";
    let longer = "1\n2\n3\n4\nx\n5\n6\n7\n8\n";
    assert_eq!(diff("l.yaml", long, longer), "--- a/l.yaml\n+++ b/l.yaml\n@@ -2,6 +2,7 @@\n 2\n 3\n 4\n+x\n 5\n 6\n 7\n");
}

#[test]
fn req_cli_012_every_primitive_is_a_choice_of_generate() {
    let what = &iron_core::ops::find("generate").unwrap().params[0];
    let names: Vec<&str> = PRIMITIVES.iter().map(|p| p.name).collect();
    assert_eq!(what.choices[..names.len()], names[..]);
}
