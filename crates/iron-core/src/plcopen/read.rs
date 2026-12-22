use super::parts::key_of;
use super::{difference, single, vendor, write, Incoming, GLOBALS, NAMESPACES, OF_THE_CONFIGURATION, PLAIN_TEXT};
use crate::plc::{diagnostic, span};
use iron_config::diag::{Diagnostic, Rule, PLC_NOT_CARRIED};
use iron_logic::outline::{self, Content, Initial, Instance, Kind, Scope, Section, Storage, Task, Type, Variable};
use iron_logic::SOURCE_BYTES;
use roxmltree::{Document, Node, ParsingOptions};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_BYTES: usize = 16 << 20;
const MAX_NODES: u32 = 1_000_000;
const MAX_DEPTH: usize = 64;
const MAX_TAG_BYTES: usize = 8 << 10;
const MAX_ATTRIBUTES: usize = 64;
const MAX_PREFIXES: usize = 16;
pub const MAX_NAMED: usize = 100;
const OF_THE_VISUALIZATION: [&str; 2] = ["visuelems.visu_prg", "alarmmanager.alarm_prg"];
const STAYS_IN_THE_TOOL: &str = "It stays in the PLC tool's project; IRON keeps the program's text only.";
const HOW_TO_CARRY: &str = "Rewrite it in Structured Text in the PLC tool and export again, or leave this object out of the export.";
const LEAVE_OUT_THE_UNUSED: &str = "Leave out the blocks and libraries the program does not use.";
const TAKE_THE_ORIGINAL: &str = "Export the file from the PLC tool again, with Project > Export PLCopenXML.";

pub struct Blocked {
    pub kind: Kind,
    pub key: String,
    pub what: String,
    pub provides: BTreeSet<String>,
    pub reasons: Vec<Refusal>,
}

pub struct Refusal {
    pub at: usize,
    pub message: String,
    pub hint: &'static str,
}

struct List<'a, 'i> {
    name: String,
    nodes: Vec<Node<'a, 'i>>,
}

pub struct Arrived {
    pub objects: Vec<Incoming>,
    pub blocked: Vec<Blocked>,
    pub tasks: Vec<Task>,
    pub globals: Vec<Section>,
    pub application: Option<(String, String)>,
    pub diagnostics: Vec<Diagnostic>,
}

struct Reader<'a> {
    refusals: Vec<(Option<usize>, Refusal)>,
    object: Option<usize>,
    file: &'a str,
    text: &'a str,
    arrived: Arrived,
    left_behind: BTreeMap<String, (usize, usize)>,
    source_bytes: usize,
    attributes_kept: BTreeSet<String>,
}

