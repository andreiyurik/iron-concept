mod inherited;
mod mimic;
mod request;
mod wire;

use iron_config::diag::{self, Diagnostic, Location, Report, Rule};
use iron_config::mimic::MimicName;
use iron_config::schema::{self, in_package, FileKind, FILES, INSTANCES};
use iron_config::yaml::{self, Entry, Kind, Node, Span};
use iron_config::{validate, Files};
use std::collections::{BTreeMap, BTreeSet};

pub use inherited::Inherited;
pub use iron_config::mimic::Address;
pub use iron_config::yaml::{Member, Value};
pub use mimic::{Exact, MimicEdit, Page};
pub use request::{base, parse as parse_request, priority_number};
pub use wire::apply_json;

#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    Set { file: String, path: Vec<String>, value: Value },
    Add { file: String, path: Vec<String>, key: String, value: Value },
    Remove { file: String, path: Vec<String> },
    Mimic { mimic: MimicName, change: MimicEdit },
    NewMimic { mimic: MimicName, page: Page },
}

impl Edit {
    #[must_use]
    pub fn file(&self) -> &str {
        match self {
            Edit::Set { file, .. } | Edit::Add { file, .. } | Edit::Remove { file, .. } => file,
            Edit::Mimic { mimic, .. } | Edit::NewMimic { mimic, .. } => mimic.file(),
        }
    }
}

#[must_use]
pub fn path(dotted: &str) -> Vec<String> {
    dotted.split('.').filter(|s| !s.is_empty()).map(str::to_string).collect()
}

pub fn apply(files: &Files, edits: &[Edit]) -> Result<Files, Report> {
    let changed = apply_unchecked(files, edits)?;
    let mut out = files.clone();
    out.extend(changed.clone());
    let report = validate(&out);
    if report.is_valid() {
        Ok(changed)
    } else {
        Err(report)
    }
}

pub(crate) fn apply_unchecked(files: &Files, edits: &[Edit]) -> Result<Files, Report> {
    let mut out = files.clone();
    let mut changed = Files::new();
    let mut left = edits;
    while let Some((edit, rest)) = left.split_first() {
        if let Some((text, taken)) = additions(&out, left) {
            changed.insert(edit.file().to_string(), text.clone());
            out.insert(edit.file().to_string(), text);
            left = &left[taken..];
            continue;
        }
        left = rest;
        let file = edit.file();
        let src = out.get(file).map(String::as_str);
        let svg = match edit {
            Edit::Mimic { mimic, change } => Some(src.map_or_else(|| Err(mimic::missing(mimic)), |src| mimic::edit_text(src, change))),
            Edit::NewMimic { mimic, page } => Some(mimic::create(src, mimic, *page)),
            _ => None,
        };
        let text = match svg {
            Some(svg) => svg.map_err(|r| report(*r.rule, file, src.unwrap_or_default(), r.span, &r.path, &r.message, r.hint))?,
            None => yaml_text(file, src.unwrap_or_default(), edit)?,
        };
        changed.insert(file.to_string(), text.clone());
        out.insert(file.to_string(), text);
    }
    Ok(changed)
}

fn additions(files: &Files, edits: &[Edit]) -> Option<(String, usize)> {
    let Edit::Add { file, path, .. } = edits.first()? else { return None };
    let members: Vec<(&String, &Value)> = edits
        .iter()
        .map_while(|edit| match edit {
            Edit::Add { file: f, path: p, key, value } if (f, p) == (file, path) => Some((key, value)),
            _ => None,
        })
        .collect();
    let src = files.get(file).filter(|_| members.len() > 1 && editable(file))?;
    append_all(src, path, &members).map(|text| (text, members.len()))
}

fn append_all(src: &str, path: &[String], members: &[(&String, &Value)]) -> Option<String> {
    let (Some(root), problems) = yaml::parse(src) else { return None };
    let map = find(Some(&root), path).ok()??;
    let mut known: BTreeSet<&str> = map.entries()?.iter().map(|e| e.key.as_str()).collect();
    let plain = members.iter().all(|(key, value)| known.insert(key) && refuse_key(key).is_none() && refuse_value(value).is_none());
    if !problems.is_empty() || !plain || flow(src, map) {
        return None;
    }
    let text = append(src, &root, map, members, &path.join(".")).ok()?;
    let (Some(after), problems) = yaml::parse(&text) else { return None };
    let written: BTreeMap<&str, &Node> = find(Some(&after), path).ok()??.entries()?.iter().map(|e| (e.key.as_str(), &e.value)).collect();
    let now = places(&after);
    let kept = places(&root).iter().all(|(path, shape)| now.get(path) == Some(shape));
    let added = members.iter().all(|(key, value)| reads_back(written.get(key.as_str()).copied(), Some(value)));
    (problems.is_empty() && kept && added).then_some(text)
}

