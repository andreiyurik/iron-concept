use std::path::{Path, PathBuf};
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

#[test]
fn req_typ_002_003_005_imports_an_io_list() {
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

fn scratch(name: &str) -> PathBuf {
    let dir = scratch_project(name);
    std::fs::remove_dir_all(&dir).unwrap();
    dir
}

#[test]
fn req_cli_002_a_scaffolded_project_validates_and_runs_its_scenarios() {
    for template in ["blank", "greenhouse"] {
        let dir = scratch(&format!("scaffold-{template}"));
        let path = dir.to_str().unwrap();
        let (code, out, err) = iron(&["new", path, "--template", template]);
        assert_eq!(code, 0, "{out}{err}");
        let (vcode, vout, _) = iron(&["validate", path]);
        let (scode, sout, _) = iron(&["test", "--sim", path]);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!((vcode, scode), (0, 0), "{template}: {vout}{sout}");
    }
}

#[test]
fn req_cli_003_new_refuses_a_non_empty_directory_and_writes_nothing() {
    let dir = scratch("new-taken");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("notes.txt"), "mine").unwrap();
    let (code, _, err) = iron(&["new", dir.to_str().unwrap()]);
    let left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("not empty"), "{err}");
    assert_eq!(left, vec!["notes.txt"]);
    let (code, _, err) = iron(&["new", ""]);
    assert_eq!(code, 2);
    assert!(err.contains("no project directory"), "{err}");
}

#[test]
fn req_cli_004_new_defaults_to_blank_with_tags_and_agents_md_only() {
    let dir = scratch("new-blank");
    let (code, _, err) = iron(&["new", dir.to_str().unwrap()]);
    let mut top: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    let config: Vec<_> = std::fs::read_dir(dir.join("config")).unwrap().map(|e| e.unwrap().file_name()).collect();
    let agents = std::fs::read_to_string(dir.join("AGENTS.md")).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(code, 0, "{err}");
    top.sort();
    assert_eq!(top, ["AGENTS.md", "config"]);
    assert_eq!(config, vec!["tags"]);
    assert_eq!(agents, iron(&["agent", "skill"]).1);
}

#[test]
fn new_refuses_templates_that_do_not_exist_yet() {
    let dir = scratch("new-planned");
    let (code, _, err) = iron(&["new", dir.to_str().unwrap(), "--template", "pump_station"]);
    assert_eq!(code, 2);
    assert!(err.contains("does not exist yet"), "{err}");
    assert!(!dir.exists());
}

#[test]
fn req_agt_006_explain_a_tag_as_text_and_as_its_manifest_entry() {
    let (code, text, _) = iron_in(Path::new(&greenhouse()), &["explain", "zone_1.vpd"]);
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("inputs      zone_1.air_temperature, zone_1.humidity — evaluated on the edge"), "{text}");
    assert!(text.contains("owned by    single-process (area zone_1)"), "{text}");
    let (code, json, _) = iron_in(Path::new(&greenhouse()), &["explain", "zone_1.vpd", "--json"]);
    assert_eq!(code, 0);
    let doc: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(doc["tags"]["zone_1.vpd"]["file"], "config/tags/zone_1.yaml");
    assert_eq!(doc["tags"]["zone_1.air_temperature"], serde_json::Value::Null);
}

#[test]
fn req_agt_002_explain_area_is_markdown_without_neighbours() {
    let (code, md, _) = iron_in(Path::new(&greenhouse()), &["explain", "--area", "zone_2"]);
    assert_eq!(code, 0, "{md}");
    assert!(md.starts_with("# Area `zone_2`"), "{md}");
    assert!(!md.contains("zone_1") && !md.contains("site."), "{md}");
    let (_, json, _) = iron_in(Path::new(&greenhouse()), &["explain", "--area", "zone_2", "--json"]);
    let doc: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(doc["tags"].as_object().unwrap().len(), 4);
}

#[test]
fn req_agt_004_manifest_is_stable_json() {
    let (code, first, _) = iron_in(Path::new(&greenhouse()), &["explain", "--manifest"]);
    let (_, second, _) = iron_in(Path::new(&greenhouse()), &["explain", "--manifest"]);
    assert_eq!(code, 0);
    assert_eq!(first, second);
    let doc: serde_json::Value = serde_json::from_str(&first).unwrap();
    assert_eq!(doc["manifest"], 1);
}

#[test]
fn req_agt_005_explain_refuses_an_invalid_project_and_unknown_refs_exit_one() {
    let dir = scratch("explain-invalid");
    std::fs::create_dir_all(dir.join("config/tags")).unwrap();
    std::fs::write(dir.join("config/tags/a.yaml"), "a:\n  t:\n    type: float32\n").unwrap();
    let (code, out, _) = iron_in(&dir, &["explain", "--manifest", "--json"]);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(code, 1);
    assert_eq!(serde_json::from_str::<serde_json::Value>(&out).unwrap()["status"], "invalid");
    let (code, out, _) = iron_in(Path::new(&greenhouse()), &["explain", "site"]);
    assert_eq!(code, 1);
    assert!(out.contains("use --area site"), "{out}");
}
