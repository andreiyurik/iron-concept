use crate::yaml::{Kind, Node};
use std::fmt::Write;

const VARIATION: char = '\u{fe0f}';

fn is_invisible(c: char, before: Option<char>, after: Option<char>) -> bool {
    match c {
        '\n' | '\t' => false,
        '\r' => after != Some('\n'),
        VARIATION => !before.is_some_and(|c| matches!(c, '\u{2000}'..='\u{2bff}' | '\u{1f000}'..='\u{1faff}') && !is_blank(c)),
        _ => c.is_control() || is_blank(c),
    }
}

fn is_blank(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}'
        | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}'
        | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}'
        | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

fn invisible(text: &str) -> impl Iterator<Item = (usize, char)> + '_ {
    let mut before = None;
    let mut rest = text.char_indices().peekable();
    std::iter::from_fn(move || loop {
        let (at, c) = rest.next()?;
        let hidden = is_invisible(c, before, rest.peek().map(|(_, c)| *c));
        before = Some(c);
        if hidden {
            return Some((at, c));
        }
    })
}

#[must_use]
pub fn first_invisible(text: &str) -> Option<(usize, char)> {
    invisible(text).next()
}

#[must_use]
pub fn first_invisible_in(node: &Node) -> Option<(usize, char)> {
    match &node.kind {
        Kind::Scalar { text, .. } => first_invisible(text).map(|(_, c)| (node.span.start, c)),
        Kind::Seq(items) => items.iter().find_map(first_invisible_in),
        Kind::Map(entries) => entries
            .iter()
            .find_map(|e| first_invisible(&e.key).map(|(_, c)| (e.key_span.start, c)).or_else(|| first_invisible_in(&e.value))),
    }
}

#[must_use]
pub fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for (at, c) in invisible(text) {
        out.push_str(&text[done..at]);
        let _ = if c == '\r' { out.write_str("\\r") } else { write!(out, "{}", c.escape_unicode()) };
        done = at + c.len_utf8();
    }
    out.push_str(&text[done..]);
    out
}

#[must_use]
pub fn one_line(text: &str) -> String {
    visible(text).replace("\r\n", "\\r\\n").replace('\n', "\\n")
}

pub fn make_visible(value: &mut serde_json::Value) {
    use serde_json::Value as Json;
    match value {
        Json::String(text) if first_invisible(text).is_some() => *text = visible(text),
        Json::Array(items) => items.iter_mut().for_each(make_visible),
        Json::Object(entries) => {
            if entries.keys().any(|key| first_invisible(key).is_some()) {
                *entries = std::mem::take(entries).into_iter().map(|(key, entry)| (visible(&key), entry)).collect();
            }
            entries.values_mut().for_each(make_visible);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::{one_line, visible};

    #[test]
    fn req_agt_025_only_what_a_reader_cannot_see_is_escaped() {
        for plain in ["", "a\tb\r\nc\n", "⚠️ 21.5 °C — насос é", "❤️ 🏭️"] {
            assert_eq!(visible(plain), plain);
        }
        assert_eq!(one_line("a\r\nb\nc\u{1b}\td"), "a\\r\\nb\\nc\\u{1b}\td");
        assert_eq!(visible("a\rb\r"), "a\\rb\\r");
        assert_eq!(visible("\u{1b}[2J\u{202e}\u{e0049}"), "\\u{1b}[2J\\u{202e}\\u{e0049}");
        assert_eq!(visible("a\u{fe0f}\u{fe01}\u{3164}\u{2800}\u{85}"), "a\\u{fe0f}\\u{fe01}\\u{3164}\\u{2800}\\u{85}");
    }
}