fn yaml_text(file: &str, src: &str, edit: &Edit) -> Result<String, Report> {
    if !editable(file) {
        let message = in_package(file).map_or_else(not_editable, |(package, _)| from_package(package));
        return Err(refused(file, src, Span::default(), "", &message));
    }
    edit_text(src, edit).map_err(|(span, path, message)| refused(file, src, span, &path, &message))
}

pub type Refusal = (Span, String, String);

pub(crate) fn refused(file: &str, src: &str, span: Span, path: &str, message: &str) -> Report {
    refused_with(file, src, span, path, message, "Nothing was written. Check the path against the file.")
}

pub(crate) fn refused_with(file: &str, src: &str, span: Span, path: &str, message: &str, hint: &str) -> Report {
    report(diag::EDIT, file, src, span, path, message, hint)
}

fn report(rule: Rule, file: &str, src: &str, span: Span, path: &str, message: &str, hint: &str) -> Report {
    let (line, col) = yaml::line_col(src, span.start);
    let (end_line, end_col) = yaml::line_col(src, span.end);
    let diagnostic = Diagnostic {
        code: rule.code,
        severity: rule.severity(),
        location: Location { file: file.into(), path: path.into(), line, col, end_line, end_col },
        message: message.into(),
        hint: hint.into(),
        requirement: rule.requirement,
        docs: rule.docs,
    };
    Report { tags: 0, commands: 0, diagnostics: vec![diagnostic] }
}

fn editable(file: &str) -> bool {
    let inside = !file.split('/').any(|part| part.is_empty() || part == "." || part == "..");
    in_package(file).is_none() && schema::is_yaml(file) && inside && FileKind::of(file).is_some_and(|kind| kind.editable)
}

fn from_package(package: &str) -> String {
    format!(
        "package '{package}' is not edited here: override the value on an instance, or write a type of your own that extends the package's"
    )
}

fn not_editable() -> String {
    let editable: Vec<&str> = FILES.iter().filter(|kind| kind.editable).map(|kind| kind.location.path()).collect();
    format!("only spec files under {} can be edited", schema::listed(&editable, "or"))
}

fn not_yaml() -> Refusal {
    (Span::default(), String::new(), "a mimic is edited as SVG, not as YAML".into())
}

pub fn edit_text(src: &str, edit: &Edit) -> Result<String, Refusal> {
    let value = match edit {
        Edit::Set { value, .. } | Edit::Add { value, .. } => Some(value),
        Edit::Remove { .. } => None,
        Edit::Mimic { .. } | Edit::NewMimic { .. } => return Err(not_yaml()),
    };
    if let Some(message) = value.and_then(refuse_value) {
        return Err((Span::default(), String::new(), message));
    }
    let (root, problems) = yaml::parse(src);
    if let Some(p) = problems.first() {
        return Err((p.span, p.path.clone(), format!("the file cannot be edited: {}", p.message)));
    }
    let at = |path: &[String]| path.join(".");
    let keep = |text: String| keeps_the_rest(root.as_ref(), &text, edit).map(|()| text);
    let text = match edit {
        Edit::Set { path, value, .. } => {
            let (parent, key) = last(path)?;
            if let Some(list) = list_at(root.as_ref(), parent) {
                return keep(set_item(src, list, key, value, &at(path))?);
            }
            let map = find(root.as_ref(), parent)?;
            match map.and_then(|m| entry(m, key)) {
                Some(e) => set(src, e, value, &at(path)),
                None => insert(src, root.as_ref(), map, key, value, &at(parent)),
            }
        }
        Edit::Add { path, key, value, .. } => {
            if let Some(list) = list_at(root.as_ref(), path) {
                return keep(insert_item(src, list, key, value, &at(path))?);
            }
            let map = find(root.as_ref(), path)?;
            if let Some(e) = map.and_then(|m| entry(m, key)) {
                let message = format!("'{key}' already exists; use set to change it");
                return Err((e.key_span, format!("{}.{key}", at(path)).trim_start_matches('.').into(), message));
            }
            insert(src, root.as_ref(), map, key, value, &at(path))
        }
        Edit::Remove { path, .. } => {
            let (parent, key) = last(path)?;
            if let Some(list) = list_at(root.as_ref(), parent) {
                return keep(remove_item(src, list, key, &at(path))?);
            }
            let map = find(root.as_ref(), parent)?.ok_or((Span::default(), at(path), format!("'{}' not found", at(path))))?;
            let i = map.entries().and_then(|es| es.iter().position(|e| &e.key == key));
            let i = i.ok_or((map.span, at(path), format!("'{}' not found", at(path))))?;
            let owner = parent.split_last().and_then(|(k, gp)| entry(find(root.as_ref(), gp).ok()??, k)).map(|e| e.key_span);
            remove(src, map, owner, i, &at(path))
        }
        Edit::Mimic { .. } | Edit::NewMimic { .. } => Err(not_yaml()),
    }?;
    keep(text)
}

