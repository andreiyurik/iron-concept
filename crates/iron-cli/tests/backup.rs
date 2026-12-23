#![cfg(unix)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use iron_testkit::dir::TempDir;
use iron_testkit::store::{single_i64, texts};

const KILLS: u32 = 24;

fn iron(args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_iron"));
    command.args(args).env_remove("IRON_DATA_DIR").env_remove("IRON_BUFFER_PATH");
    command
}

fn run(args: &[&str]) -> (i32, String, String) {
    let out = iron(args).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

struct Running(Child);

impl Running {
    fn start(project: &Path, data: &Path) -> Running {
        let history = data.join("historian.db");
        let made = || history.exists() && single_i64(&history, "SELECT count(*) FROM sqlite_master WHERE name = 'samples'") == 1;
        let stored = || if made() { single_i64(&history, "SELECT count(*) FROM samples") } else { 0 };
        let before = stored();
        let child = iron(&["server", "--sim", "--project", text(project), "--listen", "127.0.0.1:0", "--data-dir", text(data)])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let until = Instant::now() + Duration::from_secs(60);
        while stored() < before + 3 {
            assert!(Instant::now() < until, "the site stores samples");
            std::thread::sleep(Duration::from_millis(100));
        }
        Running(child)
    }

    fn stop(mut self) {
        assert!(Command::new("kill").args(["-TERM", &self.0.id().to_string()]).status().unwrap().success());
        assert!(self.0.wait().unwrap().success());
    }
}

fn killed_after(args: &[&str], delay: Duration) -> bool {
    let mut child = iron(args).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    std::thread::sleep(delay);
    child.kill().unwrap();
    child.wait().unwrap().success()
}

fn longest_kill(began: Instant) -> Duration {
    began.elapsed().mul_f64(1.2)
}

fn aside(root: &Path) -> Vec<PathBuf> {
    let names = std::fs::read_dir(root).unwrap().map(|e| e.unwrap().path());
    names.filter(|path| path.file_name().unwrap().to_string_lossy().contains(".before-restore-")).collect()
}

fn site(root: &TempDir) -> (PathBuf, PathBuf) {
    let project = root.join("farm");
    assert_eq!(run(&["new", text(&project), "--template", "greenhouse"]).0, 0);
    (project, root.join("my data"))
}

#[test]
fn req_ops_020_a_backup_killed_at_any_moment_never_leaves_a_file_under_the_final_name_that_is_not_whole() {
    let root = TempDir::new("cli backup kill");
    let (project, data) = site(&root);
    let running = Running::start(&project, &data);
    let file = root.join("farm.tar");
    let args = ["backup", text(&file), "--data-dir", text(&data), "--overwrite"];
    let began = Instant::now();
    let (code, out, err) = run(&args);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("✅ farm is saved in") && out.contains("to get the site back: iron restore "), "{out}");
    let longest = longest_kill(began);
    std::fs::remove_file(&file).unwrap();
    let mut whole = 0;
    for n in 0..KILLS {
        killed_after(&args, longest * n / KILLS);
        if file.exists() {
            whole += 1;
            let fresh = root.join("fresh");
            let (code, out, err) = run(&["restore", text(&file), "--data-dir", text(&fresh)]);
            assert_eq!(code, 0, "kill {n}: {out}{err}");
            std::fs::remove_dir_all(&fresh).unwrap();
            std::fs::remove_file(&file).unwrap();
        }
    }
    assert!(whole < KILLS, "some kills came before the end");
    assert_eq!(run(&args).0, 0, "what a killed backup left does not stop the next");
    assert!(!root.names().iter().any(|name| name.contains("unfinished")), "{:?}", root.names());
    running.stop();
}

#[test]
fn req_ops_021_a_restore_killed_at_any_moment_leaves_the_old_data_or_the_new_and_loses_neither() {
    let root = TempDir::new("cli restore kill");
    let (project, data) = site(&root);
    Running::start(&project, &data).stop();
    let file = root.join("farm.tar");
    assert_eq!(run(&["backup", text(&file), "--data-dir", text(&data)]).0, 0);
    let samples = |dir: &Path| -> BTreeSet<String> {
        texts(&dir.join("historian.db"), "SELECT tag_id || ' ' || ts FROM samples").into_iter().collect()
    };
    let saved = samples(&data);
    Running::start(&project, &data).stop();
    let old = samples(&data);
    assert!(old.len() > saved.len());
    let args = ["restore", text(&file), "--data-dir", text(&data)];
    let trial = root.join("trial");
    let began = Instant::now();
    assert_eq!(run(&["restore", text(&file), "--data-dir", text(&trial)]).0, 0);
    let longest = longest_kill(began);
    let (mut kept_old, mut took_new) = (0, 0);
    for n in 0..KILLS {
        killed_after(&args, longest * n / KILLS);
        let live = samples(&data);
        let leftover = root.join("my data.restoring");
        if live == saved {
            took_new += 1;
            let kept: Vec<PathBuf> = aside(root.path()).into_iter().chain(leftover.exists().then(|| leftover.clone())).collect();
            assert_eq!(kept.iter().filter(|dir| dir.join("historian.db").exists() && samples(dir) == old).count(), 1, "kill {n}: {kept:?}");
            std::fs::remove_dir_all(&data).unwrap();
            let original = kept.into_iter().find(|dir| dir.join("historian.db").exists() && samples(dir) == old).unwrap();
            std::fs::rename(original, &data).unwrap();
        } else {
            kept_old += 1;
            assert_eq!(live, old, "kill {n}: neither the old data nor the new");
        }
        for name in ["historian.db", "alarms.db", "commands.db", "auth.db", "buffer.db"] {
            assert!(data.join(name).is_file(), "kill {n}: {name}");
        }
        for finished in aside(root.path()) {
            std::fs::remove_dir_all(finished).unwrap();
        }
    }
    assert!(kept_old > 0, "{kept_old} kept the old data, {took_new} took the new");
    let (code, out, err) = run(&args);
    assert_eq!(code, 0, "what a killed restore left does not stop the next: {out}{err}");
    assert_eq!(samples(&data), saved);
    Running::start(&project, &data).stop();
}

#[test]
fn req_cli_038_backup_and_restore_say_how_they_are_used() {
    for (args, usage) in [(["backup"], "iron backup FILE"), (["restore"], "iron restore FILE")] {
        let (code, _, err) = run(&args);
        assert_eq!(code, 2);
        assert!(err.contains(usage), "{err}");
    }
}
