use iron_testkit::dir::TempDir;
use iron_testkit::json::contains;
use iron_testkit::repo::{self, vector};
use iron_testkit::terminal::{number_shown, person_accepts, person_answers};
use serde_json::{json, Value as Json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn session(root: &Path, lines: &[String]) -> (Vec<String>, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_iron"))
        .args(["agent", "mcp", root.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for line in lines {
        writeln!(stdin, "{line}").unwrap();
    }
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8(out.stdout).unwrap();
    for line in stdout.lines() {
        let reply: Json = serde_json::from_str(line).unwrap_or_else(|e| panic!("not JSON-RPC on stdout: {line:?}: {e}"));
        assert_eq!(reply["jsonrpc"], "2.0", "{line}");
    }
    assert!(stdout.is_empty() || stdout.ends_with('\n'));
    (stdout.lines().map(str::to_string).collect(), String::from_utf8(out.stderr).unwrap())
}

#[test]
fn req_agt_010_011_mcp_vectors() {
    let doc = vector("mcp.yaml");
    let cases = doc["cases"].as_array().unwrap();
    assert!(cases.len() >= 5);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let exchange = case["exchange"].as_array().unwrap();
        let lines: Vec<String> = exchange.iter().map(|x| x["send"].as_str().unwrap().to_string()).collect();
        let wanted: Vec<&Json> = exchange.iter().map(|x| &x["expect"]).filter(|e| e.as_str() != Some("none")).collect();
        let (replies, _) = session(&repo::path("examples/greenhouse"), &lines);
        assert_eq!(replies.len(), wanted.len(), "case '{name}': {replies:#?}");
        for (reply, want) in replies.iter().zip(wanted) {
            let reply: Json = serde_json::from_str(reply).unwrap();
            contains(&reply, want, "").unwrap_or_else(|e| panic!("case '{name}': {e}\n{reply:#}"));
        }
    }
}

fn call(id: usize, tool: &str, arguments: &Json) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": tool, "arguments": arguments } }).to_string()
}

fn handshake() -> String {
    json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-11-25", "capabilities": {} } })
        .to_string()
}

fn tool_results(root: &Path, calls: &[(&str, Json)]) -> Vec<Json> {
    let mut lines = vec![handshake()];
    lines.extend(calls.iter().enumerate().map(|(i, (tool, args))| call(i + 1, tool, args)));
    let (replies, _) = session(root, &lines);
    replies[1..].iter().map(|r| serde_json::from_str::<Json>(r).unwrap()["result"].clone()).collect()
}

fn cli_json(root: &Path, args: &[&str]) -> Json {
    let out = Command::new(env!("CARGO_BIN_EXE_iron")).current_dir(root).args(args).stdin(Stdio::null()).output().unwrap();
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{args:?}: {e}: {}", String::from_utf8_lossy(&out.stderr)))
}

fn scratch(name: &str) -> TempDir {
    let dir = TempDir::new(&format!("mcp-{name}"));
    std::fs::create_dir_all(dir.join("config/tags")).unwrap();
    std::fs::write(
        dir.join("config/tags/site.yaml"),
        "site:\n  power: { source: \"modbus://plc_01/holding/0x0100\", type: float32, unit: kW, range: [0, 100] }\n",
    )
    .unwrap();
    std::fs::copy(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/io-list.xlsx"), dir.join("io-list.xlsx")).unwrap();
    dir
}

fn tree(root: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.push((path.strip_prefix(root).unwrap().to_string_lossy().into_owned(), std::fs::read(&path).unwrap()));
            }
        }
    }
    out.sort();
    out
}

const MAP: &str = "Tag No=name, Description=description, Address=source, Range Min=range.0, Range Max=range.1, Unit=unit";

