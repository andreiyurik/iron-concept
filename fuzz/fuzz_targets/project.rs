#![no_main]

use iron_core::{check, equipment, manifest, sim, Files};
use iron_fuzz::{text, Input};
use libfuzzer_sys::fuzz_target;

const PATHS: [&str; 8] = [
    "config/tags/a.yaml",
    "config/tags/zone/b.yaml",
    "config/commands/c.yaml",
    "config/connections.yaml",
    "config/historian.yaml",
    "config/iron.yaml",
    "test/sim/scenarios/s.yaml",
    "test/sim/scenarios/t.yaml",
];

fuzz_target!(|data: &[u8]| {
    let mut input = Input::new(data);
    let mut files = Files::new();
    while !input.is_empty() {
        let path = PATHS[usize::from(input.byte()) % PATHS.len()];
        files.insert(path.to_string(), text(input.until(0)).into_owned());
    }

    let checked = check(&files);
    for d in &checked.report.diagnostics {
        assert!(d.location.line >= 1 && d.location.col >= 1, "{d:?}");
    }
    if let Ok(built) = manifest::build(&files) {
        assert!(checked.report.is_valid(), "a manifest was built from an invalid project");
        let _ = built.to_json();
    }
    assert!(equipment::changes(&files, &files).is_empty());
    let _ = equipment::changes(&Files::new(), &files);
    if let Ok(outcomes) = sim::test(&files, sim::TIME_LIMIT) {
        assert_eq!(outcomes.len(), files.keys().filter(|f| f.starts_with("test/sim/scenarios/")).count());
    }
});