fn too_much(text: &str) -> Option<(usize, String)> {
    if text.len() > MAX_BYTES {
        return Some((0, format!("the file is larger than {} MB", MAX_BYTES >> 20)));
    }
    let bytes = text.as_bytes();
    let (mut at, mut depth, mut prefixes) = (0, 0_usize, 0);
    while let Some(start) = text[at..].find('<').map(|found| at + found) {
        let rest = &text[start..];
        let skipped = [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")].into_iter().find(|(open, _)| rest.starts_with(open));
        if let Some((_, close)) = skipped {
            at = start + rest.find(close)? + close.len();
            continue;
        }
        let (mut quote, mut values) = (None, 0);
        let end = bytes[start..].iter().position(|b| match (quote, *b) {
            (None, b'>') => true,
            (None, b'"' | b'\'') => {
                quote = Some(*b);
                values += 1;
                false
            }
            (Some(open), b) => {
                quote = Some(open).filter(|open| *open != b);
                false
            }
            _ => false,
        })?;
        if end > MAX_TAG_BYTES {
            return Some((start, format!("one tag is longer than {} KB", MAX_TAG_BYTES >> 10)));
        }
        if values > MAX_ATTRIBUTES {
            return Some((start, format!("one tag has more than {MAX_ATTRIBUTES} attributes")));
        }
        prefixes += rest[..end].matches("xmlns:").count();
        if prefixes > MAX_PREFIXES {
            return Some((start, format!("the file declares more than {MAX_PREFIXES} namespace prefixes")));
        }
        if rest.starts_with("</") {
            depth = depth.saturating_sub(1);
        } else if bytes[start + end - 1] != b'/' {
            depth += 1;
        }
        if depth > MAX_DEPTH {
            return Some((start, format!("elements nest more than {MAX_DEPTH} deep")));
        }
        at = start + end + 1;
    }
    None
}

pub fn read(file: &str, text: &str) -> Arrived {
    let arrived = Arrived {
        objects: Vec::new(),
        blocked: Vec::new(),
        tasks: Vec::new(),
        globals: Vec::new(),
        application: None,
        diagnostics: Vec::new(),
    };
    let mut reader = Reader {
        refusals: Vec::new(),
        object: None,
        file,
        text,
        arrived,
        left_behind: BTreeMap::new(),
        source_bytes: 0,
        attributes_kept: BTreeSet::new(),
    };
    if let Some((at, said)) = too_much(text) {
        reader.refuse_at(at, said, TAKE_THE_ORIGINAL);
        return reader.named();
    }
    let options = ParsingOptions { nodes_limit: MAX_NODES, ..ParsingOptions::default() };
    match Document::parse_with_options(text, options) {
        Ok(document) => reader.project(document.root_element()),
        Err(roxmltree::Error::DtdDetected) => {
            let at = text.find("<!DOCTYPE").unwrap_or(0);
            reader.refuse_at(at, "the file declares a document type, which can define entities".to_string(), TAKE_THE_ORIGINAL);
        }
        Err(e) => {
            let (row, col) = (e.pos().row as usize, e.pos().col as usize);
            let line_start: usize = text.split_inclusive('\n').take(row.saturating_sub(1)).map(str::len).sum();
            let line = &text[line_start..];
            let within = line.char_indices().nth(col.saturating_sub(1)).map_or(0, |(at, _)| at);
            reader.refuse_at(line_start + within, format!("the file is not well-formed XML: {e}"), TAKE_THE_ORIGINAL);
        }
    }
    reader.named()
}

fn elements<'a, 'i>(node: Node<'a, 'i>) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(Node::is_element)
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    elements(node).find(|n| n.tag_name().name() == name)
}

fn name_of(node: Node) -> String {
    node.attribute("name").unwrap_or_default().to_string()
}

fn vendor_kind<'a>(node: Node<'a, '_>) -> &'a str {
    node.attribute("name").and_then(|name| name.rsplit('/').next()).unwrap_or_default()
}

fn plain_text(node: Node) -> Option<String> {
    let own = elements(node).filter(|n| n.tag_name().name() == "addData");
    let of_its_sections = child(node, "interface").into_iter().flat_map(|n| n.descendants());
    let data = own.flat_map(elements).chain(of_its_sections).find(|n| n.attribute("name") == Some(&vendor(PLAIN_TEXT)))?;
    Some(written(child(data, "InterfaceAsPlainText")?))
}

fn text_of(node: Node) -> String {
    node.descendants().filter(Node::is_text).filter_map(|n| n.text()).collect()
}

fn written(node: Node) -> String {
    text_of(child(node, "xhtml").unwrap_or(node))
}

fn documentation(node: Node) -> Vec<String> {
    let texts = node.descendants().filter(|n| n.tag_name().name() == "documentation").map(text_of);
    texts.map(|text| text.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|text| !text.is_empty()).collect()
}

