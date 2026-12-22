use super::MANIFEST;
use crate::plc::{decode, is_part_of_a_program, is_source, names_of};
use iron_config::mimic::is_mimic_file;
use iron_config::schema::{in_package, is_yaml, FileKind, Kind, SCENARIOS_DIR};
use iron_config::visible::{first_invisible, first_invisible_in};
use iron_config::yaml::{self, line_col};
use iron_config::Files;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::Write;

pub const MAX_FILES: usize = 100;
pub const MAX_BYTES: u64 = 256 * 1024;
const MAX_PATH: usize = 200;
const TEXTS: [&str; 2] = [MANIFEST, "README.md"];
const LICENCES: [&str; 4] = ["LICENSE", "LICENSE.md", "LICENSE.txt", "NOTICE"];
const TREES: [&str; 3] = ["config", "plc", "test"];

#[must_use]
pub fn takes(inner: &str) -> bool {
    let bench = |kind: Kind| matches!(kind, Kind::Types | Kind::Tags | Kind::Commands | Kind::Connections | Kind::Dashboards);
    let yaml = || inner.starts_with(SCENARIOS_DIR) || FileKind::of(inner).is_some_and(|kind| bench(kind.kind));
    in_package(inner).is_none()
        && (TEXTS.contains(&inner)
            || is_licence(inner)
            || is_source(inner)
            || names_of(inner).is_some()
            || is_mimic_file(inner)
            || (is_yaml(inner) && yaml()))
}

#[must_use]
pub fn is_licence(inner: &str) -> bool {
    LICENCES.contains(&inner)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    File(u64),
    Link,
    Repository,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub file: String,
    pub message: String,
}

fn refusal(file: &str, message: impl Into<String>) -> Refusal {
    Refusal { file: file.to_string(), message: message.into() }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Selected {
    pub files: Vec<String>,
    pub left_out: Vec<String>,
}

pub fn may_hold_content(inner: &str) -> bool {
    TREES.contains(&inner.split('/').next().unwrap_or_default())
}

pub fn select(entries: &[(String, Entry)]) -> Result<Selected, Vec<Refusal>> {
    let mut selected = Selected::default();
    let mut refused = Vec::new();
    let mut bytes = 0;
    let mut by_lowercase: BTreeMap<String, &str> = BTreeMap::new();
    for (path, entry) in entries {
        if !takes(path) && (matches!(entry, Entry::File(_)) || !may_hold_content(path)) {
            selected.left_out.push(path.clone());
            continue;
        }
        match entry {
            Entry::File(size) => bytes += size,
            Entry::Link => refused.push(refusal(path, "a symbolic link is not installed")),
            Entry::Repository => refused.push(refusal(path, "a submodule is not installed")),
            Entry::Other => refused.push(refusal(path, "only regular files are installed")),
        }
        if !is_plain(path) {
            refused.push(refusal(path, "a file's name takes letters, digits, '_', '-', and '.', and starts with no '.' or '-'"));
        }
        if let Some(other) = by_lowercase.insert(path.to_ascii_lowercase(), path) {
            refused.push(refusal(path, format!("differs from {other} only in case")));
        }
        selected.files.push(path.clone());
    }
    if selected.files.len() > MAX_FILES || bytes > MAX_BYTES {
        let message = format!(
            "{} files, {} KiB; a package takes at most {MAX_FILES} files and {} KiB",
            selected.files.len(),
            bytes.div_ceil(1024),
            MAX_BYTES / 1024
        );
        refused.push(refusal(MANIFEST, message));
    }
    if refused.is_empty() {
        Ok(selected)
    } else {
        Err(refused)
    }
}

fn is_plain(path: &str) -> bool {
    let segment = |part: &str| {
        part.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
            && part.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
    };
    path.len() <= MAX_PATH && path.split('/').all(segment)
}

pub fn texts(raw: Vec<(String, Vec<u8>)>) -> Result<Files, Vec<Refusal>> {
    let mut files = Files::new();
    let mut refused = Vec::new();
    for (path, bytes) in raw {
        match std::str::from_utf8(&bytes) {
            Err(_) => refused.push(refusal(&path, "is not UTF-8 text")),
            Ok(text) => {
                let text = if is_part_of_a_program(&path) { decode(&bytes) } else { text.to_string() };
                refused.extend(first_invisible(&text).map(|found| hidden(&path, &text, found)));
                files.insert(path, text);
            }
        }
    }
    if refused.is_empty() {
        Ok(files)
    } else {
        Err(refused)
    }
}

fn hidden(path: &str, text: &str, (at, c): (usize, char)) -> Refusal {
    let line = line_col(text, at).0;
    refusal(path, format!("line {line} holds the invisible character U+{:04X}; a reader would not see what it does", c as u32))
}

pub fn hidden_by_escapes(files: &Files) -> Vec<Refusal> {
    let yaml = files.iter().filter(|(path, _)| is_yaml(path));
    yaml.filter_map(|(path, text)| Some(hidden(path, text, first_invisible_in(&yaml::parse(text).0?)?))).collect()
}

#[must_use]
pub fn hash(contents: &Files) -> String {
    let mut digest = Sha256::new();
    for (path, text) in contents {
        let text = text.replace("\r\n", "\n");
        digest.update(format!("{path}\n{}\n", text.len()));
        digest.update(text);
    }
    digest.finalize().iter().fold("sha256:".to_string(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}
