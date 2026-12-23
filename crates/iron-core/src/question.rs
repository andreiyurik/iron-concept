use crate::equipment::{self, Change, Kind};
use iron_config::diag::plural;
use iron_config::visible::{one_line, visible};
use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::Path;

const LONGEST_GAP: usize = 20;
const NAMES: usize = 10;
const UNCHANGED: char = ' ';

pub(crate) fn question(about: &str, changes: &[Change], root: &Path) -> String {
    let said = format!("{}{}", visible(about), visible(&equipment::text(changes)));
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    format!(
        "{}\n{} can move equipment: {}\nin {}\n",
        said.split('\n').map(gaps).collect::<Vec<_>>().join("\n"),
        plural(changes.len(), "change"),
        names(changes),
        gaps(&one_line(&root.display().to_string()))
    )
}

fn names(changes: &[Change]) -> String {
    let unique = |acts: bool| -> BTreeSet<&str> {
        changes.iter().filter(|change| acts_by_itself(change.kind) == acts).map(|change| change.name.as_str()).collect()
    };
    let (first, mut others) = (unique(true), unique(false));
    others.retain(|name| !first.contains(name));
    let room = NAMES.saturating_sub(first.len());
    let mut shown: Vec<String> = first.iter().chain(others.iter().take(room)).map(|name| gaps(&one_line(name))).collect();
    if others.len() > room {
        shown.push(format!("and {} more", others.len() - room));
    }
    shown.join(", ")
}

fn acts_by_itself(kind: Kind) -> bool {
    match kind {
        Kind::Command | Kind::Program | Kind::Package => true,
        Kind::Tag | Kind::Connection | Kind::Button | Kind::Dashboard => false,
    }
}

fn gaps(line: &str) -> String {
    let (mark, text) = line.split_at(usize::from(line.starts_with(UNCHANGED)));
    let mut out = mark.to_string();
    let mut gap = String::new();
    for c in text.chars() {
        if c.is_whitespace() {
            gap.push(c);
            continue;
        }
        push_gap(&mut out, &mut gap);
        out.push(c);
    }
    push_gap(&mut out, &mut gap);
    out
}

fn push_gap(out: &mut String, gap: &mut String) {
    let width = gap.chars().count();
    if width > LONGEST_GAP {
        let kind = if gap.trim_matches(' ').is_empty() { "spaces" } else { "whitespace characters" };
        let _ = write!(out, "[{width} {kind}]");
    } else {
        out.push_str(gap);
    }
    gap.clear();
}
