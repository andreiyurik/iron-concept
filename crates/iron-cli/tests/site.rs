use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use iron_domain::auth::Role;
use iron_runtime::Options;
use iron_testkit::dir::TempDir;
use iron_testkit::http::eventually;
use serde_json::{json, Value as Json};

const TAGS: &str = "plant:
  level: { source: \"sim://step:90:90:1s\", type: float64, unit: \"%\", scan_rate: 100ms, range: [0, 100], alarms: { high: { limit: 80, priority: 1, message: High } } }
other:
  depth: { source: \"sim://step:1:1:1s\", type: float64, unit: m, scan_rate: 100ms, range: [0, 100] }
";

fn iron(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_iron"));
    for variable in ["IRON_SITE_URL", "IRON_SITE_TOKEN", "IRON_SITE_TOKEN_FILE", "IRON_SITE_CERT"] {
        command.env_remove(variable);
    }
    command.args(args).current_dir(dir).envs(env.iter().copied()).output().unwrap()
}

fn doc(out: &Output) -> Json {
    serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stderr)))
}

fn mcp_site(dir: &Path, arguments: &Json, env: &[(&str, &str)]) -> Json {
    let mut child = Command::new(env!("CARGO_BIN_EXE_iron"))
        .args(["agent", "mcp", "."])
        .current_dir(dir)
        .envs(env.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let hello = json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } } });
    let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "site", "arguments": arguments } });
    writeln!(child.stdin.take().unwrap(), "{hello}\n{call}").unwrap();
    let out = String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap();
    serde_json::from_str::<Json>(out.lines().nth(1).unwrap()).unwrap()["result"].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn req_agt_020_023_a_running_site_is_read_with_a_token_from_a_file_and_never_changed() {
    let root = TempDir::new("cli-site");
    let project = root.join("project");
    std::fs::create_dir_all(project.join("config/tags")).unwrap();
    std::fs::write(project.join("config/tags/plant.yaml"), TAGS).unwrap();
    let data = root.join("data");
    let made = iron(&project, &["token", "add", "reader", "--data-dir", data.to_str().unwrap()], &[]);
    let token = String::from_utf8(made.stdout).unwrap();
    assert!(token.starts_with("iron_read_") && token.lines().count() == 1, "{token}");
    let mut options = Options::new(&project);
    options.listen = "127.0.0.1:0".parse().unwrap();
    options.data_dir = Some(data.clone());
    iron_auth_user(&data);
    let site = iron_runtime::start(options).await.unwrap();
    let url = format!("http://{}", site.address);
    let without = iron(&project, &["site", "values"], &[("IRON_SITE_URL", &url)]);
    let error = String::from_utf8(without.stderr).unwrap();
    assert!(without.status.code() == Some(2) && error.contains("iron token add NAME"), "{error}");
    let file = root.join("token");
    std::fs::write(&file, &token).unwrap();
    let env = [("IRON_SITE_URL", url.as_str()), ("IRON_SITE_TOKEN_FILE", file.to_str().unwrap())];
    let read = |args: &[&str]| doc(&iron(&project, &[&["site"], args, &["--json"]].concat(), &env));
    let values = eventually("a value", || async {
        let doc = read(&["values", "--area", "plant"]);
        (doc["values"][0]["value"] == 90.0).then_some(doc)
    })
    .await;
    let level = &values["values"][0];
    assert_eq!((&level["tag"], &level["quality"], &level["unit"]), (&json!("plant.level"), &json!("UNCERTAIN"), &json!("%")));
    assert!(level["age_s"].as_i64().unwrap() < 60 && values["page"]["of"] == 1, "{values:#}");
    let first = read(&["values", "--limit", "1"]);
    assert_eq!(first["page"], json!({ "offset": 0, "shown": 1, "of": 2, "next_offset": 1 }));
    assert_eq!(read(&["values", "--limit", "1", "--offset", "1"])["page"].get("next_offset"), None);
    let alarms = eventually("the alarm", || async {
        let doc = read(&["alarms"]);
        doc["alarms"].as_array().unwrap().iter().any(|a| a["tag"] == "plant.level").then_some(doc)
    })
    .await;
    assert!(alarms["alarms"].as_array().unwrap().iter().all(|a| a["active"] == true || a["unacknowledged"] == true));
    let history = eventually("history", || async {
        let doc = read(&["history", "--tag", "plant.level", "--last", "5m"]);
        doc["history"].as_array().is_some_and(|h| h.iter().any(|i| i["value"] == 90.0)).then_some(doc)
    })
    .await;
    assert_eq!(history["width"], "raw");
    let commands = read(&["commands"]);
    assert!(commands["commands"] == json!([]) && commands["covers"].as_str().unwrap().contains("50 latest"), "{commands:#}");
    for (args, why) in [(["commands", "--tag", "plant.level"], "commands"), (["values", "--last", "1h"], "history")] {
        let refused = iron(&project, &[&["site"][..], &args].concat(), &env);
        let error = String::from_utf8(refused.stderr).unwrap();
        assert!(refused.status.code() == Some(2) && error.contains(why) && error.contains(args[1]), "{error}");
    }
    let unknown = iron(&project, &["site", "history", "--tag", "plant.none"], &env);
    assert!(String::from_utf8(unknown.stderr).unwrap().contains("what=values"));
    let over_mcp = mcp_site(&project, &json!({ "what": "values", "tag": "plant.level", "limit": 5 }), &env);
    assert_eq!(over_mcp["structuredContent"]["values"][0]["value"], 90.0, "{over_mcp:#}");
    for argument in ["token", "url"] {
        let refused = mcp_site(&project, &json!({ "what": "values", argument: "x" }), &env);
        assert_eq!(refused["isError"], true, "the {argument} is never an argument");
    }
    assert!(!over_mcp.to_string().contains(token.trim()));
    site.shutdown().await.unwrap();
    assert!(iron_core::ops::find("token").is_none(), "iron token is no MCP tool: credentials never pass through an agent");
}

