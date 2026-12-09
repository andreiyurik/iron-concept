#![cfg(unix)]

use std::io::{BufRead, BufReader, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn scratch(what: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("iron-cli-log-{what}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn iron(args: &[&str], env: &[(&str, &str)]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_iron")).args(args).env_remove("IRON_LOG").envs(env.iter().copied()).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

fn blank(root: &std::path::Path) -> String {
    let project = root.join("site");
    let (code, out, err) = iron(&["new", project.to_str().unwrap()], &[]);
    assert_eq!(code, 0, "{out}{err}");
    project.to_string_lossy().into_owned()
}

enum Stderr {
    Pipe,
    Journal,
}

fn run_and_stop(args: &[&str], stderr: Stderr) -> String {
    let (reader, writer) = std::io::pipe().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_iron"));
    command.args(args).env_remove("IRON_LOG").env_remove("JOURNAL_STREAM").stdout(Stdio::piped());
    if let Stderr::Journal = stderr {
        let meta = std::fs::metadata(format!("/proc/self/fd/{}", writer.as_raw_fd()))
            .or_else(|_| std::fs::metadata(format!("/dev/fd/{}", writer.as_raw_fd())))
            .unwrap();
        command.env("JOURNAL_STREAM", format!("{}:{}", meta.dev(), meta.ino()));
    }
    let mut child = command.stderr(Stdio::from(writer)).spawn().unwrap();
    drop(command);
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut ready = String::new();
    let _ = stdout.read_line(&mut ready);
    assert!(ready.contains("serving http://127.0.0.1:"), "{ready}");
    std::thread::sleep(Duration::from_millis(300));
    assert!(child.try_wait().unwrap().is_none(), "the process runs until it is told to stop");
    assert!(Command::new("kill").args(["-TERM", &child.id().to_string()]).status().unwrap().success());
    assert_eq!(child.wait().unwrap().code(), Some(0));
    let mut err = String::new();
    BufReader::new(reader).read_to_string(&mut err).unwrap();
    err
}

#[test]
fn req_dep_013_under_journald_every_line_carries_its_syslog_priority_and_elsewhere_none() {
    let root = scratch("journal");
    let project = blank(&root);
    let data = root.join("data");
    let args = ["server", "--project", &project, "--listen", "127.0.0.1:0", "--data-dir", data.to_str().unwrap()];
    let journal = run_and_stop(&args, Stderr::Journal);
    assert!(!journal.contains('\u{1b}'), "{journal}");
    assert!(journal.lines().all(|l| l.starts_with("<6>info ") || l.starts_with("<4>warn ")), "{journal}");
    assert!(journal.contains("<6>info runtime: site started site=site version="), "{journal}");
    assert!(journal.contains("<6>info runtime: shutdown requested signal=SIGTERM"), "{journal}");
    assert!(journal.contains("<6>info runtime: site stopped; stores closed"), "{journal}");
    let plain = run_and_stop(&args, Stderr::Pipe);
    assert!(
        plain.contains("\ninfo runtime: site started site=site version=") || plain.starts_with("info runtime: site started"),
        "{plain}"
    );
    assert!(plain.lines().all(|l| !l.starts_with('<')), "{plain}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn req_dep_014_the_level_comes_from_log_else_iron_log_else_the_commands_default() {
    let root = scratch("level");
    let project = blank(&root);
    let data = root.join("data");
    let data = data.to_str().unwrap();
    let (code, _, err) = iron(&["server", "--project", &project, "--data-dir", data, "--log", "loud"], &[]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("--log loud: write one of off, error, warn, info, debug, trace"), "{err}");
    let (code, _, err) = iron(&["dev", "--project", &project, "--port", "0"], &[("IRON_LOG", "chatty")]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("IRON_LOG=chatty: write one of"), "{err}");
    assert!(!std::path::Path::new(data).exists(), "nothing started");
    let quiet =
        run_and_stop(&["server", "--project", &project, "--listen", "127.0.0.1:0", "--data-dir", data, "--log", "warn"], Stderr::Pipe);
    assert!(!quiet.contains("info "), "{quiet}");
    let dev = run_and_stop(&["dev", "--project", &project, "--port", "0"], Stderr::Pipe);
    assert!(!dev.contains("info "), "iron dev narrates on stdout and logs from warn: {dev}");
    let chatty = run_and_stop(&["dev", "--project", &project, "--port", "0", "--log", "debug"], Stderr::Pipe);
    assert!(chatty.contains("debug runtime: process log installed level=debug"), "{chatty}");
    assert!(chatty.contains("info runtime: site started"), "{chatty}");
    let _ = std::fs::remove_dir_all(&root);
}
