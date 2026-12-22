#![no_main]

use iron_core::{plcopen, Files};
use iron_fuzz::text;
use libfuzzer_sys::fuzz_target;

const PROJECT: [(&str, &str); 3] = [
    ("config/connections.yaml", "p: { host: 127.0.0.1 }\n"),
    ("config/tags/a.yaml", "a:\n  out: { source: \"modbus://p/discrete/0\", type: bool }\n"),
    ("config/commands/a.yaml", "a:\n  go: { target: \"modbus://p/coil/0\", type: bool }\n"),
];

fuzz_target!(|data: &[u8]| {
    let mut files: Files = PROJECT.into_iter().map(|(file, text)| (file.to_string(), text.to_string())).collect();
    let imported = match plcopen::import(&files, "p", "in.xml", &text(data)) {
        Ok(imported) => imported,
        Err(diagnostics) => return assert!(!diagnostics.is_empty(), "a refusal gives its reason"),
    };
    files.extend(imported.files);
    if let Ok(exported) = plcopen::export(&files, "p") {
        let again = plcopen::import(&files, "p", "out.xml", &exported.xml).expect("IRON reads what it wrote");
        assert_eq!(again.files, Files::new(), "out and in again changes nothing");
    }
});
