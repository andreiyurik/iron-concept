use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use iron_testkit::dir::TempDir;

fn iron(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_iron")).args(args).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

fn blank(root: &std::path::Path) -> String {
    let project = root.join("site");
    let (code, out, err) = iron(&["new", project.to_str().unwrap()]);
    assert_eq!(code, 0, "{out}{err}");
    project.to_string_lossy().into_owned()
}

#[cfg(unix)]
fn start(command: &mut Command) -> (Child, mpsc::Receiver<String>) {
    let mut child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = stdout.read_line(&mut line);
        let _ = tx.send(line);
        let mut rest = String::new();
        let _ = stdout.read_to_string(&mut rest);
        let _ = tx.send(rest);
    });
    (child, rx)
}

#[cfg(unix)]
#[test]
fn req_dep_005_sigterm_stops_the_server_cleanly_with_status_zero() {
    let root = TempDir::new("cli-server-sigterm");
    let project = blank(root.path());
    let data = root.join("data");
    let (mut child, rx) = start(Command::new(env!("CARGO_BIN_EXE_iron")).args([
        "server",
        "--role",
        "all",
        "--project",
        &project,
        "--listen",
        "127.0.0.1:0",
        "--data-dir",
        data.to_str().unwrap(),
    ]));
    let ready = rx.recv_timeout(Duration::from_secs(30)).expect("the server reports it is serving");
    assert!(ready.contains("serving http://127.0.0.1:"), "{ready}");
    std::thread::sleep(Duration::from_millis(1500));
    let killed = Command::new("kill").args(["-TERM", &child.id().to_string()]).status().unwrap();
    assert!(killed.success());
    let status = child.wait().unwrap();
    let rest = rx.recv_timeout(Duration::from_secs(10)).unwrap_or_default();
    let mut err = String::new();
    let _ = child.stderr.take().unwrap().read_to_string(&mut err);
    assert_eq!(status.code(), Some(0), "{rest}{err}");
    assert!(rest.contains("stopped cleanly"), "{rest}");
    assert!(data.join("historian.db").is_file());
    assert!(!data.join("historian.db-wal").exists(), "the historian was closed");
    assert!(!data.join("alarms.db-wal").exists(), "the alarm journal was closed");
}

#[cfg(unix)]
#[test]
fn req_dep_004_a_site_starts_again_on_its_data_without_a_temporary_directory() {
    use std::os::unix::fs::DirBuilderExt;
    let root = TempDir::new("cli-server-no-tmp");
    let project = blank(root.path());
    let data = root.join("data");
    std::fs::DirBuilder::new().mode(0o700).create(&data).unwrap();
    let (mut child, rx) = start(
        Command::new(env!("CARGO_BIN_EXE_iron"))
            .args(["server", "--project", &project, "--listen", "127.0.0.1:0", "--data-dir", data.to_str().unwrap()])
            .env("TMPDIR", root.join("missing")),
    );
    let first = rx.recv_timeout(Duration::from_secs(30)).unwrap_or_default();
    child.kill().unwrap();
    let refusal = child.wait_with_output().unwrap().stderr;
    assert!(first.contains("serving http://127.0.0.1:"), "{first}{}", String::from_utf8_lossy(&refusal));
}

#[test]
fn req_cli_006_the_server_refuses_with_status_two() {
    let root = TempDir::new("cli-server-refuse");
    let project = blank(root.path());
    let data = root.join("data");
    let data = data.to_str().unwrap();
    for (args, expect) in [
        (vec!["--listen", "127.0.0.1:4000", "--tls-cert", "c.pem", "--tls-key", "k.pem"], "off loopback"),
        (vec!["--listen", "0.0.0.0:4000", "--tls-cert", "c.pem"], "together"),
        (vec!["--listen", "localhost:4000"], "IP address"),
        (vec!["--role", "edge"], "NATS"),
        (vec!["--role", "nonsense"], "unknown role"),
        (vec!["--set", "site.temperature=sine:0:1:1s"], "--sim"),
        (vec!["--sim", "--set", "site.temperature=step:true:false:1s"], "type"),
    ] {
        let mut all = vec!["server", "--project", &project, "--data-dir", data];
        all.extend(args.iter());
        let (code, out, err) = iron(&all);
        assert_eq!(code, 2, "{args:?}: {out}{err}");
        assert!(err.contains(expect), "{args:?}: {err}");
        assert!(!std::path::Path::new(data).exists(), "{args:?}: nothing started");
    }
}

