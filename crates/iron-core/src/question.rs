use crate::equipment::{self, Change, FieldChange};
use iron_config::diag::plural;
use iron_config::visible::{one_line, visible};
use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::Path;

const LONGEST_GAP: usize = 40;
const LONGEST_LINE: usize = 400;
const LONGEST_VALUE: usize = 200;
const SHOWN_BEFORE_A_DIFFERENCE: usize = 60;
const BLANK_LINES: usize = 3;
const NAMES: usize = 10;
const CUT_MARKS: [&str; 4] = [" characters before]", " characters after]", " spaces]", " blank lines]"];
const DIFF_MARKS: [char; 3] = ['+', '-', ' '];

pub(crate) fn question(about: &str, changes: &[Change], root: &Path, shown_whole_by: Option<&str>) -> String {
    let about = visible(about);
    let brief: Vec<Change> = changes.iter().map(with_short_values).collect();
    let mut out = format!("{}{}", lines(&about), visible(&equipment::text(&brief)));
    if CUT_MARKS.iter().any(|mark| out.contains(mark)) {
        let whole = shown_whole_by.map(|option| format!("; {option} shows them whole")).unwrap_or_default();
        let _ = writeln!(out, "⚠️  long texts are shortened above{whole}");
    }
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let _ = writeln!(
        out,
        "\n{} can move equipment: {}\nin {}",
        plural(changes.len(), "change"),
        names(changes),
        window(&one_line(&root.display().to_string()), 0, LONGEST_LINE)
    );
    out
}

fn names(changes: &[Change]) -> String {
    let unique: BTreeSet<&str> = changes.iter().map(|change| change.name.as_str()).collect();
    let mut shown: Vec<String> = unique.iter().take(NAMES).map(|name| short_value(name, 0)).collect();
    if unique.len() > NAMES {
        shown.push(format!("and {} more", unique.len() - NAMES));
    }
    shown.join(", ")
}

fn lines(text: &str) -> String {
    let mut out = String::new();
    let mut blank = Vec::new();
    for line in text.lines() {
        if line.strip_prefix(DIFF_MARKS).unwrap_or(line).trim().is_empty() {
            blank.push(line);
            continue;
        }
        push_blank(&mut out, &mut blank);
        let _ = writeln!(out, "{}", window(&gaps(line), 0, LONGEST_LINE));
    }
    push_blank(&mut out, &mut blank);
    out
}

fn push_blank(out: &mut String, blank: &mut Vec<&str>) {
    if blank.len() > BLANK_LINES {
        let _ = writeln!(out, "[{} blank lines]", blank.len());
    } else {
        blank.iter().for_each(|line| _ = writeln!(out, "{}", gaps(line)));
    }
    blank.clear();
}

fn with_short_values(change: &Change) -> Change {
    let fields = change.fields.iter().map(|field| {
        let side = |value: &Option<String>| value.as_deref().map(|text| gaps(&one_line(text)));
        let (before, after) = (side(&field.before), side(&field.after));
        let at = match (&before, &after) {
            (Some(before), Some(after)) => before.chars().zip(after.chars()).take_while(|(a, b)| a == b).count(),
            _ => 0,
        };
        let same_end = match (&before, &after) {
            (Some(before), Some(after)) => before.chars().rev().zip(after.chars().rev()).take_while(|(a, b)| a == b).count(),
            _ => usize::MAX,
        };
        let cut = |value: Option<String>| {
            value.map(|text| {
                let shown_to = at.saturating_sub(SHOWN_BEFORE_A_DIFFERENCE) + LONGEST_VALUE;
                let more = text.chars().count().saturating_sub(same_end) > shown_to;
                window(&text, at, LONGEST_VALUE) + if more { "[more of it changed]" } else { "" }
            })
        };
        FieldChange { field: field.field.clone(), before: cut(before), after: cut(after) }
    });
    Change { fields: fields.collect(), ..change.clone() }
}

fn short_value(text: &str, difference: usize) -> String {
    window(&gaps(&one_line(text)), difference, LONGEST_VALUE)
}

fn gaps(text: &str) -> String {
    let mut out = String::new();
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
        let _ = write!(out, "[{width} spaces]");
    } else {
        out.push_str(gap);
    }
    gap.clear();
}

fn window(text: &str, difference: usize, longest: usize) -> String {
    let length = text.chars().count();
    if length <= longest {
        return text.to_string();
    }
    let start = difference.saturating_sub(SHOWN_BEFORE_A_DIFFERENCE).min(length - longest);
    let shown: String = text.chars().skip(start).take(longest).collect();
    let left = length - longest - start;
    let before = if start > 0 { format!("[{start} characters before]") } else { String::new() };
    let after = if left > 0 { format!("[{left} characters after]") } else { String::new() };
    format!("{before}{shown}{after}")
}
