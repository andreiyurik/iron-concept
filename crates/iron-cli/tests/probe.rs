use iron_domain::decode::ByteOrder;
use iron_domain::probe::READ_FUNCTIONS;
use iron_domain::source::Table;
use iron_domain::TagType;
use iron_testkit::dir::TempDir;
use iron_testkit::modbus::{device, encode, listen, requests, writes, Shared};
use iron_testkit::terminal::{number_shown, person_answers, without_a_terminal};
use serde_json::Value as Json;
use std::net::SocketAddr;
use std::path::Path;
use std::process::Command;
use tokio::runtime::Runtime;

const READING: f64 = 23.5;
const TAG_FILE: &str = "config/tags/a.yaml";
const TAG_YAML: &str = "a:\n  t:\n    # the panel display shows this value\n    source: modbus://dev/holding/0x0004\n    type: float32\n    unit: \"°C\"\n    range: [0, 100]\n";

struct Served {
    _runtime: Runtime,
    device: Shared,
    address: SocketAddr,
}

fn served() -> Served {
    let dev = device();
    {
        let mut d = dev.lock().unwrap();
        d.holding[4..6].copy_from_slice(&encode(TagType::Float32, ByteOrder::Cdab, READING));
        d.coils[3] = true;
        d.exceptions.push((Table::Holding, 9));
    }
    let runtime = Runtime::new().unwrap();
    let address = runtime.block_on(listen(dev.clone()));
    Served { _runtime: runtime, device: dev, address }
}

