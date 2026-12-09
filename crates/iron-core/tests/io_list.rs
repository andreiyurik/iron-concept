use iron_config::yaml::{Kind, Node};
use iron_core::io_list::{document_name, guess_all, import, map_arg, parse_map, sheet, Cell, Options};
use iron_core::{Files, Severity};
use std::collections::BTreeSet;
use std::path::PathBuf;

fn cell(n: &Node) -> Cell {
    match &n.kind {
        Kind::Scalar { text, quoted: true } => Cell::Text(text.clone()),
        Kind::Scalar { text, .. } if text == "~" => Cell::Empty,
        Kind::Scalar { text, .. } => text.parse().map_or_else(|_| Cell::Text(text.clone()), Cell::Number),
        _ => panic!("a cell is a scalar"),
    }
}

fn files(n: Option<&Node>) -> Files {
    n.and_then(Node::entries).unwrap_or_default().iter().map(|e| (e.key.clone(), e.value.as_str().unwrap().to_string())).collect()
}

fn rows(n: Option<&Node>) -> Vec<usize> {
    n.and_then(Node::items).unwrap_or_default().iter().map(|r| r.as_f64().unwrap() as usize).collect()
}

#[test]
fn req_typ_002_to_006_io_list_vectors() {
    let src = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../conformance/io-list.yaml")).unwrap();
    let (root, problems) = iron_config::yaml::parse(&src);
    assert!(problems.iter().all(|p| !p.syntax), "{problems:?}");
    let root = root.unwrap();
    let cases = root.get("cases").unwrap().items().unwrap();
    assert!(cases.len() >= 5, "expected at least 5 cases, found {}", cases.len());
    for case in cases {
        let name = case.get("name").unwrap().as_str().unwrap();
        let table = case.get("sheet").unwrap().items().unwrap().iter().map(|r| r.items().unwrap().iter().map(cell).collect()).collect();
        let text = |k: &str, default: &str| case.get(k).and_then(Node::as_str).unwrap_or(default).to_string();
        let (document, sheet_name) = (text("document", "io.xlsx"), text("sheet_name", "Sheet1"));
        let sheet = sheet(&sheet_name, 1, table);
        let mapping = parse_map(case.get("map").unwrap().as_str().unwrap(), &sheet.headers).unwrap();
        let opt = |k: &str| case.get("options").and_then(|o| o.get(k)).and_then(Node::as_str).map(str::to_string);
        let options = Options { area: opt("area"), connection: opt("connection") };
        let expect = case.get("expect").unwrap();
        match (import(&files(case.get("files")), &document, &sheet, &mapping, &options), expect.get("diagnostics")) {
            (Ok(done), None) => {
                let report = done.report(&document, &sheet_name);
                let want = files(expect.get("files"));
                for (file, text) in &want {
                    assert_eq!(
                        done.changed.get(file),
                        Some(text),
                        "case '{name}', {file}:\n{}\n{report}",
                        done.changed.get(file).map_or("", String::as_str)
                    );
                }
                assert_eq!(done.changed.keys().collect::<Vec<_>>(), want.keys().collect::<Vec<_>>(), "case '{name}'");
                assert_eq!(done.tags.len(), expect.get("tags").unwrap().as_f64().unwrap() as usize, "case '{name}':\n{report}");
                assert_eq!(done.skipped.iter().map(|s| s.0).collect::<Vec<_>>(), rows(expect.get("skipped")), "case '{name}':\n{report}");
                assert_eq!(
                    done.conversions.iter().map(|s| s.0).collect::<Vec<_>>(),
                    rows(expect.get("conversions")),
                    "case '{name}':\n{report}"
                );
                assert_eq!(
                    done.assumptions.iter().map(|s| s.0).collect::<Vec<_>>(),
                    rows(expect.get("assumptions")),
                    "case '{name}':\n{report}"
                );
                for (row, _) in &done.skipped {
                    assert!(report.contains(&format!("| {row} |")), "case '{name}': row {row} missing from the report\n{report}");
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
                    .map(|d| {
                        let field = |k: &str| d.get(k).and_then(Node::as_str).unwrap_or("-").to_string();
                        (field("path"), field("requirement"))
                    })
                    .collect();
                assert_eq!(got, want, "case '{name}'");
            }
            (Ok(done), Some(_)) => panic!("case '{name}': expected a refusal, got {:#?}", done.changed),
            (Err(report), None) => panic!("case '{name}': refused:\n{:#?}", report.diagnostics),
        }
    }
}

#[test]
fn a_printed_map_reads_back() {
    let headers: Vec<String> = ["Tag No", "Range, Min", "A=B"].map(String::from).to_vec();
    let mapping = guess_all(&headers);
    let mut wanted = mapping.clone();
    wanted.insert(2, iron_core::io_list::Field::Unit);
    let arg = map_arg(&wanted, &headers);
    assert_eq!(arg, "Tag No=name, \"Range, Min\"=range.0, \"A=B\"=unit");
    assert_eq!(parse_map(&arg, &headers).unwrap(), wanted);
    assert!(parse_map("Tag No=name, Tag No=description", &headers).unwrap_err().contains("both"));
}

#[test]
fn req_typ_006_a_file_outside_the_project_is_cited_by_its_name_never_its_path() {
    let root = std::env::temp_dir().join(format!("iron-evidence-{}", std::process::id()));
    std::fs::create_dir_all(root.join("docs")).unwrap();
    std::fs::write(root.join("docs/io.xlsx"), b"").unwrap();
    let inside = root.join("docs/io.xlsx");
    assert_eq!(document_name(&root, inside.to_str().unwrap()), "docs/io.xlsx");
    assert_eq!(document_name(&root, "./docs/io.xlsx"), "docs/io.xlsx");
    assert_eq!(document_name(&root, "docs/io.xlsx"), "docs/io.xlsx");
    assert_eq!(document_name(&root, "../elsewhere/IO list.xlsx"), "IO list.xlsx");
    assert_eq!(document_name(&root, "/home/someone/Downloads/IO list.xlsx"), "IO list.xlsx");
    std::fs::remove_dir_all(root).unwrap();
}