fn iron_auth_user(data: &Path) {
    let mut store = iron_runtime::users::open(Some(data)).unwrap();
    store.add("anna", Role::Admin, "tractor-silo-47").unwrap();
}

#[test]
fn req_agt_023_a_token_never_leaves_over_plain_http_or_in_an_error() {
    let dir = TempDir::new("cli-site-plain");
    let token = "iron_read_0123456789abcdef0123456789abcdef";
    for url in ["http://192.0.2.9:4000", "http://localhost.example:4000", "http://127.0.0.1@192.0.2.9", "ftp://localhost", "https://h/path"]
    {
        let out = iron(dir.path(), &["site", "values"], &[("IRON_SITE_URL", url), ("IRON_SITE_TOKEN", token)]);
        let error = String::from_utf8(out.stderr).unwrap();
        assert!(out.status.code() == Some(2) && error.contains("IRON_SITE_URL") && !error.contains(token), "{url}: {error}");
    }
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let out = iron(dir.path(), &["site", "values"], &[("IRON_SITE_URL", &format!("http://127.0.0.1:{port}")), ("IRON_SITE_TOKEN", token)]);
    let error = String::from_utf8(out.stderr).unwrap();
    assert!(error.contains("no IRON server answers") && error.contains("iron server --sim"), "{error}");
    let missing = iron(dir.path(), &["site", "values"], &[("IRON_SITE_TOKEN_FILE", "/nonexistent/token")]);
    assert!(String::from_utf8(missing.stderr).unwrap().contains("IRON_SITE_TOKEN_FILE: cannot read its file"));
}

#[test]
fn req_agt_023_a_redirect_never_carries_the_token_and_an_echoed_one_is_hidden() {
    use std::io::Read;
    let token = "iron_read_0123456789abcdef0123456789abcdef";
    let dir = TempDir::new("cli-site-echo");
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    other.set_nonblocking(true).unwrap();
    let body = json!({ "error": { "code": "x", "message": format!("you sent {token}") } }).to_string();
    let moved = format!(
        "HTTP/1.1 302 Found\r\nLocation: http://{}/\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        other.local_addr().unwrap(),
        body.len()
    );
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let answering = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = stream.read(&mut [0; 4096]).unwrap();
        stream.write_all(moved.as_bytes()).unwrap();
    });
    let out = iron(dir.path(), &["site", "values"], &[("IRON_SITE_URL", &url), ("IRON_SITE_TOKEN", token)]);
    answering.join().unwrap();
    let error = String::from_utf8(out.stderr).unwrap();
    assert!(error.contains("you sent <token>") && !error.contains(token), "{error}");
    assert!(other.accept().is_err(), "the redirect was not followed");
}