#[test]
fn req_agt_011_a_tool_result_is_the_cli_json_document() {
    let greenhouse = repo::path("examples/greenhouse");
    let pairs: Vec<((&str, Json), Vec<&str>)> = vec![
        (("validate", json!({})), vec!["validate", "--json"]),
        (("explain", json!({ "ref": "zone_1.vpd" })), vec!["explain", "zone_1.vpd", "--json"]),
        (("explain", json!({ "area": "zone_2" })), vec!["explain", "--area", "zone_2", "--json"]),
        (("explain", json!({ "effective": true, "ref": "site" })), vec!["explain", "--effective", "site", "--json"]),
        (("explain", json!({})), vec!["explain", "--json"]),
        (("explain", json!({ "topic": "commands" })), vec!["explain", "--topic", "commands", "--json"]),
        (("test", json!({})), vec!["test", "--sim", "--json"]),
        (
            ("edit", json!({ "op": "set", "ref": "zone_1.air_temperature.alarms.high.limit", "value": 34, "dry_run": true })),
            vec!["edit", "set", "zone_1.air_temperature.alarms.high.limit", "34", "--dry-run", "--json"],
        ),
        (("explain", json!({ "manifest": true })), vec!["explain", "--manifest", "--json"]),
        (("explain", json!({ "ref": "nowhere" })), vec!["explain", "nowhere", "--json"]),
    ];
    let results = tool_results(&greenhouse, &pairs.iter().map(|(c, _)| c.clone()).collect::<Vec<_>>());
    for ((call, argv), result) in pairs.iter().zip(&results) {
        assert_eq!(result["isError"], false, "{call:?}");
        assert_eq!(result["structuredContent"], cli_json(&greenhouse, argv), "{call:?}");
        assert_eq!(serde_json::from_str::<Json>(result["content"][0]["text"].as_str().unwrap()).unwrap(), result["structuredContent"]);
    }
    let dir = scratch("parity");
    let proposal = tool_results(&dir, &[("generate", json!({ "what": "from-io-list", "name": "io-list.xlsx" }))]);
    assert_eq!(proposal[0]["structuredContent"], cli_json(&dir, &["generate", "from-io-list", "io-list.xlsx", "--json"]));
    let twin = scratch("parity-twin");
    let args = json!({ "what": "from-io-list", "name": "io-list.xlsx", "area": "boiler", "connection": "plc_01", "map": MAP });
    let by_tool = tool_results(&dir, &[("generate", args)]);
    let argv = ["generate", "from-io-list", "io-list.xlsx", "--area", "boiler", "--connection", "plc_01", "--map", MAP, "--json"];
    let by_cli = cli_json(&twin, &argv);
    let same_files = tree(&dir) == tree(&twin);
    assert_eq!(by_tool[0]["structuredContent"], by_cli);
    assert_eq!(by_cli["status"], "ok");
    assert!(same_files);
}

#[test]
fn req_cli_012_the_generate_tool_takes_the_schema_fields_and_answers_as_the_cli() {
    let dir = scratch("generate-tag");
    let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }).to_string();
    let (replies, _) = session(&dir, &[handshake(), list]);
    let tools: Json = serde_json::from_str(&replies[1]).unwrap();
    let generate = tools["result"]["tools"].as_array().unwrap().iter().find(|t| t["name"] == "generate").unwrap().clone();
    let properties = &generate["inputSchema"]["properties"];
    for primitive in &iron_core::generate::PRIMITIVES {
        for field in primitive.arguments() {
            assert_eq!(properties[field]["type"], "string", "{field}");
        }
    }
    assert!(["alarms", "scaling", "rules"].iter().all(|f| properties.get(f).is_none()), "{properties:#}");
    assert_eq!(
        generate["inputSchema"]["properties"]["what"]["enum"],
        json!(["tag", "alarm", "command", "rule", "connection", "type", "instance", "dashboard", "scenario", "from-io-list"])
    );
    let twin = scratch("generate-tag-twin");
    let args =
        json!({ "what": "tag", "name": "site.pressure", "source": "40012", "connection": "plc_01", "scan_rate": "5s", "range": "[0, 10]" });
    let by_tool = tool_results(&dir, &[("generate", args)]);
    let argv = [
        "generate",
        "tag",
        "site.pressure",
        "--source",
        "40012",
        "--connection",
        "plc_01",
        "--scan-rate",
        "5s",
        "--range",
        "[0, 10]",
        "--json",
    ];
    let by_cli = cli_json(&twin, &argv);
    assert_eq!(by_tool[0]["structuredContent"], by_cli);
    assert_eq!(by_cli["written"], json!(["config/tags/site.yaml"]), "{by_cli:#}");
    assert!(tree(&dir) == tree(&twin));
}

#[test]
fn req_agt_012_generate_without_map_writes_nothing_and_proposes_the_columns() {
    let dir = scratch("proposal");
    let before = tree(&dir);
    let result = &tool_results(&dir, &[("generate", json!({ "what": "from-io-list", "name": "io-list.xlsx", "area": "boiler" }))])[0];
    assert_eq!(tree(&dir), before);
    let doc = &result["structuredContent"];
    assert_eq!(doc["status"], "proposal", "{result:#}");
    assert_eq!(doc["map"], MAP);
    assert_eq!(doc["mapping"][0], json!({ "column": 2, "header": "Tag No", "target": "name" }));
    assert_eq!(doc["written"], json!([]));
    let by_file = &tool_results(&dir, &[("generate", json!({ "what": "from-io-list", "file": "io-list.xlsx", "area": "boiler" }))])[0];
    assert_eq!(by_file["structuredContent"], *doc, "{by_file:#}");
}