fn iron(cwd: &Path, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_iron")).current_dir(cwd).args(args).output().unwrap();
    (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

fn read_only(device: &Shared) {
    let sent: Vec<u8> = requests(device).iter().map(|(function, _, _)| *function).collect();
    assert!(!sent.is_empty());
    assert!(sent.iter().all(|f| READ_FUNCTIONS.contains(f)), "{sent:?}");
    assert!(writes(device).is_empty());
}

fn project(port: u16) -> TempDir {
    let dir = TempDir::new("cli-probe");
    std::fs::create_dir_all(dir.join("config/tags")).unwrap();
    std::fs::write(dir.join("config/connections.yaml"), format!("dev:\n  host: 127.0.0.1\n  port: {port}\n  order: ABCD\n")).unwrap();
    std::fs::write(dir.join(TAG_FILE), TAG_YAML).unwrap();
    dir
}

fn tag_file(dir: &TempDir) -> String {
    std::fs::read_to_string(dir.join(TAG_FILE)).unwrap()
}

#[test]
fn req_fld_001_req_fld_003_a_probe_sends_read_function_codes_only_and_says_what_it_reads_first() {
    let s = served();
    let host = s.address.to_string();
    let dir = TempDir::new("cli-probe-literal");
    let args = [
        "probe",
        &host,
        "--holding",
        "0-15",
        "--input",
        "0-3",
        "--coil",
        "0-7",
        "--discrete",
        "0-7",
        "--at",
        "holding/4",
        "--expect",
        "23.5",
        "--json",
    ];
    let (code, out, err) = iron(dir.path(), &args);
    assert_eq!(code, 0, "{out}{err}");
    read_only(&s.device);
    assert!(err.contains(&format!("reading from a live device at {host}, unit 1")), "{err}");
    let doc: Json = serde_json::from_str(&out).unwrap();
    assert_eq!(doc["status"], "ok");
    assert_eq!(doc["ranges"][0]["cells"][9]["exception"], 2);
    assert_eq!(doc["ranges"][2]["cells"][3]["value"], true);
    assert_eq!(doc["pair"]["best"]["order"], "CDAB");
    assert_eq!(doc["pair"]["snippet"], "source: modbus://127.0.0.1/holding/4?order=CDAB\ntype: float32\n");
    assert_eq!(doc["requests"], requests(&s.device).len());
}

#[test]
fn req_fld_003_the_notice_comes_even_when_the_device_cannot_be_reached() {
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let dir = TempDir::new("cli-probe-closed");
    let (code, out, err) = iron(dir.path(), &["probe", &closed.to_string()]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(err.contains(&format!("reading from a live device at {closed}")), "{err}");
    assert!(out.contains("❌ stopped: cannot connect"), "{out}");
    assert!(out.contains("hint:"), "{out}");
}

#[test]
fn req_fld_005_write_sets_the_found_order_on_a_configured_tag_and_only_once() {
    let s = served();
    let dir = project(s.address.port());
    let (code, out, err) = iron(dir.path(), &["probe", "dev", "--expect", "a.t=23.5", "--write"]);
    assert_eq!(code, 0, "{out}{err}");
    let written = tag_file(&dir);
    assert_eq!(written, TAG_YAML.replace("holding/0x0004", "holding/0x0004?order=CDAB"));
    let (code, out, _) = iron(dir.path(), &["validate"]);
    assert_eq!(code, 0, "{out}");
    let (code, out, _) = iron(dir.path(), &["probe", "dev", "--expect", "a.t=23.5", "--write"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("already reads 23.5 with order CDAB; nothing written"), "{out}");
    assert_eq!(tag_file(&dir), written);
    read_only(&s.device);
}

#[test]
fn req_agt_040_a_byte_order_a_rule_depends_on_is_written_only_when_a_person_accepts_it() {
    let s = served();
    let dir = project(s.address.port());
    std::fs::create_dir_all(dir.join("config/commands")).unwrap();
    let rule = "a:\n  drain:\n    target: modbus://dev/coil/1\n    type: bool\n    protection: \"overflow pipe\"\n    rules:\n      full: { when: \"a.t > 90\", until: \"a.t < 80\", value: true, release: false }\n";
    std::fs::write(dir.join("config/commands/a.yaml"), rule).unwrap();
    let mut probe = Command::new(env!("CARGO_BIN_EXE_iron"));
    probe.current_dir(dir.path()).args(["probe", "dev", "--expect", "a.t=23.5", "--write"]);
    assert_eq!((without_a_terminal(&probe).status.code(), tag_file(&dir).as_str()), (Some(1), TAG_YAML));
    assert!(!person_answers(&probe, |_| "no".into()).output.status.success());
    assert_eq!(tag_file(&dir), TAG_YAML);
    let left = without_a_terminal(Command::new(probe.get_program()).current_dir(dir.path()).args(probe.get_args()).arg("--json"));
    let left: Json = serde_json::from_slice(&left.stdout).unwrap();
    assert!(left["status"] == "needs_person" && left["diff"].as_str().unwrap().contains("order=CDAB"), "{left:#}");
    let accepted = person_answers(&probe, number_shown);
    assert!(accepted.output.status.success() && accepted.screen.contains("order=CDAB"), "{}", accepted.screen);
    assert!(accepted.screen.contains("✅ match"), "the readings come first: {}", accepted.screen);
    let after = String::from_utf8(accepted.output.stdout).unwrap();
    assert!(after.contains("source is now") && !after.contains("✅ match"), "{after}");
    assert!(tag_file(&dir).contains("order=CDAB"));
    read_only(&s.device);
}

#[test]
fn req_fld_004_req_fld_005_without_a_match_nothing_is_suggested_or_written() {
    let s = served();
    let dir = project(s.address.port());
    let before = tag_file(&dir);
    let (code, out, _) = iron(dir.path(), &["probe", "dev", "--expect", "a.t=99", "--write", "--json"]);
    assert_eq!(code, 1, "{out}");
    let doc: Json = serde_json::from_str(&out).unwrap();
    assert_eq!(doc["status"], "no_match");
    assert_eq!(doc["pair"]["snippet"], Json::Null);
    assert_eq!(doc["written"], serde_json::json!([]));
    assert_eq!(tag_file(&dir), before);
}

#[test]
fn req_fld_005_write_without_a_configured_tag_is_refused_before_anything_is_sent() {
    let s = served();
    let dir = project(s.address.port());
    let (code, _, err) = iron(dir.path(), &["probe", "dev", "--at", "holding/4", "--expect", "23.5", "--write"]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("--write needs --expect TAG=VALUE"), "{err}");
    assert!(requests(&s.device).is_empty());
}

#[test]
fn help_names_every_argument_and_connects_to_nothing() {
    let dir = TempDir::new("cli-probe-help");
    let (code, out, err) = iron(dir.path(), &["probe", "--help"]);
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    for argument in ["HOST[:PORT]", "--unit-id N", "--holding A-B", "--at TABLE/ADDRESS", "--expect [TAG=]VALUE", "--write", "--json"] {
        assert!(out.contains(argument), "{argument}: {out}");
    }
    assert!(out.contains("read function codes 1-4 only"), "{out}");
}