fn shape(node: &Node) -> String {
    match &node.kind {
        Kind::Scalar { text, quoted } => format!("{quoted}:{text:?}"),
        Kind::Seq(items) => format!("[{}]", items.iter().map(shape).collect::<Vec<_>>().join(",")),
        Kind::Map(entries) => {
            format!("{{{}}}", entries.iter().map(|e| format!("{:?}={}", e.key, shape(&e.value))).collect::<Vec<_>>().join(","))
        }
    }
}

fn leaves(node: &Node, prefix: &[String], out: &mut Vec<(Vec<String>, String)>) {
    let entries = node.entries().unwrap_or_default().iter().map(|e| (e.key.clone(), &e.value));
    let items = node.items().unwrap_or_default().iter().enumerate().map(|(i, item)| (i.to_string(), item));
    for (step, child) in entries.chain(items) {
        let path: Vec<String> = prefix.iter().cloned().chain([step]).collect();
        if child.entries().is_some_and(|es| !es.is_empty()) || child.items().is_some_and(|items| !items.is_empty()) {
            leaves(child, &path, out);
        } else {
            out.push((path, shape(child)));
        }
    }
}

fn places(root: &Node) -> BTreeMap<Vec<String>, String> {
    let mut out = Vec::new();
    leaves(root, &[], &mut out);
    out.into_iter().collect()
}

fn reads_back(node: Option<&Node>, value: Option<&Value>) -> bool {
    match (node, value) {
        (None, None) => true,
        (Some(n), Some(Value::Text(text))) => n.kind == Kind::Scalar { text: text.clone(), quoted: needs_quotes(text) },
        (Some(n), Some(Value::Raw(text))) => n.kind == Kind::Scalar { text: text.clone(), quoted: false },
        (Some(n), Some(Value::Seq(items))) => n.items().is_some_and(|ns| ns.len() == items.len()),
        (Some(n), Some(Value::Map(entries))) => n.entries().is_some_and(|es| es.len() == entries.len()),
        _ => false,
    }
}

fn keeps_the_rest(before: Option<&Node>, text: &str, edit: &Edit) -> Result<(), Refusal> {
    let (changed, value) = match edit {
        Edit::Set { path, value, .. } => (path.clone(), Some(value)),
        Edit::Add { path, key, value, .. } => (path.iter().chain([key]).cloned().collect(), Some(value)),
        Edit::Remove { path, .. } => (path.clone(), None),
        Edit::Mimic { .. } | Edit::NewMimic { .. } => return Err(not_yaml()),
    };
    let refusal = |message: &str| (Span::default(), changed.join("."), message.to_string());
    let (after, problems) = yaml::parse(text);
    if !problems.is_empty() {
        return Err(refusal("the edit would leave the file outside IRON's YAML subset; check its indentation"));
    }
    let kept = before.map(places).unwrap_or_default();
    let now = after.as_ref().map(places).unwrap_or_default();
    let node = |path: &[String]| path.iter().try_fold(after.as_ref()?, |n, k| n.child(k));
    let moved_item = changed.split_last().and_then(|(step, list)| {
        let items = list_at(before, list)?.items()?.len();
        let shift: isize = match edit {
            Edit::Add { .. } => 1,
            Edit::Remove { .. } => -1,
            _ => 0,
        };
        Some((list, step.parse::<isize>().ok()?, shift, items))
    });
    let reads_back = match moved_item {
        Some((list, _, -1, items)) => node(list).and_then(Node::items).is_some_and(|left| left.len() + 1 == items),
        _ => reads_back(node(&changed), value),
    };
    if !reads_back {
        return Err(refusal("the edit would not read back as the value given; check the file's syntax around it"));
    }
    let now_at = |path: &[String]| -> Vec<String> {
        let mut path = path.to_vec();
        if let Some((list, index, shift, _)) = moved_item.filter(|(list, ..)| path.starts_with(list)) {
            let step = path.get(list.len()).and_then(|step| step.parse::<isize>().ok());
            if let Some(step) = step.filter(|step| *step >= index) {
                path[list.len()] = (step + shift).to_string();
            }
        }
        path
    };
    let replaced = |path: &[String]| path.starts_with(&changed) && !matches!((edit, moved_item), (Edit::Add { .. }, Some(_)));
    let moved = kept
        .iter()
        .filter(|(path, _)| !replaced(path) && !changed.starts_with(path))
        .any(|(path, before)| now.get(&now_at(path)) != Some(before));
    if moved {
        return Err(refusal("the edit would change entries it does not name; check the file's indentation"));
    }
    Ok(())
}