#[test]
fn req_agt_013_generate_writes_only_inside_the_project_it_serves() {
    let dir = scratch("import");
    let elsewhere = TempDir::new("mcp-cwd");
    let args = json!({ "what": "from-io-list", "name": "io-list.xlsx", "area": "boiler", "connection": "plc_01", "map": MAP });
    let mut child = Command::new(env!("CARGO_BIN_EXE_iron"))
        .current_dir(elsewhere.path())
        .args(["agent", "mcp", dir.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(child.stdin.take().unwrap(), "{}\n{}", handshake(), call(1, "generate", &args)).unwrap();
    let out = child.wait_with_output().unwrap();
    let reply: Json = serde_json::from_str(String::from_utf8(out.stdout).unwrap().lines().nth(1).unwrap()).unwrap();
    let doc = &reply["result"]["structuredContent"];
    let written: Vec<String> = doc["written"].as_array().unwrap().iter().map(|w| w.as_str().unwrap().to_string()).collect();
    let cwd_untouched = std::fs::read_dir(elsewhere.path()).unwrap().next().is_none();
    let validated = iron_core::validate(&iron_core::project::load(&dir).unwrap()).is_valid();
    let exists = written.iter().all(|w| dir.join(w).is_file());
    assert_eq!(doc["status"], "ok", "{reply:#}");
    assert_eq!(written, ["config/tags/boiler.yaml", "import-report.md"]);
    assert!(exists && cwd_untouched && validated);
    for outside in ["../x.yaml", "/tmp/x.yaml", "config/../../x.yaml", ""] {
        let files: iron_core::Files = [(outside.to_string(), String::new())].into();
        assert!(iron_core::project::write(Path::new("unused"), &iron_core::Files::new(), &files).is_err(), "{outside}");
    }
}

#[test]
fn req_agt_010_stderr_not_stdout_carries_startup_failures() {
    let empty = TempDir::new("mcp-missing");
    let missing = empty.join("missing");
    let out =
        Command::new(env!("CARGO_BIN_EXE_iron")).args(["agent", "mcp", missing.to_str().unwrap()]).stdin(Stdio::null()).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8(out.stderr).unwrap().contains("not an IRON project"));
}

#[cfg(unix)]
#[test]
fn req_agt_013_a_symbolic_link_or_a_path_outside_is_refused() {
    let dir = scratch("symlink");
    let victim_dir = TempDir::new("mcp-victim");
    let outside = victim_dir.join("victim");
    std::fs::write(&outside, "keep").unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("import-report.md")).unwrap();
    let args = json!({ "what": "from-io-list", "name": "io-list.xlsx", "area": "boiler", "connection": "plc_01", "map": MAP });
    let result = &tool_results(&dir, &[("generate", args)])[0];
    let tags_written = dir.join("config/tags/boiler.yaml").exists();
    let victim = std::fs::read_to_string(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("linked.xlsx")).unwrap();
    let read = &tool_results(&dir, &[("generate", json!({ "what": "from-io-list", "name": "linked.xlsx" }))])[0];
    assert_eq!(result["isError"], true, "{result:#}");
    assert!(result["content"][0]["text"].as_str().unwrap().contains("symbolic link"));
    assert_eq!(victim, "keep");
    assert!(!tags_written);
    assert_eq!(read["isError"], true, "{read:#}");
}

#[test]
fn req_agt_010_bytes_that_are_not_utf8_are_answered_and_the_server_goes_on() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_iron"))
        .args(["agent", "mcp", repo::path("examples/greenhouse").to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(b"\xff\xfe\n").unwrap();
    writeln!(stdin, "{}", handshake()).unwrap();
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    let lines: Vec<Json> = String::from_utf8(out.stdout).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert!(out.status.success());
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["error"]["code"], -32700);
    assert_eq!(lines[1]["result"]["protocolVersion"], "2025-11-25");
}

