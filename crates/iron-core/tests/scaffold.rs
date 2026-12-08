use iron_core::scaffold::{scaffold, Template, AGENTS_MD};
use std::path::PathBuf;

fn greenhouse_example() -> iron_core::Files {
    iron_core::project::load(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/greenhouse")).unwrap()
}

#[test]
fn req_cli_002_every_template_validates_and_passes_its_scenarios() {
    for name in Template::NAMES {
        let files = scaffold(Template::parse(name).unwrap()).unwrap();
        let report = iron_core::validate(&files);
        assert!(report.is_valid(), "{name}: {:#?}", report.diagnostics);
        assert!(report.tags > 0, "{name}");
        let outcomes = iron_core::sim::test(&files).unwrap();
        assert!(outcomes.iter().all(|o| o.passed), "{name}: {outcomes:#?}");
    }
}

#[test]
fn req_cli_004_blank_holds_only_tags_and_agents_md() {
    let files = scaffold(Template::Blank).unwrap();
    assert!(files.keys().all(|f| f == "AGENTS.md" || f.starts_with("config/tags/")), "{:?}", files.keys());
    assert!(files.keys().any(|f| f.starts_with("config/tags/")));
}

#[test]
fn req_cfg_010_greenhouse_is_the_example_byte_for_byte() {
    let mut files = scaffold(Template::Greenhouse).unwrap();
    assert_eq!(files.remove("AGENTS.md").as_deref(), Some(AGENTS_MD));
    assert_eq!(files, greenhouse_example());
}

#[test]
fn planned_and_unknown_templates_are_refused_by_name() {
    assert!(Template::parse("pump_station").unwrap_err().contains("does not exist yet"));
    assert!(Template::parse("nope").unwrap_err().contains("blank, greenhouse"));
}