fn list_at<'n>(root: Option<&'n Node>, path: &[String]) -> Option<&'n Node> {
    path.iter().try_fold(root?, |node, step| node.child(step)).filter(|node| node.items().is_some())
}

fn item<'n>(list: &'n Node, step: &str, path: &str) -> Result<(usize, &'n Node), Refusal> {
    let items = list.items().unwrap_or_default();
    let index = step.parse::<usize>().ok().filter(|index| *index < items.len());
    let message = || format!("'{path}' not found; the list holds {} items, counted from 0", items.len());
    index.map(|index| (index, &items[index])).ok_or_else(|| (list.span, path.into(), message()))
}

fn set_item(src: &str, list: &Node, step: &str, value: &Value, path: &str) -> Result<String, Refusal> {
    let (_, item) = item(list, step, path)?;
    if !matches!(item.kind, Kind::Scalar { .. }) && !flow(src, item) {
        return Err((item.span, path.into(), format!("'{path}' holds a block; set its fields, or remove it and add the new value")));
    }
    Ok(splice(src, item.span, &inline(value)))
}

fn item_line(src: &str, item: &Node, path: &str) -> Result<usize, Refusal> {
    let start = item.span.start - column(src, item.span.start);
    if src[start..item.span.start].trim() == "-" {
        Ok(start)
    } else {
        Err((item.span, path.into(), format!("'{path}' does not start its own line")))
    }
}

fn insert_item(src: &str, list: &Node, step: &str, value: &Value, path: &str) -> Result<String, Refusal> {
    let items = list.items().unwrap_or_default();
    let refusal = |message: String| (list.span, format!("{path}.{step}"), message);
    let index = step.parse::<usize>().ok().filter(|index| *index <= items.len());
    let index = index.ok_or_else(|| refusal(format!("a new item takes a position from 0 to {}, not '{step}'", items.len())))?;
    let point = |at: usize| Span { start: at, end: at };
    let text = inline(value);
    if flow(src, list) {
        return Ok(match (items.get(index), items.last()) {
            (Some(next), _) => splice(src, point(next.span.start), &format!("{text}, ")),
            (None, Some(last)) => splice(src, point(last.span.end), &format!(", {text}")),
            (None, None) => splice(src, list.span, &format!("[{text}]")),
        });
    }
    let last = items.last().ok_or_else(|| refusal("cannot add to an empty block".into()))?;
    let neighbour = items.get(index).unwrap_or(last);
    let line = item_line(src, neighbour, path)?;
    let dash = src[line..].find('-').unwrap_or(0);
    let nl = line_break(src);
    let at = if index < items.len() { line } else { line_end(src, last.span) };
    let sep = if at == src.len() && !src.ends_with('\n') { nl } else { "" };
    Ok(splice(src, point(at), &format!("{sep}{}- {text}{nl}", &src[line..line + dash])))
}

fn remove_item(src: &str, list: &Node, step: &str, path: &str) -> Result<String, Refusal> {
    let (index, item) = item(list, step, path)?;
    let items = list.items().unwrap_or_default();
    if flow(src, list) {
        let span = match (index.checked_sub(1).map(|i| &items[i]), items.get(index + 1)) {
            (_, Some(next)) => Span { start: item.span.start, end: next.span.start },
            (Some(previous), None) => Span { start: previous.span.end, end: item.span.end },
            (None, None) => return Ok(splice(src, list.span, "[]")),
        };
        return Ok(splice(src, span, ""));
    }
    if items.len() == 1 {
        return Err((item.span, path.into(), format!("'{path}' is the only item; remove the whole list")));
    }
    let start = item_line(src, item, path)?;
    Ok(splice(src, Span { start, end: line_end(src, item.span) }, ""))
}

fn last(path: &[String]) -> Result<(&[String], &String), Refusal> {
    path.split_last().map(|(k, p)| (p, k)).ok_or((Span::default(), String::new(), "empty path".into()))
}

