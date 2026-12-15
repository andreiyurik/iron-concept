use super::{predefined_entity, scan, MAX_DEPTH};
use crate::diag::{self, Rule};
use crate::yaml::Span;
use quick_xml::events::{BytesStart, Event};
use quick_xml::XmlVersion;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribute {
    pub name: String,
    pub value: String,
    pub span: Span,
    pub value_span: Span,
    pub quote: char,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    pub name: String,
    pub span: Span,
    pub open: Span,
    pub attributes: Vec<Attribute>,
    pub content: Option<Span>,
    pub text: Option<String>,
    pub children: Vec<Element>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Malformed {
    pub rule: Rule,
    pub at: usize,
    pub message: String,
}

impl Malformed {
    fn xml(at: usize, message: impl Into<String>) -> Malformed {
        Malformed { rule: diag::MIMIC_XML, at, message: message.into() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Address {
    Id(String),
    Position(Vec<usize>),
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Address::Id(id) => write!(f, "#{id}"),
            Address::Position(path) if path.is_empty() => f.write_str("/"),
            Address::Position(path) => path.iter().try_for_each(|i| write!(f, "/{i}")),
        }
    }
}

impl Element {
    #[must_use]
    pub fn attribute(&self, name: &str) -> Option<&Attribute> {
        self.attributes.iter().find(|a| a.name == name)
    }

    #[must_use]
    pub fn at(&self, position: &[usize]) -> Option<&Element> {
        position.iter().try_fold(self, |element, &i| element.children.get(i))
    }

    pub fn locate(&self, address: &Address) -> Result<(Vec<usize>, &Element), String> {
        let found = match address {
            Address::Position(position) => self.at(position).map(|e| (position.clone(), e)),
            Address::Id(id) => self.with_id(id, &mut Vec::new()),
        };
        found.ok_or_else(|| match address {
            Address::Id(id) => format!("no element has id '{id}'"),
            Address::Position(_) => format!("no element at {address}"),
        })
    }

    fn with_id(&self, id: &str, here: &mut Vec<usize>) -> Option<(Vec<usize>, &Element)> {
        if self.attribute("id").is_some_and(|a| a.value == id) {
            return Some((here.clone(), self));
        }
        self.children.iter().enumerate().find_map(|(i, child)| {
            here.push(i);
            let found = child.with_id(id, here);
            here.pop();
            found
        })
    }

    #[must_use]
    pub fn count(&self) -> usize {
        1 + self.children.iter().map(Element::count).sum::<usize>()
    }
}

pub fn document(src: &str) -> Result<Element, Malformed> {
    let mut builder = Builder { src, open: Vec::new(), roots: Vec::new(), failure: None };
    if let Err((at, e)) = scan(src, |event, span| builder.event(&event, span)) {
        return Err(Malformed::xml(at, format!("the SVG is not well-formed XML: {e}")));
    }
    if let Some(failure) = builder.failure {
        return Err(failure);
    }
    if !builder.open.is_empty() {
        return Err(Malformed::xml(src.len(), "an element is never closed"));
    }
    let mut roots = builder.roots.into_iter();
    match (roots.next(), roots.next()) {
        (Some(root), None) => Ok(root),
        (None, _) => Err(Malformed::xml(0, "there is no element")),
        (Some(_), Some(second)) => Err(Malformed::xml(second.span.start, "there is more than one top-level element")),
    }
}

struct Builder<'s> {
    src: &'s str,
    open: Vec<Element>,
    roots: Vec<Element>,
    failure: Option<Malformed>,
}

impl Builder<'_> {
    fn event(&mut self, event: &Event, span: Span) {
        if self.failure.is_some() {
            return;
        }
        match event {
            Event::Start(start) => self.start(start, span, false),
            Event::Empty(start) => self.start(start, span, true),
            Event::End(_) => self.end(span),
            Event::Text(text) => self.text(&text.xml_content(XmlVersion::Implicit1_0)),
            Event::GeneralRef(reference) => {
                let resolved = reference.resolve_char_ref().ok().flatten().or_else(|| predefined_entity(reference));
                match resolved {
                    Some(ch) => self.text(&ch.to_string()),
                    None => self.markup(),
                }
            }
            Event::CData(_) | Event::Comment(_) | Event::PI(_) | Event::DocType(_) => self.markup(),
            Event::Decl(_) | Event::Eof => {}
        }
    }

    fn start(&mut self, start: &BytesStart, open: Span, empty: bool) {
        let name = start.name().as_ref().to_string();
        if self.open.len() >= MAX_DEPTH {
            let message = format!("elements are nested more than {MAX_DEPTH} deep");
            self.failure = Some(Malformed { rule: diag::MIMIC_DEPTH, at: open.start, message });
            return;
        }
        let Some(attributes) = attributes(self.src, open, name.len(), start) else {
            self.failure = Some(Malformed::xml(open.start, format!("an attribute of <{name}> is not well-formed")));
            return;
        };
        self.markup();
        let element = Element {
            name,
            span: open,
            open,
            attributes,
            content: (!empty).then_some(Span { start: open.end, end: open.end }),
            text: Some(String::new()),
            children: Vec::new(),
        };
        if empty {
            self.close(element);
        } else {
            self.open.push(element);
        }
    }

    fn end(&mut self, span: Span) {
        let Some(mut element) = self.open.pop() else { return };
        element.span.end = span.end;
        element.content = element.content.map(|content| Span { start: content.start, end: span.start });
        self.close(element);
    }

    fn close(&mut self, element: Element) {
        match self.open.last_mut() {
            Some(parent) => parent.children.push(element),
            None => self.roots.push(element),
        }
    }

    fn text(&mut self, text: &str) {
        if let Some(own) = self.open.last_mut().and_then(|e| e.text.as_mut()) {
            own.push_str(text);
        }
    }

    fn markup(&mut self) {
        if let Some(parent) = self.open.last_mut() {
            parent.text = None;
        }
    }
}