#[test]
fn req_agt_011_req_fld_001_the_probe_tool_answers_what_the_cli_answers_and_reads_only() {
    let dev = iron_testkit::modbus::device();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let host = runtime.block_on(iron_testkit::modbus::listen(dev.clone())).to_string();
    let dir = scratch("probe");
    let by_tool = tool_results(&dir, &[("probe", json!({ "host": host, "coil": "0-7", "at": "input/2", "expect": "0" }))]);
    let by_cli = cli_json(&dir, &["probe", &host, "--coil", "0-7", "--at", "input/2", "--expect", "0", "--json"]);
    assert_eq!(by_tool[0]["isError"], false);
    assert_eq!(by_tool[0]["structuredContent"], by_cli);
    let functions: Vec<u8> = iron_testkit::modbus::requests(&dev).iter().map(|(f, _, _)| *f).collect();
    assert_eq!(functions, [4, 1, 4, 1]);
    assert!(iron_testkit::modbus::writes(&dev).is_empty());
}

fn copy_of_greenhouse(name: &str) -> TempDir {
    let dir = TempDir::new(&format!("mcp-{name}"));
    let files = iron_core::project::load(&repo::path("examples/greenhouse")).unwrap();
    iron_core::project::write(dir.path(), &iron_core::Files::new(), &files).unwrap();
    dir
}

#[test]
fn req_agt_016_017_an_edit_previews_then_writes_exactly_that_or_refuses_a_file_changed_since() {
    let dir = copy_of_greenhouse("edit");
    let before = tree(&dir);
    let limit = |value: Json| json!({ "op": "set", "ref": "zone_1.air_temperature.alarms.high.limit", "value": value });
    let mut dry = limit(json!(34));
    dry["dry_run"] = json!(true);
    let preview = tool_results(&dir, &[("edit", dry)])[0]["structuredContent"].clone();
    assert_eq!((&preview["status"], &preview["written"], &preview["equipment"][0]["kind"]), (&json!("dry-run"), &json!([]), &Json::Null));
    assert!(preview["diff"].as_str().unwrap().contains("+"), "{preview:#}");
    assert_eq!(tree(&dir), before);
    let mut real = limit(json!("34"));
    real["base"] = preview["base"].clone();
    let results = tool_results(&dir, &[("edit", real.clone()), ("edit", real), ("edit", limit(json!(9999)))]);
    assert_eq!(results[0]["structuredContent"]["diff"], preview["diff"]);
    assert_eq!(results[0]["structuredContent"]["written"], json!(["config/tags/zone_1.yaml"]));
    assert_eq!(results[1]["isError"], true, "the base is stale after the write");
    assert!(results[1]["content"][0]["text"].as_str().unwrap().contains("changed since"));
    let refused = &results[2]["structuredContent"];
    assert_eq!((&refused["status"], &refused["written"]), (&json!("invalid"), &json!([])), "{refused:#}");
    let together = json!({ "edits": [
        { "op": "set", "ref": "zone_2.air_temperature.range", "value": [-10, 90] },
        { "op": "set", "ref": "zone_2.air_temperature.alarms.high.limit", "value": 80 },
    ] });
    let outside = json!({ "op": "set", "ref": "a.b", "value": 1, "file": "../x.yaml" });
    let results = tool_results(&dir, &[("edit", together), ("edit", outside)]);
    assert_eq!(results[0]["structuredContent"]["status"], "ok", "{:#}", results[0]);
    assert_eq!(results[1]["structuredContent"]["diagnostics"][0]["code"], "IRON-E070", "{:#}", results[1]);
}

#[test]
fn req_agt_018_019_a_change_that_can_move_equipment_is_left_to_a_person_who_can_apply_it() {
    let dir = copy_of_greenhouse("person");
    let before = tree(&dir);
    let project = iron_core::project::load(&dir).unwrap();
    let command = iron_core::manifest::build(&project).unwrap().commands.keys().next().unwrap().clone();
    let edit = json!({ "op": "set", "ref": format!("{command}.description"), "value": "It's open" });
    let new = json!({ "what": "command", "name": "site.siren", "target": "modbus://gh_node_1/coil/0x0013", "type": "bool" });
    let results = tool_results(&dir, &[("edit", edit), ("generate", new)]);
    let proposal = &results[0]["structuredContent"];
    assert_eq!((&proposal["status"], &proposal["written"]), (&json!("needs_person"), &json!([])), "{proposal:#}");
    assert_eq!(proposal["equipment"][0]["name"], json!(command));
    let siren = &results[1]["structuredContent"];
    assert_eq!((&siren["status"], &siren["equipment"][0]["name"]), (&json!("needs_person"), &json!("site.siren")), "{siren:#}");
    assert_eq!(tree(&dir), before);
    let apply = proposal["apply"].as_str().unwrap();
    let on_path = Path::new(env!("CARGO_BIN_EXE_iron")).parent().unwrap();
    let path = format!("{}:{}", on_path.display(), std::env::var("PATH").unwrap());
    for apply in [apply, siren["apply"].as_str().unwrap()] {
        let run = person_answers(Command::new("sh").args(["-c", apply]).current_dir(dir.path()).env("PATH", &path), number_shown);
        assert!(run.output.status.success(), "{apply}: {}", String::from_utf8_lossy(&run.output.stderr));
        assert!(run.screen.contains("can move equipment"), "{apply}");
    }
    let shown = cli_json(&dir, &["explain", &command, "--json"]);
    assert_eq!(shown["commands"][&command]["config"]["description"], "It's open");
    let option = "--allow-equipment-changes";
    let run = Command::new(env!("CARGO_BIN_EXE_iron")).args(["agent", "mcp", dir.to_str().unwrap(), option]).output().unwrap();
    assert_eq!(run.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&run.stderr).contains("unknown option"));
}