#[test]
fn an_invalid_project_exits_one_and_starts_nothing() {
    let root = TempDir::new("cli-server-invalid");
    std::fs::create_dir_all(root.join("p/config/tags")).unwrap();
    std::fs::write(root.join("p/config/tags/a.yaml"), "a:\n  t:\n    type: float64\n").unwrap();
    let data = root.join("data");
    let (code, out, err) =
        iron(&["server", "--project", root.join("p").to_str().unwrap(), "--listen", "127.0.0.1:0", "--data-dir", data.to_str().unwrap()]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(err.contains("nothing started"), "{err}");
    assert!(!data.exists());
}

#[cfg(unix)]
#[test]
fn req_cli_007_dev_keeps_everything_under_dot_iron_and_reads_neither_iron_data_dir_nor_iron_buffer_path() {
    let root = TempDir::new("cli-server-dev-env");
    let project = blank(root.path());
    let elsewhere = root.join("production");
    let mut child = Command::new(env!("CARGO_BIN_EXE_iron"))
        .args(["dev", "--project", &project, "--port", "0"])
        .env("IRON_DATA_DIR", elsewhere.join("data"))
        .env("IRON_BUFFER_PATH", elsewhere.join("buffer.db"))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut ready = String::new();
    let _ = stdout.read_line(&mut ready);
    let killed = Command::new("kill").args(["-INT", &child.id().to_string()]).status().unwrap();
    assert!(killed.success());
    let status = child.wait().unwrap();
    let mut err = String::new();
    let _ = child.stderr.take().unwrap().read_to_string(&mut err);
    assert!(ready.contains("serving http://127.0.0.1:"), "{ready}{err}");
    assert_eq!(status.code(), Some(0), "{err}");
    let dot_iron = PathBuf::from(&project).join(".iron");
    for file in ["historian.db", "alarms.db", "buffer.db", ".gitignore"] {
        assert!(dot_iron.join(file).is_file(), "{file} is under .iron/");
    }
    assert!(!elsewhere.exists(), "nothing was written where the environment pointed");
}

#[test]
fn req_cli_010_dev_refuses_scenario_and_plant_with_a_hint_and_starts_nothing() {
    let root = TempDir::new("cli-server-dev-refused");
    let project = blank(root.path());
    let data = root.join("data");
    for (flags, says) in [(vec!["--scenario", "morning_startup"], "iron test --sim"), (vec!["--plant"], "not implemented")] {
        let mut args = vec!["dev", "--project", &project, "--port", "0", "--data-dir", data.to_str().unwrap()];
        args.extend(flags.iter().copied());
        let (code, out, err) = iron(&args);
        assert_eq!(code, 2, "{flags:?}: {out}{err}");
        assert!(err.contains("not implemented") && err.contains(says), "{flags:?}: {err}");
        assert!(!data.exists(), "{flags:?}: nothing was started");
    }
    let (code, out, _) = iron(&["dev", "--help"]);
    assert_eq!(code, 0);
    assert!(out.contains("--set TAG=GENERATOR") && out.contains("simulate:"), "{out}");
    let (code, _, err) = iron(&["dev", "--project", &project, "--port", "1", "--listen", "127.0.0.1:2"]);
    assert_eq!(code, 2);
    assert!(err.contains("not both"), "{err}");
}
