use crate::package::{takes, MANIFEST};
use crate::plc::{decode, is_part_of_a_program, PLC_DIR};
use iron_config::mimic::is_mimic_file;
use iron_config::schema::{in_package, is_yaml, CONFIG_DIR, PACKAGES_DIR};
use iron_config::Files;
use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;

const HEAD: &str = "HEAD";
const REPOSITORY_FROM_THE_ENVIRONMENT: [&str; 5] = ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Range {
    pub from: Option<String>,
    pub to: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewRepository {
    Started,
    AlreadyInside,
    NotStarted(String),
}

#[must_use]
pub fn start(root: &Path) -> NewRepository {
    let around = |args: &[&str]| run(from_the_directory_alone(root), args);
    if around(&["rev-parse", "--git-dir"]).is_ok() {
        return NewRepository::AlreadyInside;
    }
    around(&["init", "--quiet"]).map_or_else(NewRepository::NotStarted, |_| NewRepository::Started)
}

pub fn parse(root: &Path, range: Option<&str>) -> Result<Range, String> {
    if git(root, &["rev-parse", "--git-dir"]).is_err() {
        git(root, &["--version"])?;
        return Err("review compares versions kept in Git, and this directory is not in a repository: run `git init`, then commit".into());
    }
    let Some(range) = range else {
        let from = resolve(root, HEAD).ok();
        return Ok(Range { from, to: None });
    };
    let or_head = |rev: &str| resolve(root, if rev.is_empty() { HEAD } else { rev });
    if let Some((from, to)) = range.split_once("...") {
        let (from, to) = (or_head(from)?, or_head(to)?);
        let base = git(root, &["merge-base", &from, &to])?;
        return Ok(Range { from: Some(String::from_utf8_lossy(&base).trim().to_string()), to: Some(to) });
    }
    match range.split_once("..") {
        Some((from, to)) => Ok(Range { from: Some(or_head(from)?), to: Some(or_head(to)?) }),
        None => Ok(Range { from: Some(resolve(root, range)?), to: None }),
    }
}

pub fn files(root: &Path, commit: &str) -> Result<Files, String> {
    let listed = git(root, &["ls-tree", "-r", "-z", "--name-only", commit, "--", CONFIG_DIR, PLC_DIR, PACKAGES_DIR, MANIFEST])?;
    let mut files = Files::new();
    for name in listed.split(|b| *b == 0).filter(|n| !n.is_empty()) {
        let name = std::str::from_utf8(name).map_err(|_| format!("{commit}: a file name under {CONFIG_DIR} or {PLC_DIR} is not UTF-8"))?;
        let inner = in_package(name).map_or(name, |(_, inner)| inner);
        if !(is_yaml(name) || is_mimic_file(name) || is_part_of_a_program(inner) || inner != name) {
            continue;
        }
        let text = git(root, &["cat-file", "blob", &format!("{commit}:./{name}")])?;
        let text = if is_part_of_a_program(inner) {
            decode(&text)
        } else if inner != name && !takes(inner) {
            String::from_utf8_lossy(&text).into_owned()
        } else {
            String::from_utf8(text).map_err(|_| format!("{name} at {commit} is not UTF-8"))?
        };
        files.insert(name.to_string(), text);
    }
    Ok(files)
}

fn resolve(root: &Path, revision: &str) -> Result<String, String> {
    let wanted = format!("{revision}^{{commit}}");
    let found = git(root, &["rev-parse", "--verify", "--quiet", "--end-of-options", &wanted])
        .map_err(|e| format!("'{revision}' names no commit here ({e}); give a commit, FROM..TO, or nothing for the uncommitted changes"))?;
    Ok(String::from_utf8_lossy(&found).trim().to_string())
}

fn command(root: &Path) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(root);
    command
}

fn from_the_directory_alone(root: &Path) -> Command {
    let mut command = command(root);
    for name in REPOSITORY_FROM_THE_ENVIRONMENT {
        command.env_remove(name);
    }
    command
}

fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    run(command(root), args)
}

fn run(mut command: Command, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = command.args(args).output().map_err(|e| match e.kind() {
        ErrorKind::NotFound => "git is not installed".to_string(),
        _ => format!("cannot run git: {e}"),
    })?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        let why = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(format!("git {}: {}", args[0], if why.is_empty() { "failed".into() } else { why }))
    }
}