#[test]
fn req_agt_019_the_instructions_say_what_acceptance_is_before_a_client_cuts_them() {
    let (replies, _) = session(&repo::path("examples/greenhouse"), &[handshake()]);
    let reply: Json = serde_json::from_str(&replies[0]).unwrap();
    let kept: String = reply["result"]["instructions"].as_str().unwrap().chars().take(512).collect();
    for said in
        ["needs_person", "then stop", "is not acceptance", "in their own terminal", "Never run it for them", "look for another way."]
    {
        assert!(kept.contains(said), "{said}: {kept}");
    }
}

#[test]
fn req_cmd_027_a_quoted_value_is_refused_with_a_hint_that_shows_what_to_send() {
    let dir = copy_of_greenhouse("quoted");
    let edit = |field: &str, value: &str| {
        let edit = json!({ "op": "set", "ref": format!("site.grow_lights.rules.daylight.{field}"), "value": value, "dry_run": true });
        tool_results(&dir, &[("edit", edit)])[0]["structuredContent"].clone()
    };
    let refused = edit("from", "\"05:30\"");
    let hint = refused["diagnostics"][0]["hint"].as_str().unwrap();
    assert_eq!(refused["diagnostics"][0]["code"], "IRON-E058", "{refused:#}");
    assert!(hint.contains("such as 05:30, without quotes") && !hint.contains('"'), "{hint}");
    assert_eq!(edit("from", "05:30")["status"], "dry-run");
    let quoted =
        json!({ "op": "add", "ref": "site.grow_lights.rules.dark", "value": { "when": "\"zone_1.air_temperature > 5\"", "value": true } });
    let refused = tool_results(&dir, &[("edit", quoted)])[0]["structuredContent"].clone();
    assert_eq!(refused["diagnostics"][0]["code"], "IRON-E020", "{refused:#}");
    assert!(refused["diagnostics"][0]["hint"].as_str().unwrap().contains("without quotes"), "{refused:#}");
}

#[test]
fn req_agt_022_an_answer_over_the_limit_is_cut_and_says_what_to_ask_instead() {
    let dir = TempDir::new("mcp-large");
    let tag = |i: usize| format!("  t_{i}: {{ source: \"sim://sine:0:10:60s\", type: float32, unit: m, range: [0, 10] }}\n");
    std::fs::create_dir_all(dir.join("config/tags")).unwrap();
    std::fs::write(dir.join("config/tags/a.yaml"), format!("a:\n{}", (0..500).map(tag).collect::<String>())).unwrap();
    let doc = tool_results(&dir, &[("explain", json!({ "area": "a" }))])[0]["structuredContent"].clone();
    assert!(doc.to_string().chars().count() < iron_core::mcp::MAX_ANSWER_CHARS + 500);
    assert_eq!(doc["truncated"]["fields"]["tags"]["of"], 500, "{:#}", doc["truncated"]);
    assert_eq!(doc["truncated"]["fields"]["tags"]["shown"], doc["tags"].as_object().unwrap().len());
    assert!(doc["truncated"]["next"].as_str().unwrap().contains("ref"));
}