impl Reader<'_> {
    fn refuse_at(&mut self, at: usize, message: String, hint: &'static str) {
        self.refusals.push((self.object, Refusal { at, message, hint }));
    }

    fn refuse(&mut self, node: Node, message: String) {
        self.refuse_at(node.range().start, message, HOW_TO_CARRY);
    }

    fn unknown(&mut self, node: Node, inside: &str) {
        self.refuse(node, format!("IRON does not carry <{}> of {inside}", node.tag_name().name()));
    }

    fn leave(&mut self, node: Node, what: String) {
        self.left_behind.entry(what).or_insert((node.range().start, 0)).1 += 1;
    }

    fn named(mut self) -> Arrived {
        let (refusals, left_behind) = (std::mem::take(&mut self.refusals), std::mem::take(&mut self.left_behind));
        let mut hard = Vec::new();
        for (of, refusal) in refusals {
            match of {
                Some(of) => self.arrived.blocked[of].reasons.push(refusal),
                None => hard.push(refusal),
            }
        }
        self.arrived.blocked.retain(|object| !object.reasons.is_empty());
        self.arrived.diagnostics.extend(super::parts::refusals(self.file, self.text, &hard.iter().collect::<Vec<_>>()));
        let left = left_behind.len();
        for (what, (at, count)) in left_behind.into_iter().take(MAX_NAMED) {
            let times = if count > 1 { format!(" ({count} times)") } else { String::new() };
            self.say(PLC_NOT_CARRIED, at, format!("not carried into the project: {what}{times}"), STAYS_IN_THE_TOOL);
        }
        if left > MAX_NAMED {
            self.say(PLC_NOT_CARRIED, 0, format!("not carried into the project: {} more things", left - MAX_NAMED), STAYS_IN_THE_TOOL);
        }
        self.arrived
    }

    fn say(&mut self, rule: Rule, at: usize, message: String, hint: &str) {
        self.arrived.diagnostics.push(diagnostic(rule, span(self.file, self.text, "", at, at), message, hint.to_string()));
    }

    fn project(&mut self, root: Node) {
        let known = root.tag_name().namespace().is_some_and(|ns| NAMESPACES.contains(&ns));
        if root.tag_name().name() != "project" || !known {
            self.refuse_at(root.range().start, "this is not a PLCopen TC6 XML 2.0 file".to_string(), TAKE_THE_ORIGINAL);
            return;
        }
        let mut lists: BTreeMap<String, List> = BTreeMap::new();
        for node in root.descendants().filter(|n| n.tag_name().name() == "globalVars") {
            let name = name_of(node);
            if name.contains(OF_THE_CONFIGURATION) || !outline::is_name(&name) {
                continue;
            }
            lists.entry(name.to_ascii_lowercase()).or_insert_with(|| List { name, nodes: Vec::new() }).nodes.push(node);
        }
        lists.values().for_each(|list| self.list(list));
        for node in elements(root) {
            match node.tag_name().name() {
                "fileHeader" => {}
                "contentHeader" => {
                    if child(node, "Comment").is_some_and(|comment| !text_of(comment).trim().is_empty()) {
                        self.leave(node, "the project's comment".to_string());
                    }
                    self.additions(node, "the project");
                }
                "types" => elements(node).flat_map(elements).for_each(|node| self.declared(node)),
                "instances" => elements(node).flat_map(elements).for_each(|node| self.configuration(node)),
                "addData" => elements(node).for_each(|data| self.addition(data, "the project")),
                "documentation" => self.leave(node, "the project's documentation".to_string()),
                _ => self.unknown(node, "the project"),
            }
        }
    }

    fn declared(&mut self, node: Node) {
        match node.tag_name().name() {
            "dataType" => self.about(Kind::Type, &name_of(node), &[node], |reader| reader.data_type(node)),
            "pou" => {
                let kind = match node.attribute("pouType") {
                    Some("function") => Kind::Function,
                    Some("functionBlock") => Kind::FunctionBlock,
                    _ => Kind::Program,
                };
                self.about(kind, &name_of(node), &[node], |reader| reader.unit(node));
            }
            _ => self.unknown(node, "the project"),
        }
    }

    fn about(&mut self, kind: Kind, name: &str, nodes: &[Node], read: impl FnOnce(&mut Self)) {
        let provided = match kind {
            Kind::Type => "value",
            Kind::Globals => "variable",
            _ => "",
        };
        let inner = nodes.iter().flat_map(|node| node.descendants()).filter(|n| n.tag_name().name() == provided);
        let provides = inner.filter_map(|n| n.attribute("name")).chain([name]).map(str::to_ascii_lowercase).collect();
        self.object = Some(self.arrived.blocked.len());
        self.arrived.blocked.push(Blocked {
            kind,
            key: key_of(kind, name),
            what: format!("{} {name}", kind.keyword()),
            provides,
            reasons: Vec::new(),
        });
        read(self);
        self.object = None;
    }

    fn configuration(&mut self, node: Node) {
        let name = name_of(node);
        for part in elements(node) {
            match part.tag_name().name() {
                "resource" => self.resource(part, &name),
                "globalVars" => self.globals(part),
                "addData" => elements(part).for_each(|data| self.addition(data, &format!("the configuration {name}"))),
                "documentation" => self.leave(part, format!("the documentation of the configuration {name}")),
                _ => self.unknown(part, &format!("the configuration {name}")),
            }
        }
    }

    fn resource(&mut self, node: Node, configuration: &str) {
        let name = name_of(node);
        for part in elements(node) {
            match part.tag_name().name() {
                "task" => {
                    self.arrived.application.get_or_insert_with(|| (configuration.to_string(), name.clone()));
                    self.task(part);
                }
                "globalVars" => self.globals(part),
                "addData" => elements(part).for_each(|data| self.addition(data, &format!("the application {name}"))),
                "documentation" => self.leave(part, format!("the documentation of the application {name}")),
                _ => self.unknown(part, &format!("the application {name}")),
            }
        }
    }

    fn additions(&mut self, node: Node, owner: &str) {
        elements(node).filter(|n| n.tag_name().name() == "addData").flat_map(elements).for_each(|data| self.addition(data, owner));
    }

    fn addition(&mut self, data: Node, owner: &str) {
        let kind = vendor_kind(data);
        match kind {
            "datatype" | "pou" => elements(data).for_each(|node| self.declared(node)),
            GLOBALS => elements(data).for_each(|node| self.globals(node)),
            "application" => elements(data).for_each(|node| self.resource(node, "")),
            _ if data.attribute("handleUnknown") == Some("discard") => {
                self.leave(data, format!("{kind}, which the PLC tool marks as safe to discard"));
            }
            "projectinformation" | "buildproperties" => self.leave(data, format!("{kind} of {owner}")),
            "libraries" => {
                let names: Vec<&str> =
                    data.descendants().filter(|n| n.tag_name().name() == "Library").filter_map(|n| n.attribute("Name")).collect();
                self.leave(data, format!("the libraries {}", names.join("; ")));
            }
            _ => self.leave(data, format!("the vendor data \"{kind}\" of {owner}")),
        }
    }

    fn part_additions(&mut self, node: Node, owner: &str) {
        for data in elements(node).filter(|n| n.tag_name().name() == "addData").flat_map(elements) {
            match vendor_kind(data) {
                PLAIN_TEXT => {}
                kind if data.attribute("handleUnknown") == Some("discard") => {
                    self.leave(data, format!("{kind}, which the PLC tool marks as safe to discard"));
                }
                "attributes" => {
                    let names = data.descendants().filter_map(|n| n.attribute("Name"));
                    let lost: Vec<&str> = names.filter(|name| !self.attributes_kept.contains(&name.to_ascii_lowercase())).collect();
                    if !lost.is_empty() {
                        self.leave(data, format!("the pragma {} of {owner}", lost.join(", ")));
                    }
                }
                kind @ "enumvaluedocumentation" => self.leave(data, format!("{kind}: the comments on the values of {owner}")),
                "method" | "property" => {
                    let member = elements(data).next().and_then(|n| n.attribute("Name").or(n.attribute("name"))).unwrap_or_default();
                    self.refuse(
                        data,
                        format!("the {} {member} of {owner} cannot be carried: IRON's programs have none", vendor_kind(data)),
                    );
                }
                kind => self.refuse(data, format!("IRON does not carry the vendor data \"{kind}\" of {owner}")),
            }
        }
    }

    fn arrive(&mut self, nodes: &[Node], kind: Kind, name: &str, structure: Content, plain: Option<&str>, body: &str) {
        let [node, ..] = nodes else { return };
        let node = *node;
        let written_out = plain.is_none().then(|| outline::declaration(kind, name, &structure));
        let declaration = plain.or(written_out.as_deref()).unwrap_or_default();
        let before = self.source_bytes;
        self.source_bytes += declaration.len() + body.len();
        if self.source_bytes > SOURCE_BYTES {
            if before <= SOURCE_BYTES {
                let said = format!("the program is larger than {} MB of source here", SOURCE_BYTES >> 20);
                self.refusals.push((None, Refusal { at: node.range().start, message: said, hint: LEAVE_OUT_THE_UNUSED }));
            }
            return;
        }
        let mut text = declaration.to_string();
        if !matches!(kind, Kind::Type | Kind::Globals) {
            let line = |text: &mut String| text.extend((!text.is_empty() && !text.ends_with('\n')).then_some('\n'));
            line(&mut text);
            text.push_str(body);
            line(&mut text);
            text.push_str(&format!("END_{}\n", kind.keyword()));
        }
        match single(&format!("{name}.st"), &text) {
            Ok((object, comment_outside)) if object.kind == kind && object.name.eq_ignore_ascii_case(name) => {
                if let Some(part) = plain.and_then(|_| difference(&structure, &object.content)) {
                    let what = format!("{} {name}", kind.keyword());
                    let said = format!("the structure and the plain text of {what} disagree about {part}");
                    return self.refuse_at(node.range().start, said, TAKE_THE_ORIGINAL);
                }
                let told = if matches!(kind, Kind::Type | Kind::Globals) { Some(node) } else { child(node, "interface") };
                let comments = told.filter(|_| plain.is_none()).map(documentation).unwrap_or_default();
                self.arrived.objects.push(Incoming {
                    at: node.range().start,
                    object,
                    text,
                    plain: plain.is_some(),
                    comments,
                    comment_outside,
                });
            }
            Ok((object, _)) => {
                let said = format!("the text of {name} declares {} {} instead", object.kind.keyword(), object.name);
                self.refuse(node, said);
            }
            Err((line, said)) => self.refuse(node, format!("{name}, line {line} of its text: {said}")),
        }
    }

    fn data_type(&mut self, node: Node) {
        let name = name_of(node);
        let owner = format!("the type {name}");
        let known = ["baseType", "initialValue", "addData", "documentation"];
        elements(node).filter(|n| !known.contains(&n.tag_name().name())).for_each(|n| self.unknown(n, &owner));
        let plain = plain_text(node);
        self.attributes_kept = plain.as_deref().map(outline::attributes).unwrap_or_default();
        let refused = self.refusals.len();
        self.part_additions(node, &owner);
        let initial = child(node, "initialValue").and_then(|value| self.initial(value, &owner));
        let ty = child(node, "baseType").and_then(|ty| self.ty(ty, &owner));
        match ty {
            Some(ty) if self.refusals.len() == refused => {
                self.arrive(&[node], Kind::Type, &name, Content::Type { ty, initial }, plain.as_deref(), "");
            }
            _ if self.refusals.len() > refused => {}
            _ => self.refuse(node, format!("{owner} has no declaration IRON can carry")),
        }
    }

    fn unit(&mut self, node: Node) {
        let name = name_of(node);
        let kind = match node.attribute("pouType") {
            Some("function") => Kind::Function,
            Some("functionBlock") => Kind::FunctionBlock,
            Some("program") => Kind::Program,
            other => return self.refuse(node, format!("{name} has the unknown kind {:?}", other.unwrap_or_default())),
        };
        let owner = format!("{} {name}", kind.keyword());
        let refused = self.refusals.len();
        let plain = plain_text(node);
        self.attributes_kept = plain.as_deref().map(outline::attributes).unwrap_or_default();
        self.part_additions(node, &owner);
        let mut interface = None;
        let mut body = None;
        for part in elements(node) {
            match part.tag_name().name() {
                "interface" if interface.is_none() => interface = Some(self.interface(part, &owner)),
                "interface" => self.refuse(part, format!("{owner} has more than one interface")),
                "addData" => {}
                "documentation" => self.leave(part, format!("the documentation of {owner}")),
                "actions" | "transitions" if elements(part).next().is_none() => {}
                "body" if body.is_none() => body = self.body(part, &owner),
                "body" => self.refuse(part, format!("{owner} has more than one body")),
                other => self.refuse(part, format!("the {other} of {owner} cannot be carried: IRON's programs have none")),
            }
        }
        if self.refusals.len() == refused {
            let (returns, sections) = interface.unwrap_or_default();
            self.arrive(&[node], kind, &name, Content::Unit { returns, sections }, plain.as_deref(), &body.unwrap_or_default());
        }
    }

    fn body(&mut self, node: Node, owner: &str) -> Option<String> {
        let mut found = None;
        for part in elements(node) {
            match part.tag_name().name() {
                "ST" => match elements(part)
                    .enumerate()
                    .find(|(n, part)| *n > 0 || part.tag_name().name() != "xhtml" || elements(*part).next().is_some())
                {
                    Some((_, marked_up)) => {
                        self.refuse(marked_up, format!("the body of {owner} is marked-up text, not plain Structured Text"))
                    }
                    None => found = Some(written(part)),
                },
                "LD" | "FBD" | "SFC" | "IL" => {
                    self.refuse(part, format!("the body of {owner} is written in {}, not in Structured Text", part.tag_name().name()));
                }
                "addData" => self.part_additions(node, &format!("the body of {owner}")),
                "documentation" => self.leave(part, format!("the documentation of the body of {owner}")),
                _ => self.unknown(part, &format!("the body of {owner}")),
            }
        }
        found
    }

    fn interface(&mut self, node: Node, owner: &str) -> (Option<Type>, Vec<Section>) {
        let (mut returns, mut sections) = (None, Vec::new());
        self.part_additions(node, owner);
        for part in elements(node) {
            let name = part.tag_name().name();
            if let Some(scope) = Scope::ALL.into_iter().find(|scope| write::element(*scope) == name) {
                sections.extend(self.section(part, scope, owner));
                continue;
            }
            match name {
                "returnType" => returns = self.ty(part, owner),
                "addData" | "documentation" => {}
                _ => self.unknown(part, owner),
            }
        }
        (returns, sections)
    }

    fn section(&mut self, node: Node, scope: Scope, owner: &str) -> Option<Section> {
        let mut storage: Option<Storage> = None;
        for attribute in node.attributes().filter(|a| ["true", "1"].contains(&a.value())) {
            let found = match attribute.name() {
                "persistent" => Storage::Persistent,
                "constant" => Storage::Constant,
                "retain" => Storage::Retain,
                "nonretain" => Storage::NonRetain,
                other => {
                    self.refuse(node, format!("IRON does not carry {} variables, in {owner}", other.to_ascii_uppercase()));
                    return None;
                }
            };
            storage = Some(storage.map_or(found, |before| before.max(found)));
        }
        self.part_additions(node, owner);
        Some(Section { scope, storage, variables: self.variables(node, owner) })
    }

    fn variables(&mut self, node: Node, owner: &str) -> Vec<Variable> {
        let mut variables = Vec::new();
        for part in elements(node) {
            match part.tag_name().name() {
                "variable" => variables.extend(self.variable(part, owner)),
                "addData" | "documentation" => {}
                _ => self.unknown(part, owner),
            }
        }
        variables
    }

    fn variable(&mut self, node: Node, owner: &str) -> Option<Variable> {
        let name = name_of(node);
        let owner = format!("{name} in {owner}");
        self.part_additions(node, &owner);
        let known = ["type", "initialValue", "addData", "documentation"];
        elements(node).filter(|n| !known.contains(&n.tag_name().name())).for_each(|n| self.unknown(n, &owner));
        let initial = child(node, "initialValue").and_then(|value| self.initial(value, &owner));
        let Some(ty) = child(node, "type") else {
            self.refuse(node, format!("{owner} has no type"));
            return None;
        };
        let address = node.attribute("address").filter(|address| !address.is_empty()).map(str::to_string);
        Some(Variable { name, address, ty: self.ty(ty, &owner)?, initial })
    }

    fn ty(&mut self, holder: Node, owner: &str) -> Option<Type> {
        let node = elements(holder).next()?;
        let name = node.tag_name().name();
        let text = |node: Node, attribute: &str| node.attribute(attribute).unwrap_or_default().to_string();
        let range = |node: Node| (text(node, "lower"), text(node, "upper"));
        let ty = match name {
            "derived" => {
                self.part_additions(node, owner);
                Type::Named(name_of(node))
            }
            "string" | "wstring" => Type::Text { wide: name == "wstring", length: node.attribute("length").map(str::to_string) },
            "array" => {
                let dimensions = elements(node).filter(|n| n.tag_name().name() == "dimension").map(range).collect();
                Type::Array { dimensions, of: Box::new(self.ty(child(node, "baseType")?, owner)?) }
            }
            "subrangeSigned" | "subrangeUnsigned" => {
                let (lower, upper) = range(child(node, "range")?);
                Type::Subrange { of: Box::new(self.ty(child(node, "baseType")?, owner)?), lower, upper }
            }
            "enum" => {
                let values: Vec<Node> = child(node, "values").into_iter().flat_map(elements).collect();
                let counted = values.iter().enumerate().all(|(n, v)| v.attribute("value").is_none_or(|value| value == n.to_string()));
                let number = |value: &Node| value.attribute("value").filter(|_| !counted).map(str::to_string);
                let values = values.iter().map(|value| (name_of(*value), number(value))).collect();
                let base = match child(node, "baseType") {
                    Some(base) => match self.ty(base, owner)? {
                        Type::Elementary(base) => Some(base),
                        _ => {
                            self.refuse(base, format!("the values of {owner} are not of an elementary type"));
                            return None;
                        }
                    },
                    None => None,
                };
                Type::Enumeration { values, base }
            }
            "struct" => Type::Structure(self.variables(node, owner)),
            _ => {
                let Some(ty) = outline::elementary(name) else {
                    self.refuse(node, format!("IRON does not carry the type <{name}> of {owner}"));
                    return None;
                };
                ty
            }
        };
        Some(ty)
    }

    fn initial(&mut self, holder: Node, owner: &str) -> Option<Initial> {
        let node = elements(holder).next()?;
        let values = |reader: &mut Self, key: &str| {
            let inner = elements(node).map(|value| Some((value.attribute(key).map(str::to_string), reader.initial(value, owner)?)));
            inner.collect::<Option<Vec<_>>>()
        };
        match node.tag_name().name() {
            "simpleValue" => Some(Initial::Simple(node.attribute("value").unwrap_or_default().to_string())),
            "arrayValue" => values(self, "repetitionValue").map(Initial::Array),
            "structValue" => {
                let members = values(self, "member")?;
                Some(Initial::Structure(members.into_iter().map(|(name, value)| (name.unwrap_or_default(), value)).collect()))
            }
            _ => {
                self.unknown(node, owner);
                None
            }
        }
    }

    fn list(&mut self, list: &List) {
        let List { name, nodes } = list;
        self.about(Kind::Globals, name, nodes, |reader| {
            let refused = reader.refusals.len();
            let mut texts: Vec<String> = nodes.iter().filter_map(|node| plain_text(*node)).collect();
            texts.dedup();
            let plain = (!texts.is_empty()).then(|| texts.join("\n"));
            reader.attributes_kept = plain.as_deref().map(outline::attributes).unwrap_or_default();
            let owner = format!("the global variables {name}");
            let sections = nodes.iter().filter_map(|node| reader.section(*node, Scope::Global, &owner)).collect();
            if reader.refusals.len() == refused {
                reader.arrive(nodes, Kind::Globals, name, Content::Unit { returns: None, sections }, plain.as_deref(), "");
            }
        });
    }

    fn globals(&mut self, node: Node) {
        let name = name_of(node);
        if !name.contains(OF_THE_CONFIGURATION) && outline::is_name(&name) {
            return;
        }
        let owner = format!("the global variables {name}");
        if !name.contains(OF_THE_CONFIGURATION) {
            self.leave(node, format!("the name of the variable list {name}: its variables are reached without it"));
        }
        if !documentation(node).is_empty() || plain_text(node).is_some_and(|text| outline::has_comments(&text)) {
            self.leave(node, format!("the comments of the variable list {name}"));
        }
        if let Some(section) = self.section(node, Scope::Global, &owner) {
            self.arrived.globals.push(section);
        }
    }

    fn task(&mut self, node: Node) {
        let name = name_of(node);
        let settings = node.descendants().find(|n| n.tag_name().name() == "TaskSettings");
        let cyclic = settings.and_then(|n| n.attribute("KindOfTask")).is_none_or(|kind| kind == "Cyclic");
        let interval = node.attribute("interval").and_then(outline::microseconds).filter(|_| cyclic && node.attribute("single").is_none());
        let Some(interval_us) = interval else {
            return self.refuse(
                node,
                format!("the task {name} does not run at a fixed interval, so its program cannot be executed in a scenario"),
            );
        };
        if node.descendants().any(|n| n.tag_name().name() == "Watchdog" && n.attribute("Enabled") == Some("true")) {
            self.leave(node, format!("the watchdog of the task {name}"));
        }
        let (mut programs, mut serves_the_visualization) = (Vec::new(), false);
        for part in elements(node) {
            match part.tag_name().name() {
                "pouInstance" => {
                    let called = name_of(part);
                    let program = part.attribute("typeName").filter(|ty| !ty.is_empty()).map_or(called, str::to_string);
                    if OF_THE_VISUALIZATION.contains(&program.to_ascii_lowercase().as_str()) {
                        serves_the_visualization = true;
                        self.leave(
                            part,
                            format!("the call of {program} in the task {name}, which serves the visualization of the PLC tool"),
                        );
                        continue;
                    }
                    programs.push(Instance { name: program.to_ascii_lowercase(), program });
                }
                "addData" => {
                    for data in elements(part).filter(|data| vendor_kind(*data) != "tasksettings") {
                        self.addition(data, &format!("the task {name}"));
                    }
                }
                "documentation" => self.leave(part, format!("the documentation of the task {name}")),
                _ => self.unknown(part, &format!("the task {name}")),
            }
        }
        if programs.is_empty() && serves_the_visualization {
            return;
        }
        let priority = node.attribute("priority").unwrap_or("0").to_string();
        self.arrived.tasks.push(Task { name, interval_us, priority, programs });
    }
}