fn entry<'n>(map: &'n Node, key: &str) -> Option<&'n Entry> {
    map.entries()?.iter().find(|e| e.key == key)
}

fn find<'n>(root: Option<&'n Node>, path: &[String]) -> Result<Option<&'n Node>, Refusal> {
    let Some(mut node) = root else {
        return if path.is_empty() { Ok(None) } else { Err((Span::default(), path.join("."), format!("'{}' not found", path.join(".")))) };
    };
    for (i, key) in path.iter().enumerate() {
        let here = path[..=i].join(".");
        node = node.child(key).ok_or((node.span, here.clone(), format!("'{here}' not found")))?;
    }
    if node.entries().is_none() {
        return Err((node.span, path.join("."), format!("'{}' is not a mapping", path.join("."))));
    }
    Ok(Some(node))
}

fn flow(src: &str, n: &Node) -> bool {
    src[n.span.start..].starts_with(['{', '['])
}

fn set(src: &str, e: &Entry, value: &Value, path: &str) -> Result<String, Refusal> {
    if !matches!(e.value.kind, Kind::Scalar { .. }) && !flow(src, &e.value) {
        return Err((e.key_span, path.into(), format!("'{path}' holds a block; remove it and add the new value")));
    }
    if e.value.kind == (Kind::Scalar { text: String::new(), quoted: false }) && e.value.span.start == e.value.span.end {
        let after_key = &src[e.key_span.end..];
        let entry_end = after_key.find([',', '}', ']', '\n', '\r']).unwrap_or(after_key.len());
        let at = |offset: usize| Span { start: e.key_span.end + offset, end: e.key_span.end + offset };
        return Ok(match after_key[..entry_end].find(':') {
            Some(colon) => splice(src, at(colon + 1), &format!(" {}", inline(value))),
            None => splice(src, at(0), &format!(": {}", inline(value))),
        });
    }
    Ok(splice(src, e.value.span, &inline(value)))
}

fn insert(src: &str, root: Option<&Node>, map: Option<&Node>, key: &str, value: &Value, parent: &str) -> Result<String, Refusal> {
    let at = format!("{parent}.{key}").trim_start_matches('.').to_string();
    if let Some(message) = refuse_key(key) {
        return Err((map.map_or(Span::default(), |m| m.span), at, message));
    }
    let nl = if src.contains("\r\n") { "\r\n" } else { "\n" };
    let Some(map) = map else {
        let sep = if src.is_empty() || src.ends_with('\n') { "" } else { nl };
        return Ok(format!("{src}{sep}{}", block(key, value, 0, 2, nl)));
    };
    let entries = map.entries().unwrap_or_default();
    if flow(src, map) {
        return Ok(match entries.last() {
            Some(last) => {
                splice(src, Span { start: last.value.span.end, end: last.value.span.end }, &format!(", {key}: {}", inline(value)))
            }
            None => splice(src, map.span, &format!("{{ {key}: {} }}", inline(value))),
        });
    }
    append(src, root.unwrap_or(map), map, &[(key, value)], parent).map_err(|message| (map.span, at, message))
}

fn append<K: AsRef<str>>(src: &str, root: &Node, map: &Node, members: &[(K, &Value)], parent: &str) -> Result<String, String> {
    let nl = line_break(src);
    let entries = map.entries().unwrap_or_default();
    let (first, last) = entries.first().zip(entries.last()).ok_or("cannot add to an empty block")?;
    let (indent, step) = (column(src, first.key_span.start), step(src, root));
    let end = line_end(src, last.value.span);
    let mut text = if end == src.len() && !src.ends_with('\n') { nl.to_string() } else { String::new() };
    for (key, value) in members {
        let key = key.as_ref();
        text.push_str(&if parent == INSTANCES { line_of(key, value, indent, nl) } else { block(key, value, indent, step, nl) });
    }
    Ok(splice(src, Span { start: end, end }, &text))
}

fn line_break(src: &str) -> &'static str {
    if src.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

fn remove(src: &str, map: &Node, owner: Option<Span>, i: usize, path: &str) -> Result<String, Refusal> {
    let entries = map.entries().unwrap_or_default();
    let e = &entries[i];
    if flow(src, map) {
        let span = match (i.checked_sub(1).map(|p| &entries[p]), entries.get(i + 1)) {
            (_, Some(next)) => Span { start: e.key_span.start, end: next.key_span.start },
            (Some(prev), None) => Span { start: prev.value.span.end, end: e.value.span.end },
            (None, None) => return Ok(splice(src, map.span, "{}")),
        };
        return Ok(splice(src, span, ""));
    }
    let start = e.key_span.start - column(src, e.key_span.start);
    if !src[start..e.key_span.start].trim().is_empty() {
        return Err((e.key_span, path.into(), format!("'{path}' does not start its own line")));
    }
    let text = splice(src, Span { start, end: line_end(src, e.value.span) }, "");
    match owner.filter(|_| entries.len() == 1) {
        Some(key) => {
            let colon = key.end + text[key.end..].find(':').unwrap_or(0) + 1;
            Ok(splice(&text, Span { start: colon, end: colon }, " {}"))
        }
        None => Ok(text),
    }
}

