use crate::yaml::{Entry, Kind, Node, Problem, Span};

const ONE_LEVEL: &str = "Entries of one level start in the same column.";
pub(crate) const BYTE_ORDER_MARK: char = '\u{feff}';
const NO_SPACE_AFTER_COLON: &str = "YAML syntax error: a colon needs a space after it";
const DOCUMENT_START: &str = "---";
const DOCUMENT_END: &str = "...";
const PLAIN_CANNOT_START_WITH: [char; 15] = [':', ',', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '%', '@', '`'];

struct Fault {
    at: usize,
    message: String,
    hint: String,
}

type Checked = Result<(), Fault>;

fn fault<T>(at: usize, message: impl Into<String>, hint: impl Into<String>) -> Result<T, Fault> {
    Err(Fault { at, message: message.into(), hint: hint.into() })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Block { deeper_than: Option<usize> },
    Flow,
}

pub(crate) fn problem(src: &str, root: &Node) -> Option<Problem> {
    let mut reader = Reader { src, at: 0 };
    let read = reader.document(root);
    read.err().map(|Fault { at, message, hint }| {
        let end = src[at..].find(['\n', '\r']).map_or(src.len(), |length| at + length);
        Problem { span: Span { start: at, end }, path: String::new(), message, syntax: true, hint: Some(hint) }
    })
}

struct Reader<'s> {
    src: &'s str,
    at: usize,
}

struct Mark {
    at: usize,
    character: char,
}

