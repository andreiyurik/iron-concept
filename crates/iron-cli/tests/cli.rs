use iron_core::scaffold::Template;
use iron_testkit::dir::TempDir;
use iron_testkit::git::git;
use iron_testkit::repo;
use iron_testkit::terminal::person_accepts;
use std::path::{Path, PathBuf};
use std::process::Command;

fn iron(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_iron")).args(args).output().unwrap();
    (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

fn greenhouse() -> String {
    repo::path("examples/greenhouse").to_string_lossy().into_owned()
}

#[cfg(unix)]
#[test]
fn req_cli_041_a_reader_that_left_ends_the_output_quietly_and_a_full_disk_does_not() {
    let into = |stdout: std::process::Stdio, args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_iron")).args(args).stdout(stdout).output().unwrap();
        (out.status.code(), String::from_utf8(out.stderr).unwrap())
    };
    for (args, code) in [(vec!["help"], 0), (vec!["validate", &greenhouse()], 0), (vec!["validate", "/nonexistent"], 2)] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let (exit, said) = into(writer.into(), &args);
        assert_eq!(exit, Some(code), "{args:?}: {said}");
        assert!(!said.contains("panicked"), "{args:?}: {said}");
    }
    if let Ok(full) = std::fs::OpenOptions::new().write(true).open("/dev/full") {
        let (exit, said) = into(full.into(), &["help"]);
        assert_eq!(exit, Some(2), "{said}");
        assert!(said.contains("the output is incomplete"), "{said}");
    }
}