fn splice(src: &str, span: Span, with: &str) -> String {
    format!("{}{with}{}", &src[..span.start], &src[span.end..])
}

fn column(src: &str, offset: usize) -> usize {
    offset - src[..offset].rfind('\n').map_or(0, |i| i + 1)
}

fn line_end(src: &str, span: Span) -> usize {
    let last = src[..span.end].trim_end().len().max(span.start);
    src[last..].find('\n').map_or(src.len(), |i| last + i + 1)
}

fn step(src: &str, root: &Node) -> usize {
    let nested =
        root.entries().unwrap_or_default().iter().map(|e| &e.value).find(|v| v.entries().is_some_and(|es| !es.is_empty()) && !flow(src, v));
    nested.and_then(Node::entries).and_then(<[Entry]>::first).map_or(2, |e| column(src, e.key_span.start)).max(1)
}

fn block(key: &str, value: &Value, indent: usize, step: usize, nl: &str) -> String {
    match value {
        Value::Map(entries) if !entries.is_empty() => {
            let one_per_line = key == INSTANCES;
            let entry = |m: &Member| {
                if one_per_line {
                    line_of(&m.key, &m.value, indent + step, nl)
                } else {
                    block(&m.key, &m.value, indent + step, step, nl)
                }
            };
            let body: String = entries.iter().map(entry).collect();
            format!("{:indent$}{key}:{nl}{body}", "")
        }
        _ => line_of(key, value, indent, nl),
    }
}

fn line_of(key: &str, value: &Value, indent: usize, nl: &str) -> String {
    format!("{:indent$}{key}: {}{nl}", "", inline(value))
}

#[must_use]
pub fn render(entries: &[Member]) -> String {
    entries.iter().map(|m| block(&m.key, &m.value, 0, 2, "\n")).collect()
}

#[must_use]
pub fn inline(value: &Value) -> String {
    match value {
        Value::Raw(text) => text.clone(),
        Value::Text(text) if needs_quotes(text) => quote(text),
        Value::Text(text) => text.clone(),
        Value::Seq(items) => format!("[{}]", items.iter().map(inline).collect::<Vec<_>>().join(", ")),
        Value::Map(entries) if entries.is_empty() => "{}".into(),
        Value::Map(entries) => {
            format!("{{ {} }}", entries.iter().map(|m| format!("{}: {}", m.key, inline(&m.value))).collect::<Vec<_>>().join(", "))
        }
    }
}

fn refuse_key(key: &str) -> Option<String> {
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    (key.is_empty() || key.starts_with('-') || !key.chars().all(word)).then(|| format!("'{key}' cannot be a key"))
}

fn refuse_value(value: &Value) -> Option<String> {
    match value {
        Value::Raw(text) => {
            let (root, problems) = yaml::parse(&format!("k: {text}\n"));
            let plain =
                root.as_ref().and_then(|r| r.get("k")).is_some_and(|n| n.kind == Kind::Scalar { text: text.clone(), quoted: false });
            let structural = text.contains([',', '[', ']', '{', '}', '\n', '\r'])
                || text.contains(": ")
                || text.contains(" #")
                || text.ends_with(':')
                || text.starts_with(['?', ':', '#', '&', '*', '!', '|', '>', '\'', '"', '%', '@', '`'])
                || text == "-"
                || text.starts_with("- ");
            (text.is_empty() || structural || !problems.is_empty() || !plain).then(|| format!("'{text}' is not a single plain scalar"))
        }
        Value::Text(_) => None,
        Value::Seq(items) => items.iter().find_map(refuse_value),
        Value::Map(entries) => entries.iter().find_map(|m| refuse_key(&m.key).or_else(|| refuse_value(&m.value))),
    }
}