fn attributes(src: &str, open: Span, name_len: usize, start: &BytesStart) -> Option<Vec<Attribute>> {
    let spans = attribute_spans(src, Span { start: open.start + 1 + name_len, end: open.end })?;
    let values: Vec<String> = start
        .attributes()
        .map(|a| a.ok().and_then(|a| a.normalized_value(XmlVersion::Implicit1_0).ok().map(|v| v.into_owned())))
        .collect::<Option<_>>()?;
    (spans.len() == values.len()).then(|| {
        spans
            .into_iter()
            .zip(values)
            .map(|((span, value_span, quote), value)| Attribute {
                name: src[span.start..name_end(src, span)].to_string(),
                value,
                span,
                value_span,
                quote,
            })
            .collect()
    })
}

fn name_end(src: &str, span: Span) -> usize {
    span.start + src[span.start..span.end].find(|c: char| c == '=' || c.is_ascii_whitespace()).unwrap_or(0)
}

fn attribute_spans(src: &str, within: Span) -> Option<Vec<(Span, Span, char)>> {
    let bytes = src.as_bytes();
    let skip_space = |mut i: usize| {
        while i < within.end && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        i
    };
    let mut found = Vec::new();
    let mut i = skip_space(within.start);
    while i < within.end && !matches!(bytes[i], b'/' | b'>') {
        let start = i;
        while i < within.end && bytes[i] != b'=' && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        i = skip_space(i);
        if bytes.get(i) != Some(&b'=') {
            return None;
        }
        i = skip_space(i + 1);
        let quote = *bytes.get(i).filter(|q| matches!(q, b'"' | b'\''))?;
        let value_start = i + 1;
        let value_end = value_start + src.get(value_start..within.end)?.find(char::from(quote))?;
        found.push((Span { start, end: value_end + 1 }, Span { start: value_start, end: value_end }, char::from(quote)));
        i = skip_space(value_end + 1);
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn req_cfg_016_spans_cover_multi_line_tags_both_quotes_and_text() {
        let src = "\u{feff}<?xml version=\"1.0\"?>\r\n<!-- c -->\r\n<svg\r\n   id='a&amp;b'\r\n   x = \"1>2\">\r\n<text>a &lt; b</text><g/></svg>\r\n";
        let root = document(src).unwrap();
        let id = root.attribute("id").unwrap();
        assert_eq!(
            (&src[id.span.start..id.span.end], &src[id.value_span.start..id.value_span.end], id.quote),
            ("id='a&amp;b'", "a&amp;b", '\'')
        );
        assert_eq!(id.value, "a&b");
        let x = root.attribute("x").unwrap();
        assert_eq!((x.name.as_str(), x.value.as_str()), ("x", "1>2"));
        assert_eq!(&src[root.span.start..root.span.end], &src[src.find("<svg").unwrap()..src.len() - 2]);
        let text = root.at(&[0]).unwrap();
        assert_eq!((text.text.as_deref(), text.content.map(|c| &src[c.start..c.end])), (Some("a < b"), Some("a &lt; b")));
        assert_eq!((root.at(&[1]).unwrap().content, root.text.as_deref()), (None, None));
        assert_eq!(root.locate(&Address::Id("a&b".into())).map(|(p, e)| (p, e.name.as_str())), Ok((vec![], "svg")));
        assert!(root.locate(&Address::Position(vec![2])).is_err());
        assert_eq!(root.count(), 3);
    }
}