#[test]
fn req_agt_019_a_button_that_only_looks_different_is_left_to_a_person() {
    let dir = TempDir::new("mcp-button");
    let files = iron_core::project::load(&repo::path("examples/pump_station")).unwrap();
    iron_core::project::write(dir.path(), &iron_core::Files::new(), &files).unwrap();
    let before = tree(&dir);
    let button = first_button(&files);
    let edit = json!({ "edits": [{ "op": "set", "file": "config/mimics/pump_station.svg", "element": button, "attribute": "opacity", "value": "0" }] });
    let answer = tool_results(&dir, &[("edit", edit)])[0]["structuredContent"].clone();
    assert_eq!((&answer["status"], &answer["equipment"][0]["kind"]), (&json!("needs_person"), &json!("button")), "{answer:#}");
    let of_type = json!({ "op": "set", "ref": "dashboard.widgets.2.buttons.0.label", "value": "Stop", "file": "config/types/pump.yaml" });
    let of_site = json!({ "op": "set", "ref": "title", "value": "Station", "file": "config/dashboards/pump_station.yaml" });
    let results = tool_results(&dir, &[("edit", of_type), ("edit", of_site)]);
    for (result, name, file) in
        [(&results[0], "pump_1", "config/types/pump.yaml"), (&results[1], "pump_station", "config/dashboards/pump_station.yaml")]
    {
        let answer = &result["structuredContent"];
        let first = &answer["equipment"][0];
        assert_eq!((&answer["status"], &first["kind"]), (&json!("needs_person"), &json!("dashboard")), "{answer:#}");
        assert_eq!(
            (&first["name"], &first["file"], &first["commands"]),
            (&json!(name), &json!(file), &json!(["pump_1.run"])),
            "{answer:#}"
        );
    }
    assert_eq!(tree(&dir), before);
}

fn first_button(files: &iron_core::Files) -> Json {
    let drawings = iron_core::drawing::drawings(&iron_core::check(files).project);
    let button = drawings["pump_station"].bindings.iter().find(|b| b.attributes.contains_key("command")).unwrap();
    button.element.clone()
}

#[test]
fn req_agt_022_a_change_shown_in_part_names_the_command_that_shows_it_whole_and_one_huge_entry_is_shown_in_part() {
    let dir = copy_of_greenhouse("uncut");
    let long = "word ".repeat(9_000);
    let edit = json!({ "op": "set", "ref": "site.vent_setpoint.description", "value": long.trim() });
    let answer = tool_results(&dir, &[("edit", edit)])[0]["structuredContent"].clone();
    assert_eq!(answer["status"], "needs_person");
    let whole = format!("{} --dry-run", answer["apply"].as_str().unwrap());
    assert_eq!(answer["truncated"]["full"], whole);
    assert!(answer["next"].as_str().unwrap().contains(&whole));
    assert!(answer["diff"].as_str().unwrap().matches("word").count() < 9_000);
    assert_eq!(answer["equipment"][0]["name"], "site.vent_setpoint");
    let apply =
        Command::new("sh").current_dir(dir.path()).args(["-c", &whole.replacen("iron", env!("CARGO_BIN_EXE_iron"), 1)]).output().unwrap();
    assert_eq!(
        String::from_utf8(apply.stdout).unwrap().lines().filter(|l| l.starts_with('+') && l.matches("word").count() == 9_000).count(),
        1
    );

    let one = TempDir::new("mcp-one-huge");
    std::fs::create_dir_all(one.join("config/tags")).unwrap();
    let tag = format!(
        "a:\n  t: {{ source: \"sim://sine:0:10:60s\", type: float32, unit: m, range: [0, 10], description: \"{}\" }}\n",
        long.trim()
    );
    std::fs::write(one.join("config/tags/a.yaml"), tag).unwrap();
    let doc = tool_results(&one, &[("explain", json!({ "ref": "a.t" }))])[0]["structuredContent"].clone();
    let shown = doc["tags"]["a.t"]["config"].as_object().expect("the one entry is still there");
    assert!(!shown.is_empty() && doc.to_string().chars().count() < iron_core::mcp::MAX_ANSWER_CHARS + 1_000);
    assert_eq!(doc["truncated"]["full"], "iron explain a.t --json", "{:#}", doc["truncated"]);
}

fn copy_of_pump_logic(name: &str) -> TempDir {
    let dir = TempDir::new(&format!("mcp-{name}"));
    let files = iron_core::project::load(&repo::path("examples/pump_logic")).unwrap();
    iron_core::project::write(dir.path(), &iron_core::Files::new(), &files).unwrap();
    dir
}