fn needs_quotes(text: &str) -> bool {
    let words = ["true", "false", "null", "~", "yes", "no", "on", "off", "y", "n"];
    text.is_empty()
        || text != text.trim()
        || text.starts_with(['-', '?', ':', ',', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '\'', '"', '%', '@', '`'])
        || text.contains([',', '[', ']', '{', '}'])
        || text.contains(": ")
        || text.contains(" #")
        || text.ends_with(':')
        || text.chars().any(char::is_control)
        || words.contains(&text.to_ascii_lowercase().as_str())
        || text.parse::<f64>().is_ok()
        || text.strip_prefix("0x").is_some_and(|h| u64::from_str_radix(h, 16).is_ok())
        || is_yaml11_sexagesimal(text)
}

fn is_yaml11_sexagesimal(text: &str) -> bool {
    text.contains(':') && text.split(':').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

fn quote(text: &str) -> String {
    let mut out = String::from('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_of_a_file() {
        let src = "a:\n  x: 1";
        let edit = Edit::Add { file: String::new(), path: path("a"), key: "y".into(), value: Value::Raw("2".into()) };
        assert_eq!(edit_text(src, &edit).unwrap(), "a:\n  x: 1\n  y: 2\n");
        let nested = Value::Map(vec![Member::new("bad key: x", Value::Raw("1".into()))]);
        let edit = Edit::Add { file: String::new(), path: path("a"), key: "y".into(), value: nested };
        assert!(edit_text(src, &edit).unwrap_err().2.contains("cannot be a key"));
        let edit = Edit::Set { file: String::new(), path: path("a.x"), value: Value::Raw("3".into()) };
        assert!(edit_text("a:\n  x: &n 1\n", &edit).unwrap_err().2.contains("cannot be edited"));
    }

    #[test]
    fn review_findings_stay_fixed() {
        let set = |at: &str, value: Value| Edit::Set { file: String::new(), path: path(at), value };
        let add = |at: &str, key: &str, value: Value| Edit::Add { file: String::new(), path: path(at), key: key.into(), value };
        let raw = |t: &str| Value::Raw(t.into());
        assert_eq!(edit_text("a:\n  x:\n  y: 1\n", &set("a.x", raw("5"))).unwrap(), "a:\n  x: 5\n  y: 1\n");
        assert_eq!(edit_text("a:\n  x: # c\n", &set("a.x", raw("5"))).unwrap(), "a:\n  x: 5 # c\n");
        for injected in ["1\n  evil: 2", "1 # x", "a: b", "", "[1"] {
            assert!(edit_text("a:\n  x: 1\n", &set("a.x", raw(injected))).unwrap_err().2.contains("plain scalar"), "{injected:?}");
        }
        let nested = Value::Map(vec![Member::new("p, q", raw("1"))]);
        assert!(edit_text("a:\n  x: 1\n", &set("a.x", nested)).unwrap_err().2.contains("cannot be a key"));
        assert_eq!(
            edit_text("a:\r\n  x: 1\r\n", &add("a", "y", Value::Map(vec![Member::new("k", raw("1"))]))).unwrap(),
            "a:\r\n  x: 1\r\n  y:\r\n    k: 1\r\n"
        );
        assert_eq!(
            edit_text("version: 1\na:\n    x: 1\n", &add("a", "y", Value::Map(vec![Member::new("k", raw("1"))]))).unwrap(),
            "version: 1\na:\n    x: 1\n    y:\n        k: 1\n"
        );
        let files = Files::new();
        for file in ["notes.txt", "config/tags/a.yml.bak", "../etc/x.yaml", "config/tags/../../x.yaml", "/config/tags/a.yaml"] {
            let edit = Edit::Add { file: file.into(), path: vec![], key: "k".into(), value: raw("1") };
            assert_eq!(apply(&files, &[edit]).unwrap_err().diagnostics[0].code, "IRON-E070", "{file}");
        }
    }

    #[test]
    fn req_cfg_007_fuzz_set_of_a_valueless_flow_key_stays_in_its_entry() {
        let set = |at: &str, text: &str| Edit::Set { file: String::new(), path: path(at), value: Value::Text(text.into()) };
        let src = "a:\n  t: { source: \"sim://sine:0:10:60s\", typ\", type: xg unit, range: [0, 10] }\n";
        let want = "a:\n  t: { source: \"sim://sine:0:10:60s\", typ\": \"7\", type: xg unit, range: [0, 10] }\n";
        assert_eq!(edit_text(src, &set("a.t.typ\"", "7")).unwrap(), want);
        assert_eq!(edit_text("a: { x, y: 1 }\n", &set("a.x", "b")).unwrap(), "a: { x: b, y: 1 }\n");
        assert_eq!(edit_text("a: [{ x }]\nb: { x }\n", &set("b.x", "c")).unwrap(), "a: [{ x }]\nb: { x: c }\n");
    }

    #[test]
    fn req_cfg_007_fuzz_a_file_that_is_not_well_formed_is_not_edited() {
        let sources = [
            ("line_1:\n  t_101_pt:\n    source: modbus://plc_01/discrete/0\n  g type: bool\n    signal: dry-contact\n", "line_1.g type", 5),
            ("a:\n  x: : int16, range: [0, 1] }\n", "a.x", 2),
            ("a:\n  3000 sour cezs\"is://\u{fffd}mine:0:10:60s\"y ,tpe: floa\u{4}\0\u{1}limit\u{1}\u{6}x10\0plc_01:*  host: 10.somece: modbus://plc_01\0c_01:\n \u{fffd}host32&, unit: m, rangt: 10.0.0.1\ne: [0, 10] m\n", "a", 2),
        ];
        for (src, at, line) in sources {
            let (root, problems) = yaml::parse(src);
            assert!(root.is_none() && problems.iter().all(|p| p.syntax), "{problems:?}");
            assert_eq!(yaml::line_col(src, problems[0].span.start).0, line, "{problems:?}");
            for edit in [
                Edit::Remove { file: String::new(), path: path(at) },
                Edit::Set { file: String::new(), path: path(at), value: Value::Text("7".into()) },
            ] {
                assert!(edit_text(src, &edit).is_err(), "{src:?}");
            }
        }
    }

    #[test]
    fn req_cfg_007_entries_added_together_are_written_as_if_added_one_by_one() {
        let add =
            |at: &str, key: &str, value: Value| Edit::Add { file: "config/tags/a.yaml".into(), path: path(at), key: key.into(), value };
        let tag = |unit: &str| Value::Map(vec![Member::new("unit", Value::Text(unit.into())), Member::new("range", Value::Seq(vec![]))]);
        let sources = [
            "a:\n  x: 1\nb:\n  y: 2 # last",
            "a:\n    x: { p: 1 } # c\n\n# b is next\nb:\n    y: 2\n",
            "a:\r\n  x: 1\r\nb: 2\r\n",
            "a: { x: 1 }\n",
            "a: {}\n",
            "a:\n",
            "a: [1]\n",
            "a:\n  x: 1\n   z: 1\n",
            "",
        ];
        let batches = [
            vec![add("a", "n", tag("m")), add("a", "o", tag("a: b")), add("a", "p", Value::Raw("5".into()))],
            vec![add("a", "n", tag("m")), add("a", "n", tag("m"))],
            vec![add("a", "n", tag("m")), add("a", "x", tag("m"))],
            vec![add("a", "n", tag("m")), add("a", "bad key: x", tag("m"))],
            vec![add("a", "n", tag("m")), add("a", "o", Value::Raw("[1".into()))],
            vec![add("", "c", Value::Map(vec![Member::new("n", tag("m"))])), add("c", "o", tag("m")), add("c", "p", tag("m"))],
            vec![
                add("", INSTANCES, Value::Map(vec![Member::new("i", tag("m"))])),
                add(INSTANCES, "j", tag("m")),
                add(INSTANCES, "k", tag("m")),
            ],
        ];
        for src in sources {
            for batch in &batches {
                let files = Files::from([("config/tags/a.yaml".to_string(), src.to_string())]);
                let together = apply_unchecked(&files, batch).map_err(|report| report.diagnostics);
                let one_by_one = batch.iter().try_fold(files.clone(), |files, edit| {
                    let changed = apply_unchecked(&files, std::slice::from_ref(edit)).map_err(|report| report.diagnostics)?;
                    Ok(files.into_iter().chain(changed).collect())
                });
                assert_eq!(together, one_by_one, "{src:?} {batch:?}");
            }
        }
        let files = Files::from([("config/tags/a.yaml".to_string(), sources[0].to_string())]);
        assert!(additions(&files, &batches[0]).is_some_and(|(_, taken)| taken == 3), "a batch is one step");
    }

    #[test]
    fn text_reads_back_as_the_same_string() {
        for text in ["°C", "%RH", "Tank high", "a: b", "x #y", "5", "0x10", "true", "", " pad", "say \"hi\"", "a,b", "5s", "back\\slash"] {
            let src = format!("k: {}\n", inline(&Value::Text(text.into())));
            let (root, problems) = yaml::parse(&src);
            assert_eq!(problems, vec![], "{src:?}");
            let root = root.unwrap();
            let node = root.get("k").unwrap();
            assert_eq!(node.as_str(), Some(text), "{src:?}");
            assert!(node.as_f64().is_none() && node.as_bool().is_none(), "{src:?}");
        }
    }
}
