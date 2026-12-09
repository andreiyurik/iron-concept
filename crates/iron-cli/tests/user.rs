use std::io::Write;
use std::process::{Command, Stdio};

use iron_testkit::dir::TempDir;

fn iron_user(args: &[&str], data: &str, stdin: &str) -> (i32, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_iron"))
        .arg("user")
        .args(args)
        .args(["--data-dir", data])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

#[test]
fn req_sec_008_users_are_changed_on_the_host_by_iron_user_and_never_over_mcp() {
    let root = TempDir::new("cli-user");
    let data = root.join("data");
    let data = data.to_str().unwrap();
    let ok = |args: &[&str], stdin: &str, expect: &str| {
        let (code, out, err) = iron_user(args, data, stdin);
        assert_eq!(code, 0, "{args:?}: {out}{err}");
        assert!(out.contains(expect), "{args:?}: {out}");
    };
    let refused = |args: &[&str], stdin: &str, expect: &str| {
        let (code, out, err) = iron_user(args, data, stdin);
        assert_eq!(code, 2, "{args:?}: {out}{err}");
        assert!(err.contains(expect), "{args:?}: {err}");
    };
    ok(&["list"], "", "iron user add NAME --role admin");
    ok(&["add", "anna", "--role", "admin", "--password-stdin"], "tractor-silo-47\n", "added anna as admin");
    refused(&["add", "anna", "--role", "admin", "--password-stdin"], "tractor-silo-47\n", "exists already");
    refused(&["add", "bo", "--role", "viewer", "--password-stdin"], "password\n", "most common");
    refused(&["add", "bo", "--password-stdin"], "tractor-silo-47\n", "--role");
    refused(&["add", "Bo", "--role", "viewer", "--password-stdin"], "tractor-silo-47\n", "not a user name");
    refused(&["add", "bo", "--role", "viewer"], "", "--password-stdin");
    ok(&["add", "bo", "--role", "viewer", "--password-stdin"], "barn-door-hinge\n", "added bo as viewer");
    ok(&["role", "bo", "operator"], "", "bo is now operator");
    ok(&["passwd", "bo", "--password-stdin"], "silo-ladder-rung\n", "every session of bo has ended");
    ok(&["list"], "", "anna\tadmin\nbo\toperator");
    ok(&["remove", "bo"], "", "removed bo");
    refused(&["remove", "bo"], "", "no user 'bo'");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&root.join("data")), 0o700);
        assert_eq!(mode(&root.join("data").join("auth.db")), 0o600);
    }
    assert!(iron_core::ops::find("user").is_none(), "iron user is no MCP tool: credentials never pass through an agent");
}

#[cfg(unix)]
#[test]
fn req_sec_010_iron_dev_off_loopback_names_the_iron_user_command_for_its_own_data_directory() {
    use std::io::{BufRead, BufReader};
    let root = TempDir::new("cli-user-dev");
    let project = root.join("site");
    let created = Command::new(env!("CARGO_BIN_EXE_iron")).arg("new").arg(&project).output().unwrap();
    assert!(created.status.success(), "{}", String::from_utf8_lossy(&created.stderr));
    let mut child = Command::new(env!("CARGO_BIN_EXE_iron"))
        .args(["dev", "--project", project.to_str().unwrap(), "--listen", "0.0.0.0:0"])
        .env_remove("IRON_DATA_DIR")
        .env_remove("IRON_LOG")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let stderr = BufReader::new(child.stderr.take().unwrap());
    let (found, warning) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = found.send(stderr.lines().map_while(Result::ok).find(|l| l.contains("no user can log in yet")));
    });
    let warning = warning.recv_timeout(std::time::Duration::from_secs(60)).ok().flatten();
    let _ = child.kill();
    let _ = child.wait();
    let data = project.join(iron_runtime::dev::DEV_DIR);
    let expected = format!("`iron user add NAME --role admin --data-dir {}`", data.display());
    assert!(warning.as_deref().is_some_and(|w| w.contains(&expected)), "{warning:?}");
}