async fn tls_site(root: &TempDir, named: &str) -> (String, PathBuf, tokio::task::JoinHandle<()>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let tls = iron_runtime::tls::prepare(None, root.path(), named.parse().unwrap()).unwrap();
    let cert = tls.pair.cert.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("https://{}", listener.local_addr().unwrap());
    let serving = tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let Ok(mut stream) = tls.acceptor.accept(stream).await else { continue };
            let _ = stream.read(&mut [0; 4096]).await;
            let body = r#"{"error":{"code":"reached","message":"reached the site"}}"#;
            let answer = format!("HTTP/1.1 503 Busy\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            let _ = stream.write_all(answer.as_bytes()).await;
            let _ = stream.shutdown().await;
        }
    });
    (url, cert, serving)
}

#[tokio::test(flavor = "multi_thread")]
async fn req_agt_023_a_self_signed_site_is_trusted_only_by_the_certificate_a_person_names() {
    let root = TempDir::new("cli-site-tls");
    let (url, cert, serving) = tls_site(&root, "127.0.0.1").await;
    let stranger = String::from_utf8(iron(root.path(), &["site", "values"], &[("IRON_SITE_URL", &url)]).stderr).unwrap();
    assert!(stranger.contains("not trusted") && stranger.contains("IRON_SITE_CERT"), "{stranger}");
    let env = [("IRON_SITE_URL", url.as_str()), ("IRON_SITE_CERT", cert.to_str().unwrap())];
    let known = String::from_utf8(iron(root.path(), &["site", "values"], &env).stderr).unwrap();
    assert!(known.contains("reached the site"), "{known}");
    serving.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_agt_023_a_trusted_certificate_for_other_addresses_is_told_with_the_addresses_it_has() {
    let root = TempDir::new("cli-site-tls-name");
    let (url, cert, serving) = tls_site(&root, "127.0.0.2").await;
    let env = [("IRON_SITE_URL", url.as_str()), ("IRON_SITE_CERT", cert.to_str().unwrap())];
    let error = String::from_utf8(iron(root.path(), &["site", "values"], &env).stderr).unwrap();
    assert!(error.contains("its certificate is for localhost, 127.0.0.2") && error.contains("not for 127.0.0.1;"), "{error}");
    assert!(error.contains("--tls-cert") && !error.contains("copy tls/cert.pem"), "{error}");
    serving.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn req_agt_020_every_entry_is_reached_by_following_next_offset_when_a_page_would_not_fit() {
    let root = TempDir::new("cli-site-pages");
    let project = root.join("project");
    std::fs::create_dir_all(project.join("config/tags")).unwrap();
    let name = |i: usize| format!("t{i:03}_{}", "x".repeat(56));
    let unit = "u".repeat(120);
    let tag = |i: usize| format!("  {}: {{ source: \"sim://step:1:1:1s\", type: float64, unit: {unit}, range: [0, 10] }}\n", name(i));
    std::fs::write(project.join("config/tags/plant.yaml"), format!("plant:\n{}", (0..300).map(tag).collect::<String>())).unwrap();
    let mut options = Options::new(&project);
    options.listen = "127.0.0.1:0".parse().unwrap();
    options.data_dir = Some(root.join("data"));
    options.sim = true;
    let site = iron_runtime::start(options).await.unwrap();
    let url = format!("http://{}", site.address);
    let mut seen = Vec::new();
    let mut offset = 0;
    loop {
        let answer = mcp_site(&project, &json!({ "what": "values", "limit": 200, "offset": offset }), &[("IRON_SITE_URL", &url)]);
        let doc = &answer["structuredContent"];
        assert!(doc["truncated"].is_null() && doc.to_string().chars().count() <= iron_core::mcp::MAX_ANSWER_CHARS, "{answer:#}");
        let page: Vec<String> = doc["values"].as_array().unwrap().iter().map(|v| v["tag"].as_str().unwrap().to_string()).collect();
        assert_eq!(doc["page"]["shown"], page.len());
        assert!(page.len() < 200, "the page is cut by its size, not by the limit");
        seen.extend(page);
        match doc["page"]["next_offset"].as_u64() {
            Some(next) => offset = next,
            None => break,
        }
    }
    let all: Vec<String> = (0..300).map(|i| format!("plant.{}", name(i))).collect();
    assert_eq!(seen, all);
    site.shutdown().await.unwrap();
}
