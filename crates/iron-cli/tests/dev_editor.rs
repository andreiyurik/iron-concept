use std::io::{BufRead, BufReader, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;

use iron_config::file_hash;
use iron_testkit::dir::TempDir;
use iron_testkit::http::{get, get_as, login, post, post_as, Answer, PASSWORD};
use serde_json::{json, Value};

const TAGS: &str = "pump_1:\n  running: { source: \"sim://step:false:true:30s\", type: bool }\n";
const MIMIC: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 50\">\n  <title>Plant</title>\n  <circle id=\"pump\" data-iron-tag=\"pump_1.running\"\n          cx=\"10\" cy=\"10\" r=\"5\"/>\n</svg>\n";
const FILE: &str = "config/mimics/plant.svg";

struct Site {
    root: TempDir,
    child: Child,
    address: SocketAddr,
}

impl Drop for Site {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Site {
    fn project(&self) -> PathBuf {
        self.root.join("plant")
    }

    fn read(&self, file: &str) -> String {
        std::fs::read_to_string(self.project().join(file)).unwrap()
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.project().join(file), text).unwrap();
    }
}

fn add_user(data: &Path, name: &str, role: &str) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_iron"))
        .args(["user", "add", name, "--role", role, "--password-stdin", "--data-dir", data.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(format!("{PASSWORD}\n").as_bytes()).unwrap();
    assert!(child.wait().unwrap().success(), "iron user add {name}");
}

fn start(what: &str, command: &[&str]) -> Site {
    let root = TempDir::new(&format!("cli-editor-{what}"));
    let project = root.join("plant");
    std::fs::create_dir_all(project.join("config/tags")).unwrap();
    std::fs::create_dir_all(project.join("config/mimics")).unwrap();
    std::fs::write(project.join("config/tags/plant.yaml"), TAGS).unwrap();
    std::fs::write(project.join(FILE), MIMIC).unwrap();
    let data = root.join("data");
    for (name, role) in [("vera", "viewer"), ("otto", "operator"), ("erik", "engineer")] {
        add_user(&data, name, role);
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_iron"))
        .args(command)
        .args(["--project", project.to_str().unwrap(), "--listen", "127.0.0.1:0", "--data-dir", data.to_str().unwrap(), "--log", "warn"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = BufReader::new(child.stdout.take().unwrap());
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in stdout.lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    let serving = rx.iter().find(|line| line.contains("serving http://")).expect("the site reports where it serves");
    let address = serving.split("http://").nth(1).and_then(|rest| rest.split_whitespace().next()).unwrap().parse().unwrap();
    std::thread::spawn(move || rx.iter().for_each(drop));
    Site { root, child, address }
}

fn dev(what: &str) -> Site {
    start(what, &["dev"])
}

async fn send(site: &Site, cookie: Option<&str>, body: &Value) -> Answer {
    match cookie {
        Some(cookie) => post_as(site.address, cookie, "/api/v1/dev/edits", &body.to_string()).await,
        None => post(site.address, "/api/v1/dev/edits", &body.to_string()).await,
    }
}

fn set_radius(base: &Value, radius: &str) -> Value {
    json!({ "file": FILE, "base": base, "edits": [{ "op": "set", "file": FILE, "element": "pump", "attribute": "r", "value": radius }] })
}

fn code(answer: &Answer) -> (u16, String) {
    (answer.status, answer.json()["error"]["code"].as_str().unwrap_or_default().to_string())
}

fn refused(status: u16, error: &str) -> (u16, String) {
    (status, error.to_string())
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_025_the_editor_reads_a_mimic_and_its_hash_for_an_engineer_under_iron_dev() {
    let site = dev("read");
    let read = get(site.address, "/api/v1/dev/mimics/plant").await;
    assert_eq!(read.status, 200, "{}", read.body);
    assert_eq!(read.json(), json!({ "name": "plant", "text": MIMIC, "hash": file_hash(MIMIC) }));
    let engineer = login(site.address, "erik").await;
    assert_eq!(get_as(site.address, &engineer, "/api/v1/dev/mimics/plant").await.status, 200);
    for name in ["vera", "otto"] {
        let cookie = login(site.address, name).await;
        assert_eq!(code(&get_as(site.address, &cookie, "/api/v1/dev/mimics/plant").await), refused(403, "role"), "{name}");
    }
    for unknown in ["tank", "%2E%2E%2Ftags%2Fplant", "..%2F..%2Fplant", "Plant"] {
        assert_eq!(code(&get(site.address, &format!("/api/v1/dev/mimics/{unknown}")).await), refused(404, "unknown_mimic"), "{unknown}");
    }
    site.write("config/mimics/broken.svg", &MIMIC.replace("pump_1.running", "pump_9.running"));
    let broken = get(site.address, "/api/v1/dev/mimics/broken").await;
    assert_eq!(code(&broken), refused(422, "invalid_mimic"));
    let diagnostics = broken.json()["diagnostics"].clone();
    assert_eq!(diagnostics[0]["code"], "IRON-E114", "{diagnostics}");
    assert_eq!(diagnostics[0]["location"]["file"], "config/mimics/broken.svg");
    assert!(!broken.body.contains("<svg"), "markup that did not validate never reaches the browser: {}", broken.body);
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_025_026_a_server_that_is_not_iron_dev_has_no_editor() {
    let site = start("server", &["server", "--role", "all", "--sim"]);
    assert_eq!(code(&get(site.address, "/api/v1/dev/mimics/plant").await), refused(404, "not_found"));
    assert_eq!(code(&send(&site, None, &set_radius(&json!(file_hash(MIMIC)), "6")).await), refused(404, "not_found"));
    assert_eq!(site.read(FILE), MIMIC);
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_026_027_a_set_writes_exactly_its_bytes_answers_them_and_is_served_at_once() {
    let site = dev("write");
    let base = json!(file_hash(MIMIC));
    keep_mode(&site);
    for name in ["vera", "otto"] {
        let cookie = login(site.address, name).await;
        assert_eq!(code(&send(&site, Some(&cookie), &set_radius(&base, "6")).await), refused(403, "role"), "{name}");
    }
    assert_eq!(site.read(FILE), MIMIC);
    let engineer = login(site.address, "erik").await;
    let answer = send(&site, Some(&engineer), &set_radius(&base, "6")).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    let after = MIMIC.replacen("r=\"5\"", "r=\"6\"", 1);
    assert_eq!(site.read(FILE), after);
    let config = get(site.address, "/api/v1/dev").await.json()["config"].clone();
    let served = json!({ "generation": 2, "config": config });
    assert_eq!(
        answer.json(),
        json!({ "written": true, "hash": file_hash(&after), "text": after, "applied": "in_place", "served": served })
    );
    assert_eq!(std::fs::read_dir(site.project().join("config/mimics")).unwrap().count(), 1, "no temporary file is left");
    kept_mode(&site);
    assert!(get(site.address, "/api/v1/mimics/plant").await.body.contains("r=\"6\""), "served when the answer arrives");
    assert_eq!(code(&send(&site, None, &set_radius(&base, "7")).await), refused(409, "stale_file"));
    assert_eq!(site.read(FILE), after, "a stale base writes nothing");
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_026_cfg_008_a_dry_run_a_failed_batch_a_file_outside_the_mimics_and_an_invalid_project_write_nothing() {
    let site = dev("refuse");
    let base = json!(file_hash(MIMIC));
    let mut dry = set_radius(&base, "6");
    dry["dry_run"] = json!(true);
    let answer = send(&site, None, &dry).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert_eq!(answer.json(), json!({ "written": false, "hash": file_hash(&MIMIC.replacen("r=\"5\"", "r=\"6\"", 1)) }));
    let mut batch = set_radius(&base, "6");
    batch["edits"].as_array_mut().unwrap().push(json!({ "op": "remove", "file": FILE, "element": "pump", "attribute": "fill" }));
    let failed = send(&site, None, &batch).await;
    assert_eq!(code(&failed), refused(422, "invalid_edit"));
    assert_eq!(failed.json()["diagnostics"][0]["code"], "IRON-E071", "{}", failed.body);
    let mut invalid = set_radius(&base, "6");
    invalid["edits"][0] = json!({ "op": "set", "file": FILE, "element": "pump", "attribute": "data-iron-tag", "value": "pump_9.running" });
    assert_eq!(code(&send(&site, None, &invalid).await), refused(422, "invalid_edit"));
    let deep = format!("{}{}", "<g>".repeat(5000), "</g>".repeat(5000));
    let mut nested = set_radius(&base, "6");
    nested["edits"][0] = json!({ "op": "add", "file": FILE, "parent": [], "index": 0, "fragment": deep });
    let too_deep = send(&site, None, &nested).await;
    assert_eq!(code(&too_deep), refused(422, "invalid_edit"));
    assert_eq!(too_deep.json()["diagnostics"][0]["code"], "IRON-E116", "{}", too_deep.body);
    for file in ["config/tags/plant.yaml", "config/mimics/../tags/plant.yaml", "config/mimics/../../../etc/x.svg"] {
        let outside = json!({ "file": file, "base": null, "edits": [{ "op": "add", "file": file, "page": [10, 10] }] });
        assert_eq!(code(&send(&site, None, &outside).await), refused(422, "invalid_edit"), "{file}");
        let in_edit = json!({ "file": FILE, "base": base, "edits": [{ "op": "add", "file": file, "page": [10, 10] }] });
        assert_eq!(code(&send(&site, None, &in_edit).await), refused(400, "bad_body"), "{file}");
    }
    assert_eq!(site.read(FILE), MIMIC);
    assert_eq!(site.read("config/tags/plant.yaml"), TAGS);
    assert!(!site.root.join("etc").exists());
    site.write("config/tags/plant.yaml", "pump_1:\n  running: { type: bool }\n");
    let while_broken = send(&site, None, &set_radius(&base, "6")).await;
    assert_eq!(code(&while_broken), refused(422, "invalid_edit"), "an edit validates the whole project");
    assert_eq!(while_broken.json()["diagnostics"][0]["location"]["file"], "config/tags/plant.yaml", "{}", while_broken.body);
    assert_eq!(site.read(FILE), MIMIC);
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_026_cfg_019_a_mimic_is_created_from_an_absent_base_only_once() {
    let site = dev("create");
    let create = json!({ "file": "config/mimics/overview.svg", "base": null, "edits": [{ "op": "add", "file": "config/mimics/overview.svg", "page": [640, 320] }] });
    let answer = send(&site, None, &create).await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    let text = site.read("config/mimics/overview.svg");
    assert_eq!(text, "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 640 320\">\n  <title>overview</title>\n</svg>\n");
    assert_eq!(answer.json()["hash"], json!(file_hash(&text)));
    assert_eq!(code(&send(&site, None, &create).await), refused(409, "stale_file"));
    assert_eq!(site.read("config/mimics/overview.svg"), text);
}

#[tokio::test(flavor = "multi_thread")]
async fn req_api_026_a_request_changes_one_file_with_one_to_256_edits() {
    let site = dev("shape");
    let base = json!(file_hash(MIMIC));
    let one = set_radius(&base, "6")["edits"][0].clone();
    let other = json!({ "op": "add", "file": "config/mimics/other.svg", "page": [10, 10] });
    let shapes = [
        json!({ "file": FILE, "base": base, "edits": [one.clone(), other] }),
        json!({ "file": FILE, "base": base, "edits": [] }),
        json!({ "file": FILE, "base": base, "edits": vec![one.clone(); 257] }),
        json!({ "file": FILE, "edits": [one.clone()] }),
        json!({ "bases": { FILE: base }, "edits": [one.clone()] }),
    ];
    for shape in &shapes {
        assert_eq!(code(&send(&site, None, shape).await), refused(400, "bad_body"), "{shape}");
    }
    let most = send(&site, None, &json!({ "file": FILE, "base": base, "dry_run": true, "edits": vec![one; 256] })).await;
    assert_eq!(most.status, 200, "{}", most.body);
    assert_eq!(site.read(FILE), MIMIC);
    assert!(!site.project().join("config/mimics/other.svg").exists());
}

#[cfg(unix)]
fn keep_mode(site: &Site) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(site.project().join(FILE), std::fs::Permissions::from_mode(0o640)).unwrap();
}

#[cfg(unix)]
fn kept_mode(site: &Site) {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(site.project().join(FILE)).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o640, "the edited file keeps its permission bits");
}

#[cfg(not(unix))]
fn keep_mode(_: &Site) {}

#[cfg(not(unix))]
fn kept_mode(_: &Site) {}
