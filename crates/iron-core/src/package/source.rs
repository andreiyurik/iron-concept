use super::content::{may_hold_content, select, takes, texts, Entry, Refusal, MAX_BYTES};
use super::fetch::{self, Limits};
use iron_config::Files;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

const FORMS: &str = "write https://HOST/REPOSITORY, ssh://git@HOST/REPOSITORY, git@HOST:REPOSITORY, file:///REPOSITORY, or a directory";
const MAX_LISTED: usize = 10_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Remote(String),
    LocalRepository(String),
    Directory(String),
}

pub struct Fetched {
    pub contents: Files,
    pub left_out: Vec<String>,
    pub commit: Option<String>,
}

pub enum Failure {
    Refused(Vec<Refusal>),
    Unreachable(String),
}

impl From<Vec<Refusal>> for Failure {
    fn from(refused: Vec<Refusal>) -> Failure {
        Failure::Refused(refused)
    }
}

impl From<String> for Failure {
    fn from(why: String) -> Failure {
        Failure::Unreachable(why)
    }
}

impl Source {
    pub fn parse(text: &str) -> Result<Source, String> {
        let shown = text.rsplit_once('@').filter(|_| text.contains("://")).map_or(text.to_string(), |(_, rest)| format!("…@{rest}"));
        let wrong = |why: &str| Err(format!("source '{}': {why}; {FORMS}", shown.escape_debug()));
        if text.is_empty() || text.starts_with('-') || text.chars().any(char::is_control) {
            return wrong("not a source");
        }
        if text.contains("::") {
            return wrong("a Git remote helper runs a program of its choice, so none is used");
        }
        let Some((scheme, rest)) = text.split_once("://") else {
            return match text.split_once(':') {
                Some((login, path)) if login.contains('@') => {
                    if is_login(login) && is_repository_path(path) {
                        Ok(Source::Remote(text.to_string()))
                    } else {
                        wrong("not a repository")
                    }
                }
                _ => Ok(Source::Directory(text.to_string())),
            };
        };
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        match scheme {
            "file" if authority.is_empty() && !path.is_empty() => Ok(Source::LocalRepository(text.to_string())),
            "https" if authority.contains('@') => {
                wrong("a password or token does not belong in the address, which goes into Git; let a Git credential helper give it")
            }
            "https" if is_host(authority) && is_repository_path(path) => Ok(Source::Remote(text.to_string())),
            "ssh" if (is_login(authority) || is_host(authority)) && is_repository_path(path) => Ok(Source::Remote(text.to_string())),
            "http" | "git" => wrong("the connection is not protected, so anyone on the way can change the package"),
            _ => wrong("not a repository"),
        }
    }

    pub fn fetch(&self, at: Option<&str>, directory: impl FnOnce(&str) -> Result<PathBuf, String>) -> Result<Fetched, Failure> {
        match self {
            Source::Remote(url) => fetch::repository(url, "https:ssh", at, Limits::default()),
            Source::LocalRepository(url) => fetch::repository(url, "file", at, Limits::default()),
            Source::Directory(_) if at.is_some() => {
                Err("--at names a version in a Git repository; a directory is taken as it is (a local repository is file:///PATH)"
                    .to_string()
                    .into())
            }
            Source::Directory(path) => read_directory(&directory(path)?),
        }
    }
}

fn is_host(text: &str) -> bool {
    let (host, port) = text.split_once(':').unwrap_or((text, "0"));
    host.starts_with(|c: char| c.is_ascii_alphanumeric())
        && host.chars().all(|c| c.is_ascii_alphanumeric() || ".-".contains(c))
        && port.parse::<u16>().is_ok()
}

fn is_login(text: &str) -> bool {
    text.split_once('@').is_some_and(|(user, host)| {
        user.starts_with(|c: char| c.is_ascii_alphanumeric())
            && user.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
            && is_host(host)
    })
}

fn is_repository_path(path: &str) -> bool {
    !path.is_empty() && !path.starts_with('-') && path.chars().all(|c| c.is_ascii_alphanumeric() || "._-/~+".contains(c))
}

fn read_directory(root: &Path) -> Result<Fetched, Failure> {
    if !root.is_dir() {
        return Err(format!("{} is not a directory", root.display()).into());
    }
    let mut entries = Vec::new();
    walk(root, "", &mut entries)?;
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let selected = select(&entries)?;
    let read = |inner: &String| -> Result<(String, Vec<u8>), String> {
        let path = root.join(inner);
        let mut bytes = Vec::new();
        let file = std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok((inner.clone(), bytes))
    };
    let raw = selected.files.iter().map(read).collect::<Result<Vec<_>, _>>()?;
    Ok(Fetched { contents: texts(raw)?, left_out: selected.left_out, commit: None })
}

fn walk(dir: &Path, prefix: &str, entries: &mut Vec<(String, Entry)>) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("{}: {e}", dir.display());
    for entry in std::fs::read_dir(dir).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let inner = format!("{prefix}{}", entry.file_name().to_string_lossy());
        let kind = entry.file_type().map_err(failed)?;
        if kind.is_dir() && may_hold_content(&inner) {
            walk(&entry.path(), &format!("{inner}/"), entries)?;
        } else if kind.is_dir() {
            entries.extend((inner != ".git").then(|| (format!("{inner}/"), Entry::File(0))));
        } else {
            let entry = match kind {
                _ if kind.is_symlink() => Entry::Link,
                _ if kind.is_file() => Entry::File(if takes(&inner) { entry.metadata().map_err(failed)?.len() } else { 0 }),
                _ => Entry::Other,
            };
            entries.push((inner, entry));
        }
        if entries.len() > MAX_LISTED {
            return Err(format!("{} holds more than {MAX_LISTED} files; it is not a package", dir.display()));
        }
    }
    Ok(())
}

pub fn from_project(root: &Path, directory: &Path) -> Result<String, String> {
    let real = |path: &Path| path.canonicalize().map_err(|e| format!("{}: {e}", path.display()));
    let root = real(if root.as_os_str().is_empty() { Path::new(".") } else { root })?;
    let directory = real(directory)?;
    let (from, to): (Vec<Component>, Vec<Component>) = (root.components().collect(), directory.components().collect());
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let up = std::iter::repeat_n("..".to_string(), from.len() - common);
    let down = to[common..].iter().map(|part| part.as_os_str().to_string_lossy().into_owned());
    let path: Vec<String> = up.chain(down).collect();
    if path.is_empty() {
        return Err("a project cannot be installed into itself".into());
    }
    Ok(path.join("/"))
}
