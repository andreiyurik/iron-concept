use iron_core::scaffold::{scaffold, Template, AGENTS_MD, COLLABORATION};
use iron_testkit::dir::TempDir;
use iron_testkit::repo;

#[test]
fn req_cli_002_every_template_validates_and_passes_its_scenarios() {
    for name in Template::NAMES {
        let files = scaffold(Template::parse(name).unwrap()).unwrap();
        let report = iron_core::validate(&files);
        assert!(report.is_valid(), "{name}: {:#?}", report.diagnostics);
        assert!(report.tags > 0, "{name}");
        let outcomes = iron_core::sim::test(&files, iron_core::sim::TIME_LIMIT).unwrap();
        assert!(outcomes.iter().all(|o| o.passed), "{name}: {outcomes:#?}");
    }
}

#[test]
fn req_cli_004_blank_holds_only_tags_and_the_collaboration_files() {
    let files = scaffold(Template::Blank).unwrap();
    assert!(files.keys().all(|f| COLLABORATION.iter().any(|(path, _)| path == f) || f.starts_with("config/tags/")), "{:?}", files.keys());
    assert!(files.keys().any(|f| f.starts_with("config/tags/")));
}

#[test]
fn every_site_template_matches_its_example_byte_for_byte() {
    for name in ["greenhouse", "pump_station", "boiler"] {
        let mut files = scaffold(Template::parse(name).unwrap()).unwrap();
        for (path, text) in COLLABORATION {
            assert_eq!(files.remove(path).as_deref(), Some(text), "{path}");
        }
        let example = iron_core::project::load(&repo::path(&format!("examples/{name}"))).unwrap();
        assert_eq!(files, example, "{name}");
    }
}

#[test]
fn every_template_is_named_once_and_parses_back() {
    assert_eq!(Template::ALL.map(Template::name), Template::NAMES);
    assert!(Template::ALL.iter().all(|t| Template::parse(t.name()) == Ok(*t)));
}

#[test]
fn planned_and_unknown_templates_are_refused_by_name() {
    assert!(Template::parse("workshop").unwrap_err().contains("does not exist yet"));
    assert!(Template::parse("nope").unwrap_err().contains("blank, greenhouse, pump_station, boiler"));
}

#[test]
fn req_cfg_010_blank_is_exactly_what_its_edit_operations_produce() {
    let mut files = scaffold(Template::Blank).unwrap();
    COLLABORATION.iter().for_each(|(path, _)| drop(files.remove(*path)));
    let edits = Template::Blank.edits();
    assert!(!edits.is_empty());
    assert_eq!(files, iron_core::edit::apply(&iron_core::Files::new(), &edits).unwrap());
    assert!([Template::Greenhouse, Template::PumpStation, Template::Boiler].iter().all(|t| t.edits().is_empty()));
}

#[test]
fn the_agents_md_example_validates() {
    let yaml = AGENTS_MD.split("```yaml\n").nth(1).and_then(|rest| rest.split("```").next()).unwrap();
    let files: iron_core::Files = [("config/tags/example.yaml".to_string(), yaml.to_string())].into();
    let report = iron_core::validate(&files);
    assert!(report.diagnostics.is_empty(), "{:#?}", report.diagnostics);
    assert_eq!(report.tags, 1);
}

#[test]
fn req_cli_003_a_failed_write_leaves_nothing_behind() {
    let scratch = TempDir::new("core-rollback");
    let root = scratch.join("root");
    let files: iron_core::Files = [("a".to_string(), "x".to_string()), ("a/b".to_string(), "y".to_string())].into();
    let err = iron_core::project::create(&root.join("p"), &files).unwrap_err();
    assert!(err.to_string().contains("a/b") || err.to_string().contains('a'), "{err}");
    assert!(!root.exists(), "{root:?} left behind");
    assert!(iron_core::project::create(std::path::Path::new(""), &files).is_err());
}
