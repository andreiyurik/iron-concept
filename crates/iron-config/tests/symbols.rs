use iron_config::{validate, Files};
use iron_testkit::repo;
use std::path::Path;

const LIBRARY: &str = "ui/src/lib/symbols";

fn symbol_files() -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut categories: Vec<_> =
        std::fs::read_dir(repo::path(LIBRARY)).unwrap().map(|e| e.unwrap().path()).filter(|p| p.is_dir()).collect();
    categories.sort();
    for category in categories {
        let mut files: Vec<_> = std::fs::read_dir(&category).unwrap().map(|e| e.unwrap().path()).collect();
        files.sort();
        for file in files.iter().filter(|f| f.extension().is_some_and(|x| x == "svg")) {
            let stem = file.file_stem().unwrap().to_string_lossy().into_owned();
            found.push((stem, std::fs::read_to_string(file).unwrap()));
        }
    }
    found
}

fn on_the_pump_station(mimic: &str) -> Vec<String> {
    let mut files: Files = iron_config::load(&repo::path("examples/pump_station")).unwrap();
    files.insert("config/mimics/symbols.svg".into(), mimic.to_string());
    validate(&files).diagnostics.iter().map(|d| format!("{} {}:{} {}", d.code, d.location.file, d.location.line, d.message)).collect()
}

fn fixture(name: &str) -> String {
    std::fs::read_to_string(repo::path(&format!("ui/e2e/fixtures/{name}"))).unwrap()
}

#[test]
fn req_vis_032_every_library_symbol_is_a_valid_mimic_fragment_on_its_own() {
    let symbols = symbol_files();
    assert!(symbols.len() >= 50, "found {} symbols in {}", symbols.len(), Path::new(LIBRARY).display());
    for (stem, fragment) in &symbols {
        let mimic = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 160 160\">\n{fragment}</svg>\n");
        assert_eq!(on_the_pump_station(&mimic), Vec::<String>::new(), "{stem}");
        assert!(fragment.starts_with(&format!("<g id=\"{stem}\" ")), "{stem} is one <g> named for its file");
    }
}

#[test]
fn req_vis_032_every_library_symbol_placed_with_every_slot_bound_validates_against_the_pump_station() {
    let placed = fixture("symbols-placed.svg");
    assert_eq!(on_the_pump_station(&placed), Vec::<String>::new());
    for (stem, _) in symbol_files() {
        assert!(placed.contains(&format!("<g id=\"placed-{stem}\" ")), "{stem} is not placed in the fixture");
    }
    assert!(placed.matches("data-iron-tag=").count() >= 50, "the placed symbols carry their bindings");
}

#[test]
fn req_vis_032_the_pump_station_drawn_only_from_the_library_validates() {
    assert_eq!(on_the_pump_station(&fixture("symbols-demo.svg")), Vec::<String>::new());
}

#[test]
fn req_vis_031_single_slot_instances_of_every_slot_kind_validate_against_the_pump_station() {
    let single = fixture("symbols-single-slot.svg");
    assert_eq!(on_the_pump_station(&single), Vec::<String>::new());
    for kind in ["data-iron-tag=", "data-iron-fill=", "data-iron-format=", "data-iron-command="] {
        assert!(single.contains(kind), "no single-slot instance writes {kind}");
    }
    assert!(single.matches("<g id=\"").count() >= 10, "the single-slot fixture holds its instances");
}
