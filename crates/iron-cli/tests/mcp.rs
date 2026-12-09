use iron_config::yaml::{Kind, Node};
use serde_json::{json, Value as Json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn repo(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join(rel)
}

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

fn expected(n: &Node) -> Json {
    match &n.kind {
        Kind::Scalar { text, quoted: true } => Json::from(text.as_str()),
        Kind::Scalar { text, quoted: false } => match text.as_str() {
            "true" => Json::from(true),
            "false" => Json::from(false),
            "null" => Json::Null,
            t => t.parse::<i64>().map(Json::from).or_else(|_| t.parse::<f64>().map(Json::from)).unwrap_or_else(|_| Json::from(t)),
        },
        Kind::Seq(items) => Json::Array(items.iter().map(expected).collect()),
        Kind::Map(entries) => Json::Object(entries.iter().map(|e| (e.key.clone(), expected(&e.value))).collect()),
    }
}

fn contains(got: &Json, want: &Json, at: &str) -> Result<(), String> {
    match (got, want) {
        (Json::Object(g), Json::Object(w)) if w.is_empty() && !g.is_empty() => Err(format!("{at}: got {got}, want {{}}")),
        (Json::Object(g), Json::Object(w)) => w.iter().try_for_each(|(k, wv)| {
            let here = format!("{at}.{k}");
            g.get(k).ok_or(format!("{here} missing")).and_then(|gv| contains(gv, wv, &here))
        }),
        (Json::Array(g), Json::Array(w)) if g.len() == w.len() => {
            g.iter().zip(w).enumerate().try_for_each(|(i, (gv, wv))| contains(gv, wv, &format!("{at}[{i}]")))
        }
        _ if got == want => Ok(()),
        _ => Err(format!("{at}: got {got}, want {want}")),
    }
}

#[test]
fn req_agt_010_011_mcp_vectors() {
    let src = std::fs::read_to_string(repo("conformance/mcp.yaml")).unwrap();
    let (root, problems) = iron_config::yaml::parse(&src);
    assert!(problems.iter().all(|p| !p.syntax), "{problems:?}");
    let root = root.unwrap();
    let cases = root.get("cases").unwrap().items().unwrap();
    assert!(cases.len() >= 5);
    for case in cases {
        let name = case.get("name").unwrap().as_str().unwrap();
        let exchange = case.get("exchange").unwrap().items().unwrap();
        let lines: Vec<String> = exchange.iter().map(|x| x.get("send").unwrap().as_str().unwrap().to_string()).collect();
        let wanted: Vec<Json> =
            exchange.iter().map(|x| x.get("expect").unwrap()).filter(|e| e.as_str() != Some("none")).map(expected).collect();
        let (replies, _) = session(&repo("examples/greenhouse"), &lines);
        assert_eq!(replies.len(), wanted.len(), "case '{name}': {replies:#?}");
        for (reply, want) in replies.iter().zip(&wanted) {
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

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("iron-mcp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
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
    let greenhouse = repo("examples/greenhouse");
    let pairs: Vec<((&str, Json), Vec<&str>)> = vec![
        (("validate", json!({})), vec!["validate", "--json"]),
        (("explain", json!({ "ref": "zone_1.vpd" })), vec!["explain", "zone_1.vpd", "--json"]),
        (("explain", json!({ "area": "zone_2" })), vec!["explain", "--area", "zone_2", "--json"]),
        (("explain", json!({ "effective": true, "ref": "site" })), vec!["explain", "--effective", "site", "--json"]),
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
    let proposal = tool_results(&dir, &[("generate", json!({ "what": "from-io-list", "file": "io-list.xlsx" }))]);
    assert_eq!(proposal[0]["structuredContent"], cli_json(&dir, &["generate", "from-io-list", "io-list.xlsx", "--json"]));
    let twin = scratch("parity-twin");
    let args = json!({ "what": "from-io-list", "file": "io-list.xlsx", "area": "boiler", "connection": "plc_01", "map": MAP });
    let by_tool = tool_results(&dir, &[("generate", args)]);
    let argv = ["generate", "from-io-list", "io-list.xlsx", "--area", "boiler", "--connection", "plc_01", "--map", MAP, "--json"];
    let by_cli = cli_json(&twin, &argv);
    let same_files = tree(&dir) == tree(&twin);
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::remove_dir_all(&twin).unwrap();
    assert_eq!(by_tool[0]["structuredContent"], by_cli);
    assert_eq!(by_cli["status"], "ok");
    assert!(same_files);
}

#[test]
fn req_agt_012_generate_without_map_writes_nothing_and_proposes_the_columns() {
    let dir = scratch("proposal");
    let before = tree(&dir);
    let result = &tool_results(&dir, &[("generate", json!({ "what": "from-io-list", "file": "io-list.xlsx", "area": "boiler" }))])[0];
    assert_eq!(tree(&dir), before);
    std::fs::remove_dir_all(&dir).unwrap();
    let doc = &result["structuredContent"];
    assert_eq!(doc["status"], "proposal", "{result:#}");
    assert_eq!(doc["map"], MAP);
    assert_eq!(doc["mapping"][0], json!({ "column": 2, "header": "Tag No", "target": "name" }));
    assert_eq!(doc["written"], json!([]));
}

#[test]
fn req_agt_013_generate_writes_only_inside_the_project_it_serves() {
    let dir = scratch("import");
    let elsewhere = std::env::temp_dir().join(format!("iron-mcp-cwd-{}", std::process::id()));
    std::fs::create_dir_all(&elsewhere).unwrap();
    let args = json!({ "what": "from-io-list", "file": "io-list.xlsx", "area": "boiler", "connection": "plc_01", "map": MAP });
    let mut child = Command::new(env!("CARGO_BIN_EXE_iron"))
        .current_dir(&elsewhere)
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
    let cwd_untouched = std::fs::read_dir(&elsewhere).unwrap().next().is_none();
    let validated = iron_core::validate(&iron_core::project::load(&dir).unwrap()).is_valid();
    let exists = written.iter().all(|w| dir.join(w).is_file());
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::remove_dir_all(&elsewhere).unwrap();
    assert_eq!(doc["status"], "ok", "{reply:#}");
    assert_eq!(written, ["config/tags/boiler.yaml", "import-report.md"]);
    assert!(exists && cwd_untouched && validated);
    for outside in ["../x.yaml", "/tmp/x.yaml", "config/../../x.yaml", ""] {
        let files: iron_core::Files = [(outside.to_string(), String::new())].into();
        assert!(iron_core::project::write(Path::new("unused"), &files).is_err(), "{outside}");
    }
}

#[test]
fn req_agt_010_stderr_not_stdout_carries_startup_failures() {
    let missing = std::env::temp_dir().join(format!("iron-mcp-missing-{}", std::process::id()));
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
    let outside = std::env::temp_dir().join(format!("iron-mcp-victim-{}", std::process::id()));
    std::fs::write(&outside, "keep").unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("import-report.md")).unwrap();
    let args = json!({ "what": "from-io-list", "file": "io-list.xlsx", "area": "boiler", "connection": "plc_01", "map": MAP });
    let result = &tool_results(&dir, &[("generate", args)])[0];
    let tags_written = dir.join("config/tags/boiler.yaml").exists();
    let victim = std::fs::read_to_string(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("linked.xlsx")).unwrap();
    let read = &tool_results(&dir, &[("generate", json!({ "what": "from-io-list", "file": "linked.xlsx" }))])[0];
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::remove_file(&outside).unwrap();
    assert_eq!(result["isError"], true, "{result:#}");
    assert!(result["content"][0]["text"].as_str().unwrap().contains("symbolic link"));
    assert_eq!(victim, "keep");
    assert!(!tags_written);
    assert_eq!(read["isError"], true, "{read:#}");
}

#[test]
fn req_agt_010_bytes_that_are_not_utf8_are_answered_and_the_server_goes_on() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_iron"))
        .args(["agent", "mcp", repo("examples/greenhouse").to_str().unwrap()])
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