#[test]
fn valid_project_exits_zero() {
    let (code, out, _) = iron(&["validate", &greenhouse()]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("15 tags, 2 commands — valid"), "{out}");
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
    let dir = TempDir::new("cli-invalid");
    std::fs::create_dir_all(dir.join("config/tags")).unwrap();
    std::fs::write(
        dir.join("config/tags/a.yaml"),
        "a:\n  t:\n    source: \"modbus://h/holding/40001\"\n    type: uint16\n    unit: x\n    range: [0, 9]\n",
    )
    .unwrap();
    let (code, out, _) = iron(&["validate", dir.path().to_str().unwrap()]);
    let (jcode, json, _) = iron(&["validate", dir.path().to_str().unwrap(), "--json"]);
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

fn site_project(label: &str) -> TempDir {
    let dir = TempDir::new(label);
    std::fs::create_dir_all(dir.join("config/tags")).unwrap();
    std::fs::write(
        dir.join("config/tags/site.yaml"),
        "site:\n  power: { source: \"modbus://plc_01/holding/0x0100\", type: float32, unit: kW, range: [0, 100] }\n",
    )
    .unwrap();
    dir
}

fn iron_in(dir: &std::path::Path, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_iron")).args(args).current_dir(dir).stdin(std::process::Stdio::null()).output().unwrap();
    (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

fn accepted_in(dir: &std::path::Path, args: &[&str]) -> (i32, String, String) {
    let out = person_accepts(Command::new(env!("CARGO_BIN_EXE_iron")).args(args).current_dir(dir));
    (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

#[test]
fn req_typ_002_003_005_imports_an_io_list() {
    let dir = site_project("cli-import");
    let xlsx = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/io-list.xlsx");
    let xlsx = xlsx.to_str().unwrap();
    let map = "Tag No=name, Description=description, Address=source, Range Min=range.0, Range Max=range.1, Unit=unit";
    let (code, _, err) = iron_in(dir.path(), &["generate", "from-io-list", xlsx, "--area", "boiler", "--connection", "plc_01"]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains(&format!("--map \"{map}\"")), "{err}");
    let args = ["generate", "from-io-list", xlsx, "--area", "boiler", "--connection", "plc_01", "--map", map];
    let (code, out, err) = iron_in(dir.path(), &args);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("2 tags generated") && out.contains("1 row skipped"), "{out}");
    let tags = std::fs::read_to_string(dir.join("config/tags/boiler.yaml")).unwrap();
    assert!(tags.contains("source: modbus://plc_01/holding/0\n") && tags.contains("source: modbus://plc_01/coil/16\n"), "{tags}");
    let report = std::fs::read_to_string(dir.join("import-report.md")).unwrap();
    assert!(report.contains("| 5 | no address |") && report.contains("| 3 | `40001` | `modbus://plc_01/holding/0` |"), "{report}");
    assert_eq!(iron_in(dir.path(), &["validate"]).0, 0);
    let (code, out, _) = iron_in(dir.path(), &args);
    assert!(code == 0 && out.contains("0 tags generated"), "{out}");
    assert_eq!(std::fs::read_to_string(dir.join("config/tags/boiler.yaml")).unwrap(), tags);
}

fn words(line: &str) -> Vec<String> {
    let (mut out, mut word, mut quoted) = (Vec::new(), String::new(), None);
    for c in line.chars() {
        match c {
            '"' | '\'' if quoted.is_none() => quoted = Some(c),
            c if quoted == Some(c) => quoted = None,
            ' ' if quoted.is_none() => out.extend((!word.is_empty()).then(|| std::mem::take(&mut word))),
            c => word.push(c),
        }
    }
    out.extend((!word.is_empty()).then_some(word));
    out
}

fn new_blank(label: &str) -> (TempDir, PathBuf) {
    let tmp = TempDir::new(label);
    let dir = tmp.join("site");
    assert_eq!(iron(&["new", dir.to_str().unwrap()]).0, 0);
    (tmp, dir)
}

fn generator_examples() -> Vec<Vec<String>> {
    let op = iron_core::ops::find("generate").unwrap();
    op.examples.iter().map(|e| words(e)).filter(|w| w[2] != "from-io-list").collect()
}

#[test]
fn req_cli_013_014_every_help_example_runs_on_a_new_project_once_and_it_validates() {
    let (_tmp, dir) = new_blank("cli-generate-examples");
    let (_, help, _) = iron(&["generate", "--help"]);
    let agents = std::fs::read_to_string(dir.join("AGENTS.md")).unwrap();
    let examples = generator_examples();
    assert_eq!(examples.len(), 10);
    for example in &examples {
        let args: Vec<&str> = example[1..].iter().map(String::as_str).collect();
        let line = example.join(" ");
        let (code, out, err) = accepted_in(&dir, &args);
        assert_eq!(code, 0, "{line}\n{out}{err}");
        assert!(out.contains(&format!("{} {} added to", args[1], args[2])), "{out}");
        let shown = |doc: &str| doc.lines().any(|l| words(l) == *example);
        assert!(shown(&help) && shown(&agents), "{line}");
    }
    assert_eq!(iron_in(&dir, &["validate"]).0, 0);
    let before = std::fs::read_to_string(dir.join("config/tags/site.yaml")).unwrap();
    for example in &examples {
        let args: Vec<&str> = example[1..].iter().map(String::as_str).collect();
        let (code, out, _) = iron_in(&dir, &args);
        assert!(code == 1 && out.contains("already exists") && out.contains("nothing written"), "{out}");
    }
    assert_eq!(std::fs::read_to_string(dir.join("config/tags/site.yaml")).unwrap(), before);
}

#[test]
fn req_cli_015_dry_run_prints_the_diff_and_writes_nothing() {
    let (_tmp, dir) = new_blank("cli-generate-dry-run");
    let before = std::fs::read_to_string(dir.join("config/tags/site.yaml")).unwrap();
    let args = ["generate", "tag", "site.level", "--source", "sim://sine:0:5:60s", "--type", "float32", "--range", "[0, 5]", "--dry-run"];
    let (code, out, err) = iron_in(&dir, &args);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("+++ b/config/tags/site.yaml\n@@ -4,3 +4,7 @@\n     type: float32\n") && out.contains("nothing written"), "{out}");
    assert_eq!(std::fs::read_to_string(dir.join("config/tags/site.yaml")).unwrap(), before);
    let xlsx = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/io-list.xlsx");
    let map = "Tag No=name, Address=source, Range Min=range.0, Range Max=range.1";
    let import = ["generate", "from-io-list", xlsx.to_str().unwrap(), "--area", "boiler", "--connection", "plc_01", "--map", map];
    let (code, out, err) = iron_in(&dir, &[&import[..], &["--dry-run"]].concat());
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("+++ b/config/tags/boiler.yaml") && out.contains("would be generated"), "{out}");
    assert!(!dir.join("config/tags/boiler.yaml").exists() && !dir.join("import-report.md").exists());
}

#[test]
fn req_cli_012_017_a_field_value_or_name_of_the_wrong_kind_is_an_argument_error() {
    let (_tmp, dir) = new_blank("cli-generate-wrong-field");
    let (code, _, err) = iron_in(&dir, &["generate", "tag", "site.level", "--limit", "5"]);
    assert_eq!(code, 2);
    assert!(err.contains("--limit is not a tag field"), "{err}");
    let (code, _, err) = iron_in(&dir, &["generate", "alarm", "site.temp.high", "--limit", "abc"]);
    assert!(code == 2 && err.contains("hint: write a number such as 8"), "{err}");
    let (code, _, err) = iron_in(&dir, &["generate", "tag", "a/b.level", "--source", "sim://sine:0:5:60s", "--range", "[0, 5]"]);
    assert!(code == 2 && err.contains("hint: a name is one segment"), "{err}");
    assert!(!dir.join("config/tags/a").exists());
    let (code, _, err) = iron_in(&dir, &["generate", "from-io-list", "x.xlsx", "--unit", "bar"]);
    assert_eq!(code, 2);
    assert!(err.contains("--unit is not an argument"), "{err}");
}

#[test]
fn req_cli_002_a_scaffolded_project_validates_and_runs_its_scenarios() {
    for template in Template::NAMES {
        let tmp = TempDir::new(&format!("cli-scaffold-{template}"));
        let dir = tmp.join("site");
        let path = dir.to_str().unwrap();
        let (code, out, err) = iron(&["new", path, "--template", template]);
        assert_eq!(code, 0, "{out}{err}");
        let (vcode, vout, _) = iron(&["validate", path]);
        let (scode, sout, _) = iron(&["test", "--sim", path]);
        assert_eq!((vcode, scode), (0, 0), "{template}: {vout}{sout}");
    }
}

#[test]
fn req_cli_003_new_refuses_a_non_empty_directory_and_writes_nothing() {
    let dir = TempDir::new("cli-new-taken");
    std::fs::write(dir.join("notes.txt"), "mine").unwrap();
    let (code, _, err) = iron(&["new", dir.path().to_str().unwrap()]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("not empty"), "{err}");
    assert_eq!(dir.names(), ["notes.txt"]);
    let (code, _, err) = iron(&["new", ""]);
    assert_eq!(code, 2);
    assert!(err.contains("no project directory"), "{err}");
}

#[test]
fn req_cli_004_req_agt_024_new_defaults_to_blank_with_tags_and_the_collaboration_files() {
    let tmp = TempDir::new("cli-new-blank");
    let dir = tmp.join("site");
    let (code, _, err) = iron(&["new", dir.to_str().unwrap()]);
    let mut top: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    let config: Vec<_> = std::fs::read_dir(dir.join("config")).unwrap().map(|e| e.unwrap().file_name()).collect();
    let agents = std::fs::read_to_string(dir.join("AGENTS.md")).unwrap();
    assert_eq!(code, 0, "{err}");
    top.sort();
    assert_eq!(top, [".git", ".github", ".mcp.json", "AGENTS.md", "config"]);
    assert_eq!(config, vec!["tags"]);
    assert_eq!(agents, iron(&["agent", "skill"]).1);
}

#[test]
fn new_refuses_templates_that_do_not_exist_yet() {
    let tmp = TempDir::new("cli-new-planned");
    let dir = tmp.join("site");
    let (code, _, err) = iron(&["new", dir.to_str().unwrap(), "--template", "workshop"]);
    assert_eq!(code, 2);
    assert!(err.contains("does not exist yet"), "{err}");
    assert!(!dir.exists());
}

#[test]
fn req_cli_033_039_new_starts_a_repository_and_review_outside_one_says_so_in_a_line() {
    let tmp = TempDir::new("cli-new-git");
    let (_, out, _) = iron_in(&tmp, &["new", "alone"]);
    assert!(out.contains("a Git repository was started") && out.contains("nothing is committed"), "{out}");
    let head = Command::new("git").arg("-C").arg(tmp.join("alone")).args(["rev-parse", "--verify", "HEAD"]).output().unwrap();
    assert!(!head.status.success(), "iron new made a commit");
    let (_, out, _) = iron_in(&tmp.join("alone"), &["new", "nested"]);
    assert!(out.contains("inside an existing Git repository") && !tmp.join("alone/nested/.git").exists(), "{out}");
    let elsewhere = Command::new(env!("CARGO_BIN_EXE_iron"))
        .current_dir(tmp.path())
        .env("GIT_DIR", tmp.join("alone/.git"))
        .env("GIT_WORK_TREE", tmp.join("alone"))
        .args(["new", "beside"])
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&elsewhere.stdout);
    assert!(out.contains("a Git repository was started") && tmp.join("beside/.git").is_dir(), "{out}");
    let without_git =
        Command::new(env!("CARGO_BIN_EXE_iron")).current_dir(tmp.path()).env("PATH", "").args(["new", "bare"]).output().unwrap();
    let out = String::from_utf8_lossy(&without_git.stdout);
    assert!(without_git.status.success() && out.contains("no Git repository: git is not installed"), "{out}");
    let (code, _, err) = iron_in(&tmp.join("bare"), &["review"]);
    assert_eq!((code, err.lines().count()), (2, 1), "{err}");
    assert!(err.contains("git init") && !err.contains("fatal"), "{err}");
}

fn project_with_a_pump(label: &str) -> (TempDir, PathBuf) {
    let (tmp, dir) = new_blank(label);
    for args in [
        &["generate", "connection", "plc_01", "--host", "192.168.1.10"][..],
        &["generate", "type", "pump", "--starter", "motor"],
        &["generate", "instance", "pump_1", "--type", "pump", "--params", "plc: plc_01, base: 0, rated_current: 12"],
    ] {
        let (code, out, err) = accepted_in(&dir, args);
        assert_eq!(code, 0, "{out}{err}");
    }
    (tmp, dir)
}

#[test]
fn req_cli_034_an_instance_without_parameters_is_answered_with_the_whole_command() {
    let (_tmp, dir) = project_with_a_pump("cli-missing-params");
    let (code, out, _) = iron_in(&dir, &["generate", "instance", "pump_2", "--type", "pump", "--params", "base: 0x10"]);
    assert_eq!(code, 1, "{out}");
    let command = out.lines().find(|l| l.trim_start().starts_with("iron generate instance pump_2")).unwrap_or_else(|| panic!("{out}"));
    assert!(out.contains("RATED_CURRENT: number — "), "{out}");
    let args = words(command);
    let args: Vec<&str> = args[1..].iter().map(String::as_str).collect();
    let (code, unedited, _) = iron_in(&dir, &args);
    assert_eq!(code, 1, "placeholders must not validate: {unedited}");
    let filled: Vec<String> = args.iter().map(|a| a.replace("PLC", "plc_01").replace("RATED_CURRENT", "9")).collect();
    let (code, out, err) = accepted_in(&dir, &filled.iter().map(String::as_str).collect::<Vec<_>>());
    assert_eq!(code, 0, "{out}{err}");
}

#[test]
fn req_cli_035_a_change_shows_its_own_warnings_and_counts_the_earlier_ones() {
    let (_tmp, dir) = new_blank("cli-own-warnings");
    let (_, out, _) = iron_in(&dir, &["generate", "type", "pump"]);
    assert!(out.contains("IRON-W100"), "{out}");
    let (_, out, _) = iron_in(&dir, &["edit", "set", "site.temperature.deadband", "0.5"]);
    assert!(!out.contains("IRON-W100") && out.contains("1 warning from before this change: iron validate"), "{out}");
    let (code, out, _) =
        iron_in(&dir, &["generate", "alarm", "site.temperature.high", "--limit", "99", "--priority", "P2", "--message", "Hot"]);
    assert!(code == 1 && out.contains("IRON-E042") && !out.contains("IRON-W100"), "{out}");
    let (_, out, _) = iron_in(&dir, &["edit", "remove", "site.temperature.unit", "--json"]);
    let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!((doc["earlier_warnings"].as_u64(), doc["diagnostics"][0]["code"].as_str()), (Some(1), Some("IRON-W001")), "{out}");
    assert!(iron_in(&dir, &["validate"]).1.contains("IRON-W100"));
    let package = iron_testkit::repo::path("examples/protected_pump");
    let (code, out, err) = iron_in(&dir, &["package", "add", package.to_str().unwrap(), "--dry-run"]);
    assert!(code == 0 && out.contains("from before this change") && !out.contains("IRON-W100"), "{out}{err}");
    assert_eq!(accepted_in(&dir, &["package", "add", package.to_str().unwrap()]).0, 0);
    let edited = dir.join("packages/protected_pump/config/types/protected_pump.yaml");
    std::fs::write(&edited, std::fs::read_to_string(&edited).unwrap() + "\n").unwrap();
    assert!(iron_in(&dir, &["validate"]).1.contains("IRON-W170"));
    let (_, out, _) = iron_in(&dir, &["edit", "set", "site.temperature.deadband", "0.4"]);
    assert!(!out.contains("IRON-W170") && out.contains("3 warnings from before this change"), "{out}");
}

#[test]
fn req_cli_036_a_project_without_scenarios_names_the_command_and_the_scenario_it_writes_passes() {
    for template in Template::NAMES {
        let tmp = TempDir::new("cli-first-scenario");
        let dir = tmp.join("site");
        assert_eq!(iron(&["new", dir.to_str().unwrap(), "--template", template]).0, 0);
        if template == "blank" {
            let (_, out, _) = iron_in(&dir, &["test", "--sim"]);
            assert!(out.contains("iron generate scenario NAME"), "{out}");
        }
        let (code, out, err) = iron_in(&dir, &["generate", "scenario", "first"]);
        assert!(out.contains("it checks "), "{out}");
        assert_eq!(code, 0, "{template}: {out}{err}");
        let (code, out, _) = iron_in(&dir, &["test", "--sim"]);
        assert!(code == 0 && out.contains("✅ first"), "{template}: {out}");
    }
}

#[test]
fn req_cli_038_help_lists_every_command_in_a_line_and_explains_each() {
    let (code, overview, _) = iron(&["help"]);
    assert_eq!(code, 0);
    let listed: Vec<&str> = overview.lines().filter_map(|l| l.strip_prefix("  iron ")?.split_whitespace().next()).collect();
    for name in iron_core::ops::OPERATIONS.iter().map(|op| op.name).chain(["new", "dev", "server", "user", "token", "agent", "version"]) {
        assert_eq!(listed.iter().filter(|l| **l == name).count(), 1, "{name}: {overview}");
    }
    assert!(overview.lines().all(|l| l.chars().count() <= 120), "{overview}");
    let explained = |line: &str| line.split_whitespace().count() > 4;
    assert!(overview.lines().filter(|l| l.starts_with("  iron ")).all(explained), "{overview}");
    for name in listed {
        let (code, by_help, _) = iron(&["help", name]);
        assert!(code == 0 && by_help.contains(&format!("iron {name}")), "{name}: {by_help}");
        assert_eq!(iron(&[name, "--help"]), (0, by_help, String::new()), "{name}");
    }
    let (code, _, err) = iron(&["help", "deploy"]);
    assert!(code == 2 && err.contains("unknown command 'deploy'"), "{err}");
}

#[test]
fn help_names_every_template() {
    let (code, out, _) = iron(&["help", "new"]);
    assert_eq!(code, 0);
    assert!(out.contains(&format!("--template {}]", Template::NAMES.join("|"))), "{out}");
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
    assert_eq!(doc["tags"]["zone_1.vpd"]["file"], "config/types/greenhouse_zone.yaml");
    assert_eq!(doc["tags"]["zone_1.air_temperature"], serde_json::Value::Null);
}

#[test]
fn req_agt_037_a_topic_is_printed_whatever_state_the_project_is_in() {
    let (_tmp, dir) = new_blank("cli-topic");
    std::fs::write(dir.join("config/tags/site.yaml"), "site: [\n").unwrap();
    assert_eq!(iron_in(&dir, &["validate"]).0, 1);
    for topic in iron_core::guide::TOPICS {
        assert_eq!(iron_in(&dir, &["explain", "--topic", topic.name]), (0, topic.text.to_string(), String::new()));
    }
    let (_, json, _) = iron_in(&dir, &["explain", "--topic", "types", "--json"]);
    let doc: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert!(doc["text"].as_str().unwrap().contains("instances:"), "{doc}");
    let (code, _, err) = iron_in(&dir, &["explain", "--topic", "pumps"]);
    assert!(code == 2 && err.contains("dashboards"), "{err}");
    assert_eq!(iron_in(&dir, &["explain", "site", "--topic", "types"]).0, 2);
}

#[test]
fn req_agt_002_explain_area_is_markdown_without_neighbours() {
    let (code, md, _) = iron_in(Path::new(&greenhouse()), &["explain", "--area", "zone_2"]);
    assert_eq!(code, 0, "{md}");
    assert!(md.starts_with("# Area `zone_2`"), "{md}");
    assert!(!md.contains("zone_1") && !md.contains("site."), "{md}");
    let (_, json, _) = iron_in(Path::new(&greenhouse()), &["explain", "--area", "zone_2", "--json"]);
    let doc: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(doc["tags"].as_object().unwrap().len(), 5);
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
    let dir = TempDir::new("cli-explain-invalid");
    std::fs::create_dir_all(dir.join("config/tags")).unwrap();
    std::fs::write(dir.join("config/tags/a.yaml"), "a:\n  t:\n    type: float32\n").unwrap();
    let (code, out, _) = iron_in(dir.path(), &["explain", "--manifest", "--json"]);
    assert_eq!(code, 1);
    assert_eq!(serde_json::from_str::<serde_json::Value>(&out).unwrap()["status"], "invalid");
    let (code, out, _) = iron_in(Path::new(&greenhouse()), &["explain", "site"]);
    assert_eq!(code, 1);
    assert!(out.contains("use --area site"), "{out}");
}

#[test]
fn req_cli_022_023_042_review_shows_what_can_move_equipment_in_the_files_and_in_a_range() {
    let tmp = TempDir::new("cli-review");
    let dir = tmp.join("repo/site");
    std::fs::create_dir_all(tmp.join("repo")).unwrap();
    git(&tmp.join("repo"), &["init", "-q", "-b", "main"]);
    assert_eq!(iron(&["new", dir.to_str().unwrap(), "--template", "greenhouse"]).0, 0);
    let review = |args: &[&str]| {
        let (code, out, err) = iron_in(&dir, &[&["review", "--json"], args].concat());
        (code, serde_json::from_str::<serde_json::Value>(&out).unwrap_or_default(), err)
    };
    assert!(!review(&[]).1["equipment"].as_array().unwrap().is_empty(), "before the first commit everything is new");
    git(&tmp.join("repo"), &["add", "."]);
    git(&tmp.join("repo"), &["commit", "-qm", "one"]);
    let (code, doc, _) = review(&["--check"]);
    assert_eq!((code, &doc["status"]), (0, &serde_json::json!("ok")), "{doc:#}");
    assert_eq!(iron_in(&dir, &["edit", "set", "zone_1.air_temperature.alarms.high.limit", "34"]).0, 0);
    assert_eq!(review(&["--check"]).0, 0, "an alarm limit moves nothing");
    assert_eq!(review(&[]).1["alarms"][0]["values"][0]["alarms"], serde_json::json!(["zone_1.air_temperature.high"]));
    for (field, value) in [("priority", "4"), ("on_delay", "1h")] {
        let reference = format!("tags.air_temperature.alarms.low_low.{field}");
        let edit =
            ["edit", if field == "priority" { "set" } else { "add" }, &reference, value, "--file", "config/types/greenhouse_zone.yaml"];
        assert_eq!(iron_in(&dir, &edit).0, 0);
    }
    let (code, told, _) = iron_in(&dir, &["review", "--check"]);
    assert_eq!(code, 0, "an alarm needs nobody's acceptance: {told}");
    for part in [
        "⚠️  2 alarms weaker or gone:",
        "config/types/greenhouse_zone.yaml: 2 alarms changed: zone_1.air_temperature.low_low, zone_2.air_temperature.low_low",
        "priority: 1 → 4  weaker: less urgent",
        "on_delay: 0s → 1h  weaker: raised later",
        "no change here can move equipment",
    ] {
        assert!(told.contains(part), "{part}: {told}");
    }
    let command = iron_core::manifest::build(&iron_core::project::load(&dir).unwrap()).unwrap().commands.keys().next().unwrap().clone();
    let reference = format!("{command}.cooldown");
    assert_eq!(accepted_in(&dir, &["edit", "set", &reference, "7s"]).0, 0);
    let (code, doc, _) = review(&["--check"]);
    assert_eq!((code, &doc["equipment"][0]["name"]), (1, &serde_json::json!(command)), "{doc:#}");
    assert_eq!(review(&[]).0, 0, "without --check it only shows");
    git(&dir, &["commit", "-qam", "two"]);
    assert_eq!(review(&["--check"]).0, 0);
    assert_eq!(review(&["HEAD~1..HEAD", "--check"]).0, 1);
    assert_eq!(review(&["HEAD~1...HEAD", "--check"]).0, 1);
    assert_eq!(review(&["HEAD~1"]).1["equipment"].as_array().unwrap().len(), 1);
    std::fs::create_dir_all(dir.join("plc/plc_01")).unwrap();
    std::fs::write(dir.join("plc/plc_01/main.st"), "PROGRAM").unwrap();
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-qm", "three"]);
    assert_eq!(review(&["HEAD~1..HEAD"]).1["equipment"][0]["kind"], "program", "a committed PLC program is read from Git");
    let (code, _, err) = review(&["nowhere"]);
    assert!(code == 2 && err.contains("names no commit"), "{err}");
}

#[test]
fn req_agt_016_a_negative_number_is_a_value_and_an_unknown_path_names_what_is_there() {
    let dir = site_project("cli-edit");
    std::fs::write(
        dir.join("config/tags/a.yaml"),
        "a: # kept\n  t: { source: \"sim://sine:0:10:60s\", type: float32, unit: m, range: [0, 10] }\n",
    )
    .unwrap();
    let (code, out, err) = iron_in(dir.path(), &["edit", "add", "a.t.alarms", "{ low: { limit: 2, priority: 2, message: \"Low: a\" } }"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(iron_in(dir.path(), &["edit", "set", "a.t.range", "[-10, 10]"]).0, 0);
    let (code, out, err) = iron_in(dir.path(), &["edit", "set", "a.t.alarms.low.limit", "-5"]);
    assert_eq!(code, 0, "{out}{err}");
    let text = std::fs::read_to_string(dir.join("config/tags/a.yaml")).unwrap();
    assert!(text.starts_with("a: # kept\n") && text.contains("limit: -5") && text.contains("message: \"Low: a\""), "{text}");
    let (code, _, err) = iron_in(dir.path(), &["edit", "remove", "a.t.alarm.low"]);
    assert!(code == 2 && err.contains("'a.t' in config/tags/a.yaml holds: source"), "{err}");
}

#[test]
fn req_plc_007_iron_test_executes_the_plc_program_and_fails_when_its_logic_is_broken() {
    let example = repo::path("examples/pump_logic");
    let (code, out, _) = iron(&["test", "--sim", &example.to_string_lossy()]);
    assert_eq!((code, out.contains("6 passed")), (0, true), "{out}");
    let dir = TempDir::new("plc-logic");
    let mut files = iron_core::project::load(&example).unwrap();
    let pump = files.get_mut("plc/ps_plc/pump.st").unwrap();
    *pump = pump.replace("request AND NOT fault", "request");
    let project = dir.path().join("site");
    iron_core::project::create(&project, &files).unwrap();
    let path = project.to_string_lossy();
    assert_eq!(iron(&["validate", &path]).0, 0);
    let (code, out, _) = iron(&["test", "--sim", &path]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("❌ both_failed_stop") && out.contains("expected pump_2.contactor false, got true"), "{out}");
}
