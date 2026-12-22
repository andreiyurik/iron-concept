mod name;
mod tree;

pub use name::MimicName;
pub use tree::{document, Address, Attribute, Element, Malformed};

use crate::binding::{self, Need, PREFIX};
use crate::diag::{self, Rule};
use crate::yaml::Span;
use quick_xml::escape::escape;
use quick_xml::events::{BytesRef, BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use std::collections::BTreeSet;

pub const DIR: &str = "config/mimics/";
pub const MAX_BYTES: usize = 1 << 20;
pub const MAX_DEPTH: usize = 64;
pub const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";
const BOM: char = '\u{feff}';
const XLINK_NAMESPACE: &str = "http://www.w3.org/1999/xlink";
const COLOR_FUNCTIONS: [&str; 4] = ["rgb", "rgba", "hsl", "hsla"];

const ELEMENTS: &str =
    "svg g defs title desc rect circle ellipse line polyline polygon path text tspan linearGradient radialGradient stop clipPath use";
const STRUCTURE: &str = "id class style transform viewBox preserveAspectRatio x y x1 y1 x2 y2 cx cy r rx ry width height d points dx dy offset gradientUnits gradientTransform clip-path version aria-label role lang";
const STYLE_ONLY: &str = "line-height font-style font-variant font-stretch -inkscape-font-specification";
const PRESENTATION: &str = "fill fill-opacity fill-rule stroke stroke-width stroke-linecap stroke-linejoin stroke-dasharray stroke-dashoffset stroke-opacity stop-color stop-opacity opacity visibility display font-family font-size font-weight text-anchor dominant-baseline clip-rule paint-order";

fn listed(list: &str, name: &str) -> bool {
    list.split_whitespace().any(|item| item == name)
}

const DEPTH_HINT: &str = "Flatten the groups: a mimic needs few levels of <g>, and a drawing program's export can ungroup.";

const PREFIXED_HINT: &str = "Write SVG elements without a prefix, in the default namespace: <svg xmlns=\"http://www.w3.org/2000/svg\"> and <rect>, not <svg:svg> and <svg:rect> (in Inkscape: Save As > Plain SVG).";

const STYLE_HINT: &str = "Keep in style only presentation properties, line-height, and the font properties, with no function but rgb(), rgba(), hsl(), and hsla(); delete any other property from the style by hand, since a drawing program's plain export can keep its own.";

const SANITIZE_HINT: &str = "Export plain SVG without scripts, event handlers, external references, or editor metadata (in Inkscape: Save As > Plain SVG), or delete the element.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub rule: Rule,
    pub at: usize,
    pub path: String,
    pub message: String,
    pub hint: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagUse {
    pub at: usize,
    pub tag: String,
    pub need: Need,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandUse {
    pub at: usize,
    pub command: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Reading {
    pub svg: String,
    pub title: Option<String>,
    pub findings: Vec<Finding>,
    pub tags: Vec<TagUse>,
    pub commands: Vec<CommandUse>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mimic {
    pub title: Option<String>,
    pub svg: String,
    pub commands: BTreeSet<String>,
}

#[must_use]
pub fn is_mimic_file(file: &str) -> bool {
    file.starts_with(DIR) && file.ends_with(".svg")
}

fn scan<'s>(src: &'s str, mut each: impl FnMut(Event<'s>, Span)) -> Result<(), (usize, quick_xml::Error)> {
    let skipped = if src.starts_with(BOM) { BOM.len_utf8() } else { 0 };
    let mut reader = Reader::from_str(&src[skipped..]);
    let offset = |position: u64| skipped + usize::try_from(position).unwrap_or_default();
    loop {
        let start = offset(reader.buffer_position());
        match reader.read_event() {
            Ok(Event::Eof) => return Ok(()),
            Ok(event) => each(event, Span { start, end: offset(reader.buffer_position()) }),
            Err(e) => return Err((offset(reader.error_position()), e)),
        }
    }
}

#[must_use]
pub fn read(src: &str) -> Reading {
    let mut state = State::default();
    if src.len() > MAX_BYTES {
        state.finding(
            diag::MIMIC_XML,
            0,
            "file",
            format!("a mimic is at most {MAX_BYTES} bytes"),
            "Simplify the drawing or split it into linked screens.".into(),
        );
        return state.reading;
    }
    if let Err((at, e)) = scan(src, |event, span| state.event(event, span.start)) {
        state.finding(
            diag::MIMIC_XML,
            at,
            "xml",
            format!("the SVG is not well-formed XML: {e}"),
            "Open the file in an editor or Inkscape and fix the markup.".into(),
        );
        return state.reading;
    }
    state.finish()
}

#[derive(Default)]
struct State {
    reading: Reading,
    depth: usize,
    skipping: usize,
    roots: usize,
    in_title: bool,
    too_deep: bool,
    ids: BTreeSet<String>,
}

struct Kept {
    name: String,
    attributes: Vec<(String, String)>,
}

impl State {
    fn finding(&mut self, rule: Rule, at: usize, path: &str, message: String, hint: String) {
        self.reading.findings.push(Finding { rule, at, path: path.to_string(), message, hint });
    }

    fn event(&mut self, event: Event, at: usize) {
        match event {
            Event::Start(start) => self.open(&start, at, false),
            Event::Empty(start) => self.open(&start, at, true),
            Event::End(end) => self.close(end.name().as_ref()),
            Event::Text(text) => self.text(&text),
            Event::CData(data) => self.text(&data.xml_content(XmlVersion::Implicit1_0)),
            Event::GeneralRef(reference) => self.reference(&reference, at),
            Event::PI(_) | Event::DocType(_) => {
                let message = "a processing instruction or DOCTYPE can load external content".to_string();
                self.finding(diag::MIMIC_UNSAFE, at, "xml", message, SANITIZE_HINT.into());
            }
            Event::Comment(_) | Event::Decl(_) | Event::Eof => {}
        }
    }

    fn open(&mut self, start: &BytesStart, at: usize, empty: bool) {
        if self.depth + self.skipping >= MAX_DEPTH && !self.too_deep {
            self.too_deep = true;
            let message = format!("elements are nested more than {MAX_DEPTH} deep");
            self.finding(diag::MIMIC_DEPTH, at, "xml", message, DEPTH_HINT.into());
        }
        if self.skipping > 0 {
            self.skipping += usize::from(!empty);
            return;
        }
        let Some(kept) = self.admit(start, at) else {
            self.skipping = usize::from(!empty);
            return;
        };
        let attributes: String = kept.attributes.iter().map(|(n, v)| format!(" {n}=\"{}\"", escape(v.as_str()))).collect();
        self.reading.svg.push_str(&format!("<{}{attributes}{}>", kept.name, if empty { "/" } else { "" }));
        if !empty {
            self.depth += 1;
            self.in_title = self.depth == 2 && kept.name == "title";
        }
    }

    fn close(&mut self, name: &str) {
        if self.skipping > 0 {
            self.skipping -= 1;
            return;
        }
        self.depth = self.depth.saturating_sub(1);
        self.in_title = false;
        self.reading.svg.push_str(&format!("</{name}>"));
    }

    fn text(&mut self, text: &str) {
        if self.skipping > 0 || self.depth == 0 {
            return;
        }
        self.reading.svg.push_str(&escape(text));
        if self.in_title {
            let title = self.reading.title.get_or_insert_with(String::new);
            title.push_str(text);
        }
    }

    fn reference(&mut self, reference: &BytesRef, at: usize) {
        if self.skipping > 0 {
            return;
        }
        let resolved = match reference.resolve_char_ref() {
            Ok(Some(ch)) => Some(ch),
            _ => predefined_entity(reference),
        };
        match resolved {
            Some(ch) => self.text(&ch.to_string()),
            None => {
                let message = format!("the entity &{}; is not defined", &**reference);
                let hint = "Use only &amp; &lt; &gt; &quot; &apos; and numeric references.";
                self.finding(diag::MIMIC_UNSAFE, at, "xml", message, hint.into());
            }
        }
    }

    fn admit(&mut self, start: &BytesStart, at: usize) -> Option<Kept> {
        let name = start.name().as_ref().to_string();
        let root = self.depth == 0;
        if root {
            self.roots += 1;
        }
        if !listed(ELEMENTS, &name) || (root && name != "svg") || (self.roots > 1 && root) {
            let message = format!("the element <{name}> is not allowed in a mimic");
            let prefixed = name.split_once(':').is_some_and(|(_, local)| listed(ELEMENTS, local));
            let hint = if prefixed { PREFIXED_HINT } else { SANITIZE_HINT };
            self.finding(diag::MIMIC_UNSAFE, at, &name, message, hint.into());
            return None;
        }
        let mut kept = Kept { name, attributes: Vec::new() };
        let mut bindings = Vec::new();
        for attribute in start.attributes() {
            let Ok(attribute) = attribute else {
                self.finding(diag::MIMIC_XML, at, &kept.name, "an attribute is not well-formed".into(), "Fix the attribute syntax.".into());
                continue;
            };
            let key = attribute.key.as_ref().to_string();
            let Ok(value) = attribute.normalized_value(XmlVersion::Implicit1_0).map(|v| v.into_owned()) else {
                let message = format!("the attribute {} uses an entity that is not defined", key);
                let hint = "Use only &amp; &lt; &gt; &quot; &apos; and numeric references.";
                self.finding(diag::MIMIC_UNSAFE, at, &key, message, hint.into());
                continue;
            };
            match key.strip_prefix(PREFIX) {
                Some(binding) => bindings.push((binding.to_string(), value.clone())),
                None if self.allowed(&kept.name, &key, &value) => {}
                None => {
                    let message = format!("the attribute {key} is not allowed on <{}>", kept.name);
                    let hint = if key == "style" { STYLE_HINT } else { SANITIZE_HINT };
                    self.finding(diag::MIMIC_UNSAFE, at, &key, message, hint.into());
                    continue;
                }
            }
            kept.attributes.push((key, value));
        }
        self.identify(&kept, root, at);
        self.bind(&kept, &bindings, at);
        kept.attributes.retain(|(key, _)| !key.starts_with(PREFIX) || binding::find(&key[PREFIX.len()..]).is_some());
        Some(kept)
    }

    fn identify(&mut self, element: &Kept, root: bool, at: usize) {
        let value = |name: &str| element.attributes.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
        if root && value("xmlns").is_none() {
            let message = format!("the <svg> root does not declare the SVG namespace, xmlns=\"{SVG_NAMESPACE}\"");
            let hint = format!("Add xmlns=\"{SVG_NAMESPACE}\" to the <svg> element; without it a browser draws nothing.");
            self.finding(diag::MIMIC_NAMESPACE, at, "xmlns", message, hint);
        }
        if let Some(id) = value("id").filter(|id| !self.ids.insert(id.clone())) {
            let message = format!("two elements have id '{id}'");
            let hint = "Give each element its own id: an id names one element, for bindings, url(#…) references, and the editor.";
            self.finding(diag::MIMIC_DUPLICATE_ID, at, &id, message, hint.into());
        }
    }

    fn allowed(&self, element: &str, key: &str, value: &str) -> bool {
        match key {
            "xmlns" | "xmlns:svg" => value == SVG_NAMESPACE,
            "xmlns:xlink" => value == XLINK_NAMESPACE,
            "xml:space" => matches!(value, "default" | "preserve"),
            "href" | "xlink:href" => element == "use" && value.starts_with('#'),
            "style" => safe_style(value),
            _ => (listed(STRUCTURE, key) || listed(PRESENTATION, key)) && local_urls_only(value),
        }
    }
}

fn predefined_entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => None,
    }
}

fn local_urls_only(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower.match_indices("url(").all(|(i, _)| lower[i + 4..].starts_with('#')) && !lower.contains("javascript:")
}

fn safe_style(style: &str) -> bool {
    style.split(';').filter(|d| !d.trim().is_empty()).all(|declaration| {
        declaration.split_once(':').is_some_and(|(property, value)| {
            let property = property.trim();
            (listed(PRESENTATION, property) || listed(STYLE_ONLY, property)) && safe_style_value(value)
        })
    })
}

fn safe_style_value(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    let calls = lower.matches('(').count();
    lower.chars().all(|c| c.is_ascii_alphanumeric() || " #.,%_'\"-()".contains(c))
        && lower.split('(').take(calls).all(|before| COLOR_FUNCTIONS.iter().any(|f| before.trim_end().ends_with(f)))
}

impl State {
    fn bind(&mut self, element: &Kept, bindings: &[(String, String)], at: usize) {
        let has = |name: &str| bindings.iter().any(|(n, _)| n == name);
        let value_of = |name: &str| bindings.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str());
        for (name, value) in bindings {
            let Some(attribute) = binding::find(name) else {
                let message = format!("{PREFIX}{name} is not a binding attribute");
                let hint = format!("The binding attributes are {}.", binding::names().join(", "));
                self.finding(diag::MIMIC_UNKNOWN_BINDING, at, &format!("{PREFIX}{name}"), message, hint);
                continue;
            };
            if !attribute.accepts(value) {
                let message = format!("{PREFIX}{name}=\"{value}\" cannot be used");
                self.bad_value(at, name, message, &format!("Write {}.", attribute.expects));
                continue;
            }
            match (attribute.needs_tag, value_of(binding::TAG)) {
                (Some(_), None) => self.bad_value(
                    at,
                    name,
                    format!("{PREFIX}{name} has no {PREFIX}tag to read"),
                    "Add data-iron-tag with the tag path to the same element.",
                ),
                (Some(need), Some(tag)) => self.reading.tags.push(TagUse { at, tag: tag.to_string(), need }),
                (None, _) => {}
            }
            match name.as_str() {
                binding::TAG => self.reading.tags.push(TagUse { at, tag: value.clone(), need: Need::Any }),
                binding::QUALITY => self.reading.tags.push(TagUse { at, tag: value.clone(), need: Need::Any }),
                binding::COMMAND => {
                    let command = value.clone();
                    match value_of(binding::COMMAND_VALUE) {
                        Some(sent) => self.reading.commands.push(CommandUse { at, command, value: sent.to_string() }),
                        None => self.bad_value(
                            at,
                            name,
                            format!("{PREFIX}command has no {PREFIX}command-value to send"),
                            "Add data-iron-command-value: a number, or true or false.",
                        ),
                    }
                }
                binding::COMMAND_VALUE if !has(binding::COMMAND) => self.bad_value(
                    at,
                    name,
                    format!("{PREFIX}command-value has no {PREFIX}command"),
                    "Add data-iron-command with the command path, or remove the value.",
                ),
                binding::FORMAT if !matches!(element.name.as_str(), "text" | "tspan") => self.bad_value(
                    at,
                    name,
                    "a format can only be shown by <text> or <tspan>".into(),
                    "Move data-iron-format to a <text> element.",
                ),
                binding::FILL | binding::RANGE if has(binding::FILL) != has(binding::RANGE) => self.bad_value(
                    at,
                    name,
                    "data-iron-fill and data-iron-range go together".into(),
                    "Add the missing one: fill is vertical or horizontal, range is [min, max].",
                ),
                binding::FILL if !fills(element, value) => self.bad_value(
                    at,
                    name,
                    "a fill moves the size of a <rect> that has numeric x, y, width, and height".into(),
                    "Bind a <rect> with x, y, width, and height attributes.",
                ),
                _ => {}
            }
        }
    }

    fn bad_value(&mut self, at: usize, attribute: &str, message: String, hint: &str) {
        self.finding(diag::MIMIC_BINDING_VALUE, at, &format!("{PREFIX}{attribute}"), message, hint.to_string());
    }

    fn finish(mut self) -> Reading {
        if self.roots == 0 {
            self.finding(diag::MIMIC_XML, 0, "svg", "the file has no <svg> element".into(), "A mimic is an SVG document.".into());
        }
        if self.depth > 0 {
            self.finding(diag::MIMIC_XML, 0, "svg", "an element is never closed".into(), "Close every element.".into());
        }
        self.reading
    }
}

fn fills(element: &Kept, direction: &str) -> bool {
    let numeric = |name: &str| element.attributes.iter().any(|(k, v)| k == name && v.trim().parse::<f64>().is_ok());
    let along = if direction == "vertical" { ["y", "height"] } else { ["x", "width"] };
    element.name == "rect" && along.iter().all(|a| numeric(a))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn svg(inner: &str) -> String {
        format!("<svg xmlns=\"{SVG_NAMESPACE}\" viewBox=\"0 0 10 10\">{inner}</svg>")
    }

    fn rules(inner: &str) -> Vec<&'static str> {
        read(&svg(inner)).findings.iter().map(|f| f.rule.code).collect()
    }

    #[test]
    fn req_vis_008_script_handlers_and_external_references_are_findings_and_never_served() {
        let hostile = [
            "<script>alert(1)</script>",
            "<rect onclick=\"alert(1)\" width=\"1\" height=\"1\"/>",
            "<foreignObject><div/></foreignObject>",
            "<image href=\"https://evil.example/x.png\"/>",
            "<use href=\"https://evil.example/x.svg#a\"/>",
            "<rect fill=\"url(https://evil.example/x.svg#a)\"/>",
            "<rect style=\"fill:url(#a)\"/>",
            "<rect style=\"background:url(x)\"/>",
            "<style>rect{fill:red}</style>",
            "<a href=\"javascript:alert(1)\"><rect/></a>",
            "<rect xlink:href=\"x\"/>",
            "<rect fill=\"&nope;\"/>",
        ];
        for inner in hostile {
            let reading = read(&svg(inner));
            assert!(!reading.findings.is_empty(), "{inner}");
            assert!(reading.findings.iter().all(|f| f.rule == diag::MIMIC_UNSAFE), "{inner}");
            for forbidden in ["script", "onclick", "foreignObject", "evil.example", "javascript", "<style", "<image", "<a "] {
                assert!(!reading.svg.contains(forbidden), "{inner} left {forbidden} in {}", reading.svg);
            }
        }
    }

    #[test]
    fn req_vis_008_a_dropped_element_takes_its_children_and_reports_once() {
        let reading = read(&svg("<g><foreignObject><p><b onclick=\"x\"/></p></foreignObject><rect id=\"kept\"/></g>"));
        assert_eq!(reading.findings.len(), 1);
        assert_eq!(reading.svg, svg("<g><rect id=\"kept\"/></g>"));
    }

    #[test]
    fn req_vis_008_plain_svg_passes_unchanged_in_meaning() {
        let source = svg("<title>Pump</title><g transform=\"translate(1,2)\"><path d=\"M0 0L5 5\" style=\"fill:#fff;stroke:rgb(1,2,3)\"/><text>a &amp; b &#60;</text></g>");
        let reading = read(&source);
        assert_eq!(reading.findings, vec![]);
        assert!(reading.svg.contains("a &amp; b &lt;"));
        assert_eq!(reading.title.as_deref(), Some("Pump"));
        let inkscape = format!("<svg xmlns=\"{SVG_NAMESPACE}\" xmlns:svg=\"{SVG_NAMESPACE}\"/>");
        assert_eq!(read(&inkscape).findings, vec![]);
        assert_eq!(read("<svg xmlns:svg=\"http://evil.example/\"/>").findings[0].rule, diag::MIMIC_UNSAFE);
        let prefixed = read(&format!("<svg:svg xmlns:svg=\"{SVG_NAMESPACE}\"/>"));
        assert_eq!((prefixed.findings[0].rule, prefixed.findings[0].hint.as_str()), (diag::MIMIC_UNSAFE, PREFIXED_HINT));
    }

    #[test]
    fn req_vis_008_markup_that_is_not_svg_or_not_xml_is_refused() {
        assert_eq!(read("<svg").findings[0].rule, diag::MIMIC_XML);
        assert_eq!(read(&svg("<rect>")).findings[0].rule, diag::MIMIC_XML);
        assert_eq!(read(&format!("<svg xmlns=\"{SVG_NAMESPACE}\"><g>")).findings[0].rule, diag::MIMIC_XML);
        assert_eq!(read("<html/>").findings[0].rule, diag::MIMIC_UNSAFE);
        assert_eq!(read("").findings[0].rule, diag::MIMIC_XML);
        assert!(!read("<!DOCTYPE svg [<!ENTITY a \"b\">]><svg/>").findings.is_empty());
        assert_eq!(read(&"x".repeat(MAX_BYTES + 1)).findings[0].rule, diag::MIMIC_XML);
    }

    #[test]
    fn req_vis_010_binding_attributes_are_checked_and_collected() {
        let reading = read(&svg(
            "<text data-iron-tag=\"a.b\" data-iron-format=\"%.1f\">0</text><rect data-iron-tag=\"a.c\" data-iron-fill=\"vertical\" data-iron-range=\"[0,1]\" x=\"0\" y=\"0\" width=\"1\" height=\"2\"/><rect data-iron-command=\"a.go\" data-iron-command-value=\"true\"/>",
        ));
        assert_eq!(reading.findings, vec![]);
        let tags: Vec<_> = reading.tags.iter().map(|t| (t.tag.as_str(), t.need)).collect();
        assert!(tags.contains(&("a.b", Need::Any)) && tags.contains(&("a.c", Need::Numeric)));
        assert_eq!(reading.commands[0].command, "a.go");
    }

    #[test]
    fn req_vis_010_wrong_binding_attributes_each_name_their_problem() {
        assert_eq!(rules("<rect data-iron-colour=\"x\"/>"), [diag::MIMIC_UNKNOWN_BINDING.code]);
        assert_eq!(rules("<text data-iron-tag=\"a.b\" data-iron-format=\"%d %d\">0</text>"), [diag::MIMIC_BINDING_VALUE.code]);
        assert_eq!(rules("<rect data-iron-class-true=\"on\"/>"), [diag::MIMIC_BINDING_VALUE.code]);
        assert_eq!(rules("<rect data-iron-command=\"a.go\"/>"), [diag::MIMIC_BINDING_VALUE.code]);
        assert_eq!(rules("<rect data-iron-command-value=\"1\"/>"), [diag::MIMIC_BINDING_VALUE.code]);
        assert_eq!(rules("<circle data-iron-tag=\"a.b\" data-iron-format=\"%d\"/>"), [diag::MIMIC_BINDING_VALUE.code]);
        assert_eq!(rules("<rect data-iron-tag=\"a.b\" data-iron-fill=\"vertical\" x=\"0\" y=\"0\" width=\"1\" height=\"1\"/>").len(), 1);
        assert_eq!(rules("<rect data-iron-tag=\"a.b\" data-iron-fill=\"vertical\" data-iron-range=\"[0,1]\" width=\"1\"/>").len(), 1);
    }

    #[test]
    fn req_vis_008_elements_nest_at_most_64_deep_in_the_reader_and_the_tree() {
        let nested = |n: usize| svg(&format!("{}{}", "<g>".repeat(n), "</g>".repeat(n)));
        assert_eq!(read(&nested(MAX_DEPTH - 1)).findings, vec![]);
        assert!(document(&nested(MAX_DEPTH - 1)).is_ok());
        let deep = read(&nested(5000));
        assert_eq!(deep.findings.iter().map(|f| f.rule.code).collect::<Vec<_>>(), [diag::MIMIC_DEPTH.code]);
        assert_eq!(read(&nested(MAX_DEPTH)).findings[0].rule, diag::MIMIC_DEPTH);
        assert_eq!(document(&nested(5000)).map(|_| ()).unwrap_err().rule, diag::MIMIC_DEPTH);
    }

    #[test]
    fn req_vis_028_the_root_declares_the_svg_namespace_and_an_id_names_one_element() {
        let codes = |src: &str| read(src).findings.iter().map(|f| f.rule.code).collect::<Vec<_>>();
        assert_eq!(codes("<svg viewBox=\"0 0 1 1\"><rect/></svg>"), [diag::MIMIC_NAMESPACE.code]);
        assert_eq!(rules("<rect id=\"a\"/><g><rect id=\"a\"/></g>"), [diag::MIMIC_DUPLICATE_ID.code]);
        assert_eq!(rules("<rect id=\"a\"/><rect id=\"b\"/>"), Vec::<&str>::new());
    }
}
