//! The `iron` binary end to end: output and exit codes (`docs/specs/cli.md`).

use std::path::PathBuf;
use std::process::Command;

fn iron(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_iron")).args(args).output().unwrap();
    (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

fn greenhouse() -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/greenhouse").to_string_lossy().into_owned()
}

#[test]
fn valid_project_exits_zero() {
    let (code, out, _) = iron(&["validate", &greenhouse()]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("15 tags, 1 command — valid"), "{out}");
}

#[test]
fn json_output_is_the_report() {
    let (code, out, _) = iron(&["validate", &greenhouse(), "--json"]);
    assert_eq!(code, 0);
    let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(doc["status"], "ok");
    assert_eq!(doc["tags"], 15);
    assert_eq!(doc["diagnostics"].as_array().unwrap().len(), 0);
}

#[test]
fn invalid_project_exits_one_with_a_located_diagnostic() {
    let dir = std::env::temp_dir().join(format!("iron-cli-test-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("config/tags")).unwrap();
    std::fs::write(
        dir.join("config/tags/a.yaml"),
        "a:\n  t:\n    source: \"modbus://h/holding/40001\"\n    type: uint16\n    unit: x\n    range: [0, 9]\n",
    )
    .unwrap();
    let (code, out, _) = iron(&["validate", dir.to_str().unwrap()]);
    let (jcode, json, _) = iron(&["validate", dir.to_str().unwrap(), "--json"]);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!((code, jcode), (1, 1), "{out}");
    assert!(out.contains("config/tags/a.yaml:3:13  a.t.source"), "{out}");
    assert!(out.contains("IRON-E013 · REQ-DRV-009"), "{out}");
    let doc: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(doc["status"], "invalid");
    assert_eq!(doc["diagnostics"][0]["requirement"], "REQ-DRV-009");
    assert_eq!(doc["diagnostics"][0]["location"]["line"], 3);
}

#[test]
fn environment_and_usage_errors_exit_two() {
    assert_eq!(iron(&["validate", "/nonexistent-iron-project"]).0, 2);
    assert_eq!(iron(&["frobnicate"]).0, 2);
    assert_eq!(iron(&[]).0, 2);
    assert_eq!(iron(&["version"]).0, 0);
}

#[test]
fn simulation_scenarios_run_and_report() {
    let (code, out, _) = iron(&["test", "--sim", &greenhouse()]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("✅ frost_night") && out.contains("1 passed"), "{out}");
    let (_, json, _) = iron(&["test", "--sim", &greenhouse(), "--json"]);
    let doc: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(doc["status"], "ok");
    assert_eq!(doc["scenarios"][0]["name"], "frost_night");
    assert_eq!(iron(&["test", &greenhouse()]).0, 2);
}

fn scratch_project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("iron-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("config/tags")).unwrap();
    std::fs::write(
        dir.join("config/tags/site.yaml"),
        "site:\n  power: { source: \"modbus://plc-01/holding/0x0100\", type: float32, unit: kW, range: [0, 100] }\n",
    )
    .unwrap();
    dir
}

fn iron_in(dir: &std::path::Path, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_iron")).args(args).current_dir(dir).stdin(std::process::Stdio::null()).output().unwrap();
    (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

// REQ-TYP-002, REQ-TYP-003, REQ-TYP-005: an .xlsx sheet through the binary.
#[test]
fn imports_an_io_list() {
    let dir = scratch_project("import");
    let xlsx = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/io-list.xlsx");
    let xlsx = xlsx.to_str().unwrap();
    let map = "Tag No=name, Description=description, Address=source, Range Min=range.0, Range Max=range.1, Unit=unit";
    let (code, _, err) = iron_in(&dir, &["generate", "from-io-list", xlsx, "--area", "boiler", "--connection", "plc-01"]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains(&format!("--map \"{map}\"")), "{err}");
    let args = ["generate", "from-io-list", xlsx, "--area", "boiler", "--connection", "plc-01", "--map", map];
    let (code, out, err) = iron_in(&dir, &args);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("2 tags generated") && out.contains("1 row skipped"), "{out}");
    let tags = std::fs::read_to_string(dir.join("config/tags/boiler.yaml")).unwrap();
    assert!(tags.contains("source: modbus://plc-01/holding/0\n") && tags.contains("source: modbus://plc-01/coil/16\n"), "{tags}");
    let report = std::fs::read_to_string(dir.join("import-report.md")).unwrap();
    assert!(report.contains("| 5 | no address |") && report.contains("| 3 | `40001` | `modbus://plc-01/holding/0` |"), "{report}");
    assert_eq!(iron_in(&dir, &["validate"]).0, 0);
    let (code, out, _) = iron_in(&dir, &args);
    assert!(code == 0 && out.contains("0 tags generated"), "{out}");
    assert_eq!(std::fs::read_to_string(dir.join("config/tags/boiler.yaml")).unwrap(), tags);
    std::fs::remove_dir_all(dir).unwrap();
}
