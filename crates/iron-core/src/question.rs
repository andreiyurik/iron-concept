use crate::equipment::{self, Change, Kind};
use iron_config::diag::plural;
use iron_config::visible::{one_line, visible};
use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::Path;

const LONGEST_GAP: usize = 20;
const NAMES: usize = 10;
const LINES_A_TERMINAL_KEEPS: usize = 200;
const UNCHANGED: char = ' ';

pub(crate) fn question(about: &str, changes: &[Change], root: &Path, has_dry_run: bool) -> String {
    let said = format!("{}{}", visible(about), visible(&equipment::text(changes)));
    let above = said.split('\n').map(gaps).collect::<Vec<_>>().join("\n");
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    format!(
        "{above}\n{}{} can move equipment: {}\nin {}\n",
        how_long(above.lines().count(), has_dry_run),
        plural(changes.len(), "change"),
        names(changes),
        gaps(&one_line(&root.display().to_string()))
    )
}

fn how_long(lines: usize, has_dry_run: bool) -> String {
    if lines <= LINES_A_TERMINAL_KEEPS {
        return String::new();
    }
    let paged = if has_dry_run { "; the same command with --dry-run shows this text, to read page by page" } else { "" };
    format!("⚠️  {lines} lines stand above this question, more than a terminal may keep{paged}\n")
}

fn names(changes: &[Change]) -> String {
    let unique = |always: bool| -> BTreeSet<&str> {
        changes.iter().filter(|change| always_named(change.kind) == always).map(|change| change.name.as_str()).collect()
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

fn always_named(kind: Kind) -> bool {
    match kind {
        Kind::Command | Kind::Connection | Kind::Program | Kind::Package => true,
        Kind::Tag | Kind::Button | Kind::Dashboard => false,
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

#[cfg(test)]
mod tests {
    use super::question;
    use std::path::Path;

    #[test]
    fn req_agt_042_only_more_than_200_lines_are_counted_and_a_dry_run_is_named_where_there_is_one() {
        let asked = |lines: usize, has_dry_run| question(&"+\n".repeat(lines), &[], Path::new("."), has_dry_run);
        assert!(!asked(200, true).contains("stand above"));
        assert!(asked(201, true).contains("201 lines stand above this question") && asked(201, true).contains("--dry-run"));
        assert!(asked(201, false).contains("201 lines stand above this question") && !asked(201, false).contains("--dry-run"));
    }
}
