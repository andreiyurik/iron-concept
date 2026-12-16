use iron_config::diag::{self, Rule};
use iron_config::mimic::{document, Address, Element, MimicName, SVG_NAMESPACE};
use iron_config::yaml::Span;

use super::splice;

#[derive(Debug, Clone, PartialEq)]
pub enum MimicEdit {
    SetAttribute { element: Address, name: String, value: String },
    SetText { element: Address, text: String },
    RemoveAttribute { element: Address, name: String },
    RemoveElement { element: Address },
    AddElement { parent: Address, index: usize, fragment: String, exact: Option<Exact> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exact {
    pub skip: usize,
    pub before: String,
    pub after: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Page {
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub rule: &'static Rule,
    pub span: Span,
    pub path: String,
    pub message: String,
    pub hint: &'static str,
}

const ADDRESS_HINT: &str = "Nothing was written. Read the file again and name an element that exists, by its id or its position.";
const MARKUP_HINT: &str = "Nothing was written. Fix the markup in a text editor; `iron validate` shows where.";
const READ_BACK_HINT: &str =
    "Nothing was written. Check the value's whitespace and the fragment's markup; an attribute value keeps no line break or tab.";
const CHARACTER_HINT: &str = "Nothing was written. Remove the control character; a line break or tab belongs only in a text.";
const DEPTH_HINT: &str = "Nothing was written. Flatten the groups: a mimic nests at most 64 elements deep.";
const EXACT_HINT: &str =
    "Nothing was written. Read the file again: skip counts Unicode characters after the preceding child and must land between comments, references, and text, never inside one.";
const CREATE_HINT: &str = "Nothing was written. Open the existing mimic or choose another name; a page is a positive width and height.";

fn refused(rule: &'static Rule, span: Span, path: impl Into<String>, message: impl Into<String>, hint: &'static str) -> Refused {
    Refused { rule, span, path: path.into(), message: message.into(), hint }
}

fn inexact(path: &Address, message: impl Into<String>) -> Refused {
    refused(&diag::MIMIC_EXACT, Span::default(), path.to_string(), message, EXACT_HINT)
}

fn not_applicable(path: &Address, message: impl Into<String>) -> Refused {
    refused(&diag::MIMIC_EDIT, Span::default(), path.to_string(), message, ADDRESS_HINT)
}

impl MimicEdit {
    fn element(&self) -> &Address {
        match self {
            MimicEdit::SetAttribute { element, .. }
            | MimicEdit::SetText { element, .. }
            | MimicEdit::RemoveAttribute { element, .. }
            | MimicEdit::RemoveElement { element } => element,
            MimicEdit::AddElement { parent, .. } => parent,
        }
    }

    fn written(&self) -> &str {
        match self {
            MimicEdit::SetAttribute { value, .. } => value,
            MimicEdit::SetText { text, .. } => text,
            MimicEdit::AddElement { fragment, .. } => fragment,
            MimicEdit::RemoveAttribute { .. } | MimicEdit::RemoveElement { .. } => "",
        }
    }
}

#[must_use]
pub fn missing(mimic: &MimicName) -> Refused {
    let message = format!("{} does not exist; create it with an add that gives a page", mimic.file());
    refused(&diag::MIMIC_EDIT, Span::default(), "", message, ADDRESS_HINT)
}

pub fn edit_text(src: &str, change: &MimicEdit) -> Result<String, Refused> {
    let target = change.element();
    if let Some(c) = change.written().chars().find(|c| !is_xml_char(*c)) {
        let message = format!("U+{:04X} is not a character XML 1.0 allows, so no browser could read the file", u32::from(c));
        return Err(refused(&diag::MIMIC_CHARACTER, Span::default(), target.to_string(), message, CHARACTER_HINT));
    }
    let root = document(src).map_err(|m| {
        refused(&diag::MIMIC_EDIT, Span { start: m.at, end: m.at }, "", format!("the file cannot be edited: {}", m.message), MARKUP_HINT)
    })?;
    let (position, element) = root.locate(target).map_err(|message| not_applicable(target, message))?;
    let text = splice_change(src, element, &position, target, change)?;
    let after = document(&text).map_err(|m| {
        let rule = if m.rule == diag::MIMIC_DEPTH { &diag::MIMIC_DEPTH } else { &diag::MIMIC_READ_BACK };
        refused(rule, element.open, target.to_string(), format!("the edited file would not read back: {}", m.message), READ_BACK_HINT)
    })?;
    if reads_back(&root, element, &position, &after, change) {
        Ok(text)
    } else {
        let message = "the edited file would not read back as the edit wrote it";
        Err(refused(&diag::MIMIC_READ_BACK, element.open, target.to_string(), message, READ_BACK_HINT))
    }
}

pub fn create(src: Option<&str>, mimic: &MimicName, page: Page) -> Result<String, Refused> {
    if src.is_some() {
        return Err(refused(&diag::MIMIC_CREATE, Span::default(), "", format!("{} already exists", mimic.file()), CREATE_HINT));
    }
    let positive = |n: f64| n.is_finite() && n > 0.0;
    if !(positive(page.width) && positive(page.height)) {
        let message = format!("a page of {} by {} has no area", page.width, page.height);
        return Err(refused(&diag::MIMIC_CREATE, Span::default(), "", message, CREATE_HINT));
    }
    Ok(format!(
        "<svg xmlns=\"{SVG_NAMESPACE}\" viewBox=\"0 0 {} {}\">\n  <title>{}</title>\n</svg>\n",
        page.width,
        page.height,
        mimic.as_str()
    ))
}

fn is_xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..)
}

fn holds_only_xml_chars(element: &Element) -> bool {
    element.attributes.iter().all(|a| a.value.chars().all(is_xml_char))
        && element.text.as_deref().unwrap_or_default().chars().all(is_xml_char)
        && element.children.iter().all(holds_only_xml_chars)
}

fn splice_change(src: &str, element: &Element, position: &[usize], target: &Address, change: &MimicEdit) -> Result<String, Refused> {
    match change {
        MimicEdit::SetAttribute { name, value, .. } => {
            if !is_attribute_name(name) {
                return Err(not_applicable(target, format!("'{name}' cannot be an attribute name")));
            }
            Ok(match element.attribute(name) {
                Some(existing) => splice(src, existing.value_span, &escape_attribute(value, existing.quote)),
                None => {
                    let at = element.attributes.last().map_or(element.open.start + 1 + element.name.len(), |a| a.span.end);
                    splice(src, Span { start: at, end: at }, &format!(" {name}=\"{}\"", escape_attribute(value, '"')))
                }
            })
        }
        MimicEdit::SetText { text, .. } => {
            if !matches!(element.name.as_str(), "text" | "tspan") {
                return Err(not_applicable(target, format!("<{}> has no text to set; only <text> and <tspan> do", element.name)));
            }
            if element.text.is_none() {
                let message = format!("<{}> holds elements or other markup; set the text of the <tspan> inside it", element.name);
                return Err(not_applicable(target, message));
            }
            let escaped = escape_text(text);
            match element.content {
                Some(content) => Ok(splice(src, content, &escaped)),
                None => open_up(src, element, target, &escaped),
            }
        }
        MimicEdit::RemoveAttribute { name, .. } => {
            let attribute =
                element.attribute(name).ok_or_else(|| not_applicable(target, format!("<{}> has no attribute {name}", element.name)))?;
            let start = src[..attribute.span.start].trim_end().len();
            Ok(splice(src, Span { start, end: attribute.span.end }, ""))
        }
        MimicEdit::RemoveElement { .. } if position.is_empty() => Err(not_applicable(target, "the root <svg> cannot be removed")),
        MimicEdit::RemoveElement { .. } => Ok(splice(src, own_line(src, element.span), "")),
        MimicEdit::AddElement { index, fragment, exact: None, .. } => add(src, element, target, *index, fragment),
        MimicEdit::AddElement { index, fragment, exact: Some(exact), .. } => {
            fragment_of(target, fragment)?;
            add_exactly(src, element, target, *index, fragment, exact)
        }
    }
}

fn add(src: &str, parent: &Element, target: &Address, index: usize, fragment: &str) -> Result<String, Refused> {
    let count = parent.children.len();
    if index > count {
        return Err(not_applicable(
            target,
            format!("<{}> has {count} child elements, so a new one goes at 0 to {count}, not {index}", parent.name),
        ));
    }
    fragment_of(target, fragment)?;
    let insert = |at: usize, text: String| splice(src, Span { start: at, end: at }, &text);
    Ok(match (parent.children.get(index), parent.children.last(), parent.content) {
        (Some(next), _, _) => match indentation(src, next.span.start) {
            Some((nl, indent)) => insert(next.span.start, format!("{fragment}{nl}{indent}")),
            None => insert(next.span.start, fragment.to_string()),
        },
        (None, Some(previous), _) => match indentation(src, previous.span.start) {
            Some((nl, indent)) => insert(previous.span.end, format!("{nl}{indent}{fragment}")),
            None => insert(previous.span.end, fragment.to_string()),
        },
        (None, None, Some(content)) => insert(content.end, fragment.to_string()),
        (None, None, None) => open_up(src, parent, target, fragment)?,
    })
}

fn fragment_of(target: &Address, fragment: &str) -> Result<Element, Refused> {
    let piece = document(fragment).map_err(|m| match m.rule == diag::MIMIC_DEPTH {
        true => refused(&diag::MIMIC_DEPTH, Span::default(), target.to_string(), format!("the fragment's {}", m.message), DEPTH_HINT),
        false => not_applicable(target, format!("the fragment is not one element: {}", m.message)),
    })?;
    if !holds_only_xml_chars(&piece) {
        let message = "the fragment refers to a character XML 1.0 does not allow";
        return Err(refused(&diag::MIMIC_CHARACTER, Span::default(), target.to_string(), message, CHARACTER_HINT));
    }
    if piece.span != (Span { start: 0, end: fragment.len() }) {
        return Err(not_applicable(target, "the fragment must be exactly one element, with nothing before or after it"));
    }
    Ok(piece)
}

fn add_exactly(src: &str, parent: &Element, target: &Address, index: usize, fragment: &str, exact: &Exact) -> Result<String, Refused> {
    let count = parent.children.len();
    if index > count {
        return Err(not_applicable(
            target,
            format!("<{}> has {count} child elements, so a new one goes at 0 to {count}, not {index}", parent.name),
        ));
    }
    let blank = |text: &str| text.chars().all(|c| matches!(c, ' ' | '\t' | '\r' | '\n'));
    if !blank(&exact.before) || !blank(&exact.after) {
        return Err(inexact(target, "exact before and after hold only spaces, tabs, and line breaks"));
    }
    let content =
        parent.content.ok_or_else(|| inexact(target, format!("<{}/> has no content to place a fragment in exactly", parent.name)))?;
    let start = if index == 0 { content.start } else { parent.children[index - 1].span.end };
    let end = parent.children.get(index).map_or(content.end, |next| next.span.start);
    let gap = &src[start..end];
    let at = gap.char_indices().map(|(i, _)| i).chain([gap.len()]).nth(exact.skip).ok_or_else(|| {
        inexact(target, format!("skip {} reaches past the next element: only {} characters lie before it", exact.skip, gap.chars().count()))
    })?;
    if !lands_between_constructs(gap, at) {
        return Err(inexact(target, "skip lands inside a comment, a CDATA section, a reference, or markup"));
    }
    let at = start + at;
    Ok(splice(src, Span { start: at, end: at }, &format!("{}{fragment}{}", exact.before, exact.after)))
}

fn lands_between_constructs(gap: &str, at: usize) -> bool {
    let mut i = 0;
    while i < at {
        let rest = &gap[i..];
        let close = if rest.starts_with("<!--") {
            "-->"
        } else if rest.starts_with("<![CDATA[") {
            "]]>"
        } else if rest.starts_with("<?") {
            "?>"
        } else if rest.starts_with('<') {
            ">"
        } else if rest.starts_with('&') {
            ";"
        } else {
            i += rest.chars().next().map_or(1, char::len_utf8);
            continue;
        };
        match rest[1..].find(close) {
            Some(end) => i += 1 + end + close.len(),
            None => return false,
        }
    }
    i == at
}

fn open_up(src: &str, element: &Element, target: &Address, inner: &str) -> Result<String, Refused> {
    let slash = element.open.end.saturating_sub(2);
    if src.get(slash..element.open.end) != Some("/>") {
        return Err(not_applicable(target, format!("<{}> does not end in />", element.name)));
    }
    Ok(splice(src, Span { start: slash, end: element.open.end }, &format!(">{inner}</{}>", element.name)))
}

fn reads_back(before: &Element, element: &Element, position: &[usize], after: &Element, change: &MimicEdit) -> bool {
    let edited = after.at(position);
    let same_count = after.count() == before.count();
    match change {
        MimicEdit::SetAttribute { name, value, .. } => {
            same_count && edited.and_then(|e| e.attribute(name)).is_some_and(|a| a.value == *value)
        }
        MimicEdit::SetText { text, .. } => same_count && edited.is_some_and(|e| e.text.as_deref() == Some(text.as_str())),
        MimicEdit::RemoveAttribute { name, .. } => {
            same_count && edited.is_some_and(|e| e.attribute(name).is_none() && e.attributes.len() + 1 == element.attributes.len())
        }
        MimicEdit::RemoveElement { .. } => {
            let parent = position.split_last().and_then(|(_, up)| Some((before.at(up)?, after.at(up)?)));
            after.count() + element.count() == before.count() && parent.is_some_and(|(was, is)| is.children.len() + 1 == was.children.len())
        }
        MimicEdit::AddElement { index, fragment, .. } => document(fragment).is_ok_and(|piece| {
            after.count() == before.count() + piece.count()
                && edited.and_then(|p| p.children.get(*index)).is_some_and(|added| same(added, &piece))
        }),
    }
}

fn same(a: &Element, b: &Element) -> bool {
    let attributes = |e: &Element| e.attributes.iter().map(|x| (x.name.clone(), x.value.clone())).collect::<Vec<_>>();
    a.name == b.name
        && a.text == b.text
        && attributes(a) == attributes(b)
        && a.children.len() == b.children.len()
        && a.children.iter().zip(&b.children).all(|(x, y)| same(x, y))
}

fn indentation(src: &str, at: usize) -> Option<(&'static str, &str)> {
    let line_start = src[..at].rfind('\n')? + 1;
    let indent = &src[line_start..at];
    let nl = if src[..line_start].ends_with("\r\n") { "\r\n" } else { "\n" };
    indent.bytes().all(|b| b == b' ' || b == b'\t').then_some((nl, indent))
}

fn own_line(src: &str, span: Span) -> Span {
    let line_start = src[..span.start].rfind('\n').map_or(0, |i| i + 1);
    let Some(line_end) = src[span.end..].find('\n').map(|i| span.end + i + 1) else { return span };
    let blank = |text: &str| text.bytes().all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'));
    if blank(&src[line_start..span.start]) && blank(&src[span.end..line_end]) {
        Span { start: line_start, end: line_end }
    } else {
        span
    }
}

fn is_attribute_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.')
        && !name.contains(|c: char| c.is_whitespace() || "\"'<>/=&;".contains(c))
}

fn escape_attribute(value: &str, quote: char) -> String {
    value.chars().fold(String::with_capacity(value.len()), |mut out, c| {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '"' if quote == '"' => out.push_str("&quot;"),
            '\'' if quote == '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
        out
    })
}

fn escape_text(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}