#[test]
fn req_cfg_008_an_edit_names_what_the_plc_program_still_lacks_and_calls_nothing_valid() {
    let dir = copy_of_pump_logic("still-needed");
    let tag = ["generate", "tag", "room.start", "--source", "modbus://ps_plc/discrete/77", "--type", "bool"];
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_iron")).args(args).current_dir(dir.path()).output().unwrap();
        (out.status.code(), String::from_utf8(out.stdout).unwrap())
    };
    let (code, said) = run(&tag);
    assert!(code == Some(0) && said.contains("tag room.start added") && !said.contains("— valid"), "{said}");
    assert!(said.contains("→ tag room.start has no variable room_start") && said.contains("Declare room_start : BOOL;"), "{said}");
    assert!(!said.contains("❌"), "{said}");
    assert_eq!(run(&["validate"]).0, Some(1));

    let args = json!({ "what": "tag", "name": "room.stop", "source": "modbus://ps_plc/discrete/78", "type": "bool" });
    let answer = tool_results(&dir, &[("generate", args)])[0]["structuredContent"].clone();
    assert_eq!((&answer["status"], &answer["diagnostics"], &answer["earlier_errors"]), (&json!("ok"), &json!([]), &json!(1)), "{answer:#}");
    assert_eq!(answer["still_needed"][0]["code"], "IRON-E152", "{answer:#}");

    let (code, said) = run(&["edit", "set", "room.start.description", "Start"]);
    assert!(code == Some(0) && said.contains("2 errors from before this change") && !said.contains("— valid"), "{said}");
}

#[test]
fn req_cfg_008_an_edit_that_breaks_a_working_program_is_an_error_in_every_answer_and_never_called_right() {
    let dir = copy_of_pump_logic("broken-by-edit");
    let edits = json!([
        { "op": "set", "ref": "station.reset.type", "value": "int16" },
        { "op": "set", "ref": "station.reset.target", "value": "modbus://ps_plc/holding/5" },
    ]);
    let answer = tool_results(&dir, &[("edit", json!({ "edits": edits }))])[0]["structuredContent"].clone();
    assert_eq!((&answer["status"], &answer["still_needed"]), (&json!("needs_person"), &Json::Null), "{answer:#}");
    assert_eq!(
        (&answer["diagnostics"][0]["code"], &answer["diagnostics"][0]["severity"]),
        (&json!("IRON-E153"), &json!("error")),
        "{answer:#}"
    );

    let mut command = Command::new(env!("CARGO_BIN_EXE_iron"));
    command.current_dir(dir.path()).args(["edit", "--edits", &edits.to_string()]);
    let asked = person_answers(&command, |_| "no\n".to_string()).screen;
    assert!(asked.contains("❌") && asked.contains("IRON-E153") && !asked.contains("no other new error"), "{asked}");

    let tag = [
        "generate",
        "tag",
        "station.fresh",
        "--source",
        "modbus://ps_plc/holding/9",
        "--type",
        "int16",
        "--unit",
        "m",
        "--range",
        "[0, 9]",
        "--dry-run",
    ];
    let out = Command::new(env!("CARGO_BIN_EXE_iron")).args(tag).current_dir(dir.path()).output().unwrap();
    assert!(String::from_utf8(out.stdout).unwrap().contains("no other new error; `iron validate` fails until this is done:"));
    let without_unit = "{ source: \"modbus://ps_plc/holding/8\", type: int16, range: [0, 9] }";
    let add = ["edit", "add", "station.bare", without_unit, "--file", "config/tags/station.yaml", "--dry-run"];
    let out = Command::new(env!("CARGO_BIN_EXE_iron")).args(add).current_dir(dir.path()).output().unwrap();
    assert!(String::from_utf8(out.stdout).unwrap().contains("no other new error, 1 new warning; `iron validate` fails"));
    let program = dir.join("plc/ps_plc/station.st");
    let source = std::fs::read_to_string(&program).unwrap();
    std::fs::write(&program, source.replacen("VAR_OUTPUT", "VAR_OUTPUT\n    station_fresh : BOOL;", 1)).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_iron")).args(tag).current_dir(dir.path()).output().unwrap();
    let said = String::from_utf8(out.stdout).unwrap();
    assert!(said.contains("❌") && said.contains("IRON-E153") && !said.contains("no other new error"), "{said}");

    let written: Vec<&str> = tag.iter().copied().filter(|arg| *arg != "--dry-run").chain(["--json"]).collect();
    let out = Command::new(env!("CARGO_BIN_EXE_iron")).args(&written).current_dir(dir.path()).output().unwrap();
    let answer: Json = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!((out.status.code(), &answer["status"]), (Some(1), &json!("written_with_errors")), "{answer:#}");
    assert!(!answer["written"].as_array().unwrap().is_empty(), "{answer:#}");
    let ending = "written, and the project has errors; do not repeat the change, fix them: iron validate\n";
    let retyped = ["edit", "set", "station.fresh.type", "uint16"];
    let out = Command::new(env!("CARGO_BIN_EXE_iron")).args(retyped).current_dir(dir.path()).output().unwrap();
    let said = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.code() == Some(1) && said.ends_with(ending), "{said}");
    let accepted = person_accepts(&command);
    let said = String::from_utf8(accepted.stdout).unwrap();
    assert!(accepted.status.code() == Some(1) && said.contains("written: ") && said.ends_with(ending), "{said}");
    let set = json!({ "op": "set", "ref": "station.fresh.type", "value": "float32" });
    let answer = tool_results(&dir, &[("edit", set)])[0]["structuredContent"].clone();
    assert_eq!((&answer["status"], &answer["diagnostics"][0]["code"]), (&json!("written_with_errors"), &json!("IRON-E153")), "{answer:#}");
}

