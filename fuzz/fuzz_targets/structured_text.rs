#![no_main]

use iron_core::{plc, sim, Files};
use iron_fuzz::text;
use libfuzzer_sys::fuzz_target;

const PROJECT: [(&str, &str); 4] = [
    ("config/connections.yaml", "p: { host: 127.0.0.1 }\n"),
    ("config/tags/a.yaml", "a:\n  out: { source: \"modbus://p/discrete/0\", type: bool }\n"),
    ("config/commands/a.yaml", "a:\n  go: { target: \"modbus://p/coil/0\", type: bool }\n"),
    (
        "test/sim/scenarios/s.yaml",
        "timeline:\n  - { t: 0s, command: { a.go: true } }\nassertions:\n  - { at: 300ms, expect: { a.out: true } }\n",
    ),
];

fuzz_target!(|data: &[u8]| {
    let mut files: Files = PROJECT.into_iter().map(|(file, text)| (file.to_string(), text.to_string())).collect();
    files.insert("plc/p/main.st".to_string(), text(data).into_owned());
    let report = plc::validate(&files);
    for d in &report.diagnostics {
        assert!(d.location.line >= 1 && d.location.col >= 1, "{d:?}");
    }
    assert_eq!(sim::test(&files, sim::TIME_LIMIT).is_ok(), report.is_valid());
});
