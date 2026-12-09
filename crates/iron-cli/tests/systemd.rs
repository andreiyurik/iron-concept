#![cfg(target_os = "linux")]

use std::os::unix::net::UnixDatagram;
use std::process::{Command, Stdio};
use std::time::Duration;

use iron_testkit::dir::TempDir;

fn next(socket: &UnixDatagram) -> String {
    let mut buffer = [0_u8; 512];
    let n = socket.recv(&mut buffer).expect("a notification within the timeout");
    String::from_utf8_lossy(&buffer[..n]).into_owned()
}

#[test]
fn req_dep_021_iron_server_reports_ready_with_its_config_pings_the_watchdog_and_reports_stopping() {
    let root = TempDir::new("cli-systemd");
    let project = root.join("greenhouse");
    let made = Command::new(env!("CARGO_BIN_EXE_iron")).args(["new", project.to_str().unwrap()]).output().unwrap();
    assert!(made.status.success(), "{made:?}");
    let socket_path = root.join("notify");
    let socket = UnixDatagram::bind(&socket_path).unwrap();
    socket.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let data = root.join("data");
    let mut child = Command::new(env!("CARGO_BIN_EXE_iron"))
        .args(["server", "--sim", "--listen", "127.0.0.1:0", "--project", project.to_str().unwrap(), "--data-dir", data.to_str().unwrap()])
        .env("NOTIFY_SOCKET", &socket_path)
        .env("WATCHDOG_USEC", "200000")
        .env_remove("WATCHDOG_PID")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let ready = next(&socket);
    let status = ready.strip_prefix("READY=1\nSTATUS=site greenhouse version ").unwrap_or_else(|| panic!("{ready:?}"));
    let (_, after_config) = status.split_once(" config ").unwrap_or_else(|| panic!("{status:?}"));
    let (hash, listening) = after_config.split_once(' ').unwrap();
    assert_eq!(hash.len(), 8, "{status:?}");
    assert!(hash.chars().all(|c| c.is_ascii_hexdigit()), "{status:?}");
    assert!(listening.starts_with("listening on 127.0.0.1:"), "{status:?}");
    assert_eq!(next(&socket), "WATCHDOG=1");
    assert_eq!(next(&socket), "WATCHDOG=1");
    assert!(Command::new("kill").args(["-TERM", &child.id().to_string()]).status().unwrap().success());
    let mut after = next(&socket);
    while after == "WATCHDOG=1" {
        after = next(&socket);
    }
    assert_eq!(after, "STOPPING=1");
    assert_eq!(child.wait().unwrap().code(), Some(0));
}