#[test]
fn req_plc_013_022_the_program_goes_out_as_a_file_and_comes_back_only_by_a_person() {
    let dir = copy_of_pump_logic("plc-exchange");
    let by_tool = tool_results(&dir, &[("plc", json!({ "what": "export" }))])[0]["structuredContent"].clone();
    assert_eq!((&by_tool["status"], &by_tool["written"]), (&json!("ok"), &json!(["ps_plc.xml"])), "{by_tool:#}");
    assert_eq!(cli_json(&dir, &["plc", "export", "--json"]), by_tool);
    let run = by_tool["variables"].as_array().unwrap().iter().find(|v| v["path"] == "station.run").unwrap();
    assert_eq!((&run["variable"], &run["address"]), (&json!("station_run"), &json!("modbus://ps_plc/coil/0x0000")));
    let xml = std::fs::read_to_string(dir.join("ps_plc.xml")).unwrap();
    assert_eq!(cli_json(&dir, &["plc", "import", "ps_plc.xml", "--json"])["written"], json!([]));

    let edited = xml.replacen("PT := T#3s", "PT := T#4s", 1).replace("productName=\"IRON\"", "productName=\"CODESYS\"");
    std::fs::write(dir.join("ps_plc.xml"), &edited).unwrap();
    let refused = Command::new(env!("CARGO_BIN_EXE_iron")).args(["plc", "export"]).current_dir(dir.path()).output().unwrap();
    assert_eq!(refused.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("was not written by IRON"));
    assert_eq!(std::fs::read_to_string(dir.join("ps_plc.xml")).unwrap(), edited);

    let before = tree(&dir);
    let import = json!({ "what": "import", "file": "ps_plc.xml" });
    let proposal = tool_results(&dir, &[("plc", import)])[0]["structuredContent"].clone();
    assert_eq!((&proposal["status"], &proposal["written"]), (&json!("needs_person"), &json!([])), "{proposal:#}");
    assert!(proposal["diff"].as_str().unwrap().contains("T#4s"), "{proposal:#}");
    assert_eq!(tree(&dir), before);
    let apply: Vec<&str> = proposal["apply"].as_str().unwrap().split_whitespace().skip(1).collect();
    let run = person_accepts(Command::new(env!("CARGO_BIN_EXE_iron")).current_dir(dir.path()).args(apply).arg("--json"));
    assert_eq!(serde_json::from_slice::<Json>(&run.stdout).unwrap()["written"], json!(["plc/ps_plc/pump.st"]));

    let broken = edited.replace("END_IF", "END_CASE");
    std::fs::write(dir.join("ps_plc.xml"), broken).unwrap();
    let before = tree(&dir);
    let answer = tool_results(&dir, &[("plc", json!({ "what": "import", "file": "ps_plc.xml" }))])[0]["structuredContent"].clone();
    assert_eq!((&answer["status"], &answer["written"]), (&json!("invalid"), &json!([])), "{answer:#}");
    let unbound = xml.replace("station_running", "station_runs");
    std::fs::write(dir.join("ps_plc.xml"), unbound).unwrap();
    let answer = tool_results(&dir, &[("plc", json!({ "what": "import", "file": "ps_plc.xml" }))])[0]["structuredContent"].clone();
    assert_eq!((&answer["status"], &answer["written"]), (&json!("invalid"), &json!([])), "{answer:#}");
    assert!(answer["diff"].as_str().unwrap().contains("station_runs"), "{answer:#}");
    let sources = |tree: Vec<(String, Vec<u8>)>| tree.into_iter().filter(|(file, _)| file.contains("plc/")).collect::<Vec<_>>();
    assert_eq!(sources(tree(&dir)), sources(before));
}