impl Reader<'_> {
    fn document(&mut self, root: &Node) -> Checked {
        if let Some(mark) = self.next_mark(self.src.len()).filter(|mark| self.src[mark.at..].starts_with(DOCUMENT_START)) {
            self.at = mark.at + DOCUMENT_START.len();
        }
        self.node(root, Place::Block { deeper_than: None })?;
        if let Some(mark) = self.next_mark(self.src.len()).filter(|mark| self.src[mark.at..].starts_with(DOCUMENT_END)) {
            self.at = mark.at + DOCUMENT_END.len();
        }
        self.nothing_before(self.src.len())
    }

    fn column(&self, at: usize) -> usize {
        let line = self.src[..at].rfind('\n').map_or(0, |newline| newline + 1);
        at - line - if self.src[line..at].starts_with(BYTE_ORDER_MARK) { BYTE_ORDER_MARK.len_utf8() } else { 0 }
    }

    fn starts_its_line(&self, at: usize) -> bool {
        self.src[at - self.column(at)..at].bytes().all(|b| b == b' ')
    }

    fn next_mark(&self, until: usize) -> Option<Mark> {
        let mut at = self.at;
        while at < until {
            let character = self.src[at..].chars().next()?;
            if character == '#' && (at == 0 || self.src[..at].ends_with([' ', '\t', '\n', '\r', BYTE_ORDER_MARK])) {
                at += self.src[at..].find('\n').unwrap_or(self.src.len() - at);
            } else if matches!(character, ' ' | '\t' | '\n' | '\r' | BYTE_ORDER_MARK) {
                at += character.len_utf8();
            } else {
                return Some(Mark { at, character });
            }
        }
        None
    }

    fn unexpected<T>(&self, mark: &Mark) -> Result<T, Fault> {
        let text: String = self.src[mark.at..].lines().next().unwrap_or_default().chars().take(40).collect();
        fault(
            mark.at,
            format!("YAML syntax error: `{}` does not belong here", text.trim_end()),
            "Remove it, or put the text it is part of in double quotes.",
        )
    }

    fn nothing_before(&mut self, until: usize) -> Checked {
        let found = self.next_mark(until).map_or(Ok(()), |mark| self.unexpected(&mark));
        self.at = until;
        found
    }

    fn expect(&mut self, wanted: char, until: usize) -> Result<Option<usize>, Fault> {
        match self.next_mark(until) {
            Some(mark) if mark.character == wanted => {
                self.at = mark.at + wanted.len_utf8();
                Ok(Some(mark.at))
            }
            Some(mark) => self.unexpected(&mark),
            None => Ok(None),
        }
    }

    fn is_flow(&self, node: &Node) -> bool {
        !matches!(node.kind, Kind::Scalar { .. }) && self.src[node.span.start..].starts_with(['{', '['])
    }

    fn node(&mut self, node: &Node, place: Place) -> Checked {
        match (&node.kind, place) {
            (Kind::Map(entries), _) if self.is_flow(node) => self.flow(node, entries, |reader, e| reader.flow_entry(e, node.span.end)),
            (Kind::Seq(items), _) if self.is_flow(node) => self.flow(node, items, |reader, item| reader.flow_item(item)),
            (Kind::Map(entries), Place::Block { deeper_than }) => self.block_map(entries, deeper_than),
            (Kind::Seq(items), Place::Block { deeper_than }) => self.block_list(items, deeper_than),
            (Kind::Scalar { text, .. }, _) => self.scalar(node.span, text, place),
            (_, Place::Flow) => fault(node.span.start, "YAML syntax error: a block inside brackets", "Close the bracket on the same line."),
        }
    }

    fn block_map(&mut self, entries: &[Entry], deeper_than: Option<usize>) -> Checked {
        let Some(first) = entries.first() else { return Ok(()) };
        let column = self.column(first.key_span.start);
        if let Some(outer) = deeper_than.filter(|outer| column <= *outer) {
            return self.too_shallow(first.key_span.start, &first.key, column, outer);
        }
        for (i, entry) in entries.iter().enumerate() {
            let at = entry.key_span.start;
            self.nothing_before(at)?;
            if i > 0 && !self.starts_its_line(at) {
                return fault(
                    at,
                    format!("YAML syntax error: `{}` starts in the middle of a line", entry.key),
                    "Put each `name: value` on a line of its own, or quote a value that holds a colon and a space.",
                );
            }
            if self.column(at) != column {
                return self.misaligned(entry, &entries[i - 1], column);
            }
            self.key(entry, Place::Block { deeper_than: Some(column) })?;
            let end = entries.get(i + 1).map_or(self.src.len(), |next| next.key_span.start);
            let Some(colon) = self.expect(':', end)? else {
                return fault(at, format!("YAML syntax error: `{}` has no colon after it", entry.key), "Write `name: value`.");
            };
            if !self.src[colon + 1..].is_empty() && !self.src[colon + 1..].starts_with([' ', '\t', '\n', '\r']) {
                return fault(colon, NO_SPACE_AFTER_COLON, format!("Write `{}: ` and then the value.", entry.key));
            }
            self.value(&entry.value, colon, column)?;
        }
        Ok(())
    }

    fn value(&mut self, value: &Node, colon: usize, column: usize) -> Checked {
        if is_nothing(value) {
            return Ok(());
        }
        let start = self.next_mark(value.span.end.max(value.span.start)).map_or(value.span.start, |mark| mark.at);
        let same_line = !self.src[colon..start].contains('\n');
        if same_line && !matches!(value.kind, Kind::Scalar { .. }) && !self.is_flow(value) {
            return fault(
                start,
                "YAML syntax error: a second `name:` or `- ` on one line",
                "Start it on the next line, indented deeper, or quote a value that holds a colon and a space.",
            );
        }
        self.node(value, Place::Block { deeper_than: Some(column) })
    }

    fn block_list(&mut self, items: &[Node], deeper_than: Option<usize>) -> Checked {
        let mut column = None;
        for (i, item) in items.iter().enumerate() {
            let Some(dash) = self.expect('-', self.src.len())? else { return Ok(()) };
            let here = self.column(dash);
            if let Some(outer) = deeper_than.filter(|outer| here < *outer) {
                return self.too_shallow(dash, "-", here, outer);
            }
            if i > 0 && !self.starts_its_line(dash) {
                return fault(dash, "YAML syntax error: a `- ` in the middle of a line", "Put each item on a line of its own.");
            }
            if *column.get_or_insert(here) != here {
                let message = format!(
                    "YAML syntax error: this item is indented by {here} spaces, and the items before it by {}",
                    column.unwrap_or(here)
                );
                return fault(dash, message, "Items of one list start in the same column.");
            }
            if !is_nothing(item) {
                self.node(item, Place::Block { deeper_than: Some(here) })?;
            }
        }
        Ok(())
    }

    fn flow<T>(&mut self, node: &Node, parts: &[T], read: impl Fn(&mut Self, &T) -> Checked) -> Checked {
        self.nothing_before(node.span.start)?;
        let (open, close) = if self.src[node.span.start..].starts_with('{') { ('{', '}') } else { ('[', ']') };
        self.expect(open, node.span.end)?;
        for (i, part) in parts.iter().enumerate() {
            if i > 0 {
                self.expect(',', node.span.end)?;
            }
            read(self, part)?;
        }
        if !parts.is_empty() && self.next_mark(node.span.end).is_some_and(|mark| mark.character == ',') {
            self.expect(',', node.span.end)?;
        }
        self.expect(close, node.span.end)?;
        Ok(())
    }

    fn flow_item(&mut self, item: &Node) -> Checked {
        if is_nothing(item) {
            return fault(
                self.at,
                "YAML syntax error: nothing between two commas",
                "Remove one comma, or write the value that is missing.",
            );
        }
        self.node(item, Place::Flow)
    }

    fn flow_entry(&mut self, entry: &Entry, end: usize) -> Checked {
        self.nothing_before(entry.key_span.start)?;
        self.key(entry, Place::Flow)?;
        if self.next_mark(end).is_some_and(|mark| mark.character == ':') {
            self.expect(':', end)?;
        }
        if is_nothing(&entry.value) {
            Ok(())
        } else {
            self.node(&entry.value, Place::Flow)
        }
    }

    fn key(&mut self, entry: &Entry, place: Place) -> Checked {
        let Entry { key, key_span, .. } = entry;
        let written = &self.src[key_span.start..key_span.end];
        if written.trim().is_empty() {
            return fault(key_span.start, "YAML syntax error: a value without a name", "Write `name: value`.");
        }
        if written.trim_end().contains('\n') {
            let line = written.lines().next().unwrap_or_default();
            return fault(
                key_span.start,
                format!("YAML syntax error: `{}` has no colon after it", line.trim_end()),
                "Write `name: value`.",
            );
        }
        self.scalar(*key_span, key, place)
    }

    fn scalar(&mut self, span: Span, text: &str, place: Place) -> Checked {
        self.nothing_before(span.start)?;
        let written = self.src[span.start..span.end].trim_end();
        self.at = span.start + written.len();
        if let Place::Block { deeper_than: Some(outer) } = place {
            self.continued_lines(span.start, written, outer)?;
        }
        if let Some(quote) = written.chars().next().filter(|c| matches!(c, '"' | '\'')) {
            return match closing(written, quote) {
                Some(end) if end < written.len() => fault(
                    span.start + end + (written.len() - end - written[end..].trim_start().len()),
                    "YAML syntax error: text after the closing quote",
                    "Start the next `name: value` on a new line, or put all of the text inside the quotes.",
                ),
                _ => Ok(()),
            };
        }
        let quote = format!("If this is one text, put it in double quotes: \"{}\".", text.replace(['"', '\\', '\n'], " "));
        if text.starts_with(PLAIN_CANNOT_START_WITH) || text == "-" || text.starts_with("- ") {
            return fault(span.start, format!("YAML syntax error: a value cannot start with `{}`", &text[..1]), quote);
        }
        let colon = written.find(": ").or_else(|| written.find(":\n")).or_else(|| written.strip_suffix(':').map(str::len));
        if let Some(colon) = colon {
            return fault(span.start + colon, "YAML syntax error: a second colon in one value", quote);
        }
        match written.find(['[', ']', '{', '}', ',']).filter(|_| place == Place::Flow) {
            Some(bracket) if written[..bracket].ends_with(':') => fault(
                span.start + bracket,
                NO_SPACE_AFTER_COLON,
                format!("Write `{} {}`.", &written[..bracket], &written[bracket..=bracket]),
            ),
            Some(bracket) => fault(span.start + bracket, "YAML syntax error: a bracket or a comma inside a value", quote),
            None => Ok(()),
        }
    }

    fn continued_lines(&self, start: usize, written: &str, outer: usize) -> Checked {
        let mut at = start;
        for (i, line) in written.split_inclusive('\n').enumerate() {
            let indent = line.len() - line.trim_start().len();
            if i > 0 && indent <= outer && !line.trim().is_empty() {
                return fault(
                    at + indent,
                    format!("YAML syntax error: `{}` is neither a `name: value` nor a part of the line above", line.trim()),
                    "Write `name: value`, or indent the line to continue the text above it.",
                );
            }
            at += line.len();
        }
        Ok(())
    }

    fn misaligned<T>(&self, entry: &Entry, before: &Entry, column: usize) -> Result<T, Fault> {
        let at = entry.key_span.start;
        let here = self.column(at);
        let message = format!("YAML syntax error: `{}` is indented by {here} spaces, and the entries beside it by {column}", entry.key);
        let inside = match &before.value.kind {
            _ if here < column => String::new(),
            Kind::Map(children) if !self.is_flow(&before.value) && !children.is_empty() => {
                format!(", or by {} to put it inside `{}`", self.column(children[0].key_span.start), before.key)
            }
            Kind::Scalar { .. } => format!(". To put it inside `{0}`, leave nothing after the colon of `{0}:`", before.key),
            _ => String::new(),
        };
        fault(at, message, format!("{ONE_LEVEL} Indent `{}` by {column} spaces{inside}.", entry.key))
    }

    fn too_shallow<T>(&self, at: usize, key: &str, here: usize, outer: usize) -> Result<T, Fault> {
        let message = format!("YAML syntax error: `{key}` is indented by {here} spaces, and the entry it belongs to by {outer}");
        fault(at, message, format!("Indent it deeper: by {} spaces.", outer + 2))
    }
}

fn closing(written: &str, quote: char) -> Option<usize> {
    let mut characters = written.char_indices().skip(1).peekable();
    while let Some((at, c)) = characters.next() {
        if c == '\\' && quote == '"' {
            characters.next();
        } else if c == quote {
            if quote == '\'' && characters.next_if(|(_, next)| *next == quote).is_some() {
                continue;
            }
            return Some(at + 1);
        }
    }
    None
}

fn is_nothing(node: &Node) -> bool {
    node.kind == Kind::Scalar { text: String::new(), quoted: false }
        || (node.span.start == node.span.end && matches!(node.kind, Kind::Scalar { .. }))
}
