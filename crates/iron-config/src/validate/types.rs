use super::origin::Place;
use super::Validator;
use crate::diag;
use crate::model::{DeviceType, ParamKind, TypeParam};
use crate::schema::{self, FieldSpec, DASHBOARD, INSTANCE_FIELDS, PARAM_FIELDS, TYPE_FIELDS};
use crate::yaml::{self, Entry, Kind, Node, Value};
use iron_domain::expr::{template_names, Param};
use iron_domain::path::is_path_segment;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

pub(super) const INSTANCE_NAME: &str = "instance";
pub(super) const QUOTE_BRACES: &str =
    "Fix the YAML syntax; nothing else in this file was checked. A value that holds {…} goes in quotes: source: \"modbus://{plc}/coil/{base}\".";
const RESERVED_PARAMS: [&str; 3] = [INSTANCE_NAME, "true", "false"];

pub(super) struct TypeFile<'a> {
    file: &'a str,
    root: Node,
}

#[derive(Clone)]
pub(super) struct Part<'a> {
    pub at: Place<'a>,
    pub body: Body<'a>,
}

#[derive(Clone)]
pub(super) enum Body<'a> {
    Scalar { text: String, quoted: bool },
    Seq(Vec<Part<'a>>),
    Map(Vec<Field<'a>>),
    Removed,
    Refused,
}

#[derive(Clone)]
pub(super) struct Field<'a> {
    pub key: String,
    pub at: Place<'a>,
    pub written_by_instance: Option<Place<'a>>,
    pub value: Part<'a>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Layer {
    ChildType,
    Instance,
}

#[derive(Clone, Default)]
pub(super) struct Resolved<'a> {
    pub params: BTreeMap<String, TypeParam>,
    pub defaults: BTreeMap<String, Param>,
    pub tags: Vec<Field<'a>>,
    pub commands: Vec<Field<'a>>,
    pub dashboard: Vec<Field<'a>>,
}

impl Resolved<'_> {
    pub fn names(&self) -> BTreeSet<String> {
        self.params.keys().cloned().chain([INSTANCE_NAME.to_string()]).collect()
    }
}

pub(super) type ResolvedTypes<'a> = BTreeMap<String, Option<Rc<Resolved<'a>>>>;

pub(super) fn keys(fields: &[Field]) -> Vec<String> {
    fields.iter().map(|f| f.key.clone()).collect()
}

pub(super) fn argument(kind: Option<ParamKind>, value: &Value) -> Result<Param, String> {
    let (text, plain) = match value {
        Value::Text(text) => (text, Param::Text(text.clone())),
        Value::Raw(text) => (text, plain_argument(text)),
        Value::Seq(_) | Value::Map(_) => return Err("a parameter takes one value".into()),
    };
    if text.contains('{') {
        return Err("a parameter's value is written out, without {…}".into());
    }
    if *value == Value::Raw(String::new()) {
        return Err("no value is written".into());
    }
    let fits = match kind {
        None | Some(ParamKind::Text) => true,
        Some(ParamKind::Number) => matches!(plain, Param::Number { .. }),
        Some(ParamKind::Integer) => matches!(plain, Param::Number { int: true, .. }),
        Some(ParamKind::Bool) => matches!(plain, Param::Bool(_)),
    };
    match kind {
        Some(ParamKind::Text) => Ok(Param::Text(text.clone())),
        Some(kind) if matches!(value, Value::Text(_)) && argument(Some(kind), &Value::Raw(text.clone())).is_ok() => {
            Err(format!("expected {}, found text; remove the quotes around \"{text}\"", kind.name()))
        }
        Some(kind) if !fits => Err(format!("expected {}, found '{text}'", kind.name())),
        _ => Ok(plain),
    }
}

fn kind_of(value: &Param) -> ParamKind {
    match value {
        Param::Number { .. } => ParamKind::Number,
        Param::Bool(_) => ParamKind::Bool,
        Param::Text(_) => ParamKind::Text,
    }
}

fn plain_argument(text: &str) -> Param {
    match (yaml::number(text), text) {
        (Some(value), _) => {
            let int = text.starts_with("0x") || !text.contains(['.', 'e', 'E']);
            Param::Number { value, int, written: Some(text.into()) }
        }
        (None, "true" | "false") => Param::Bool(text == "true"),
        _ => Param::Text(text.into()),
    }
}

impl<'a> Validator<'a> {
    pub(super) fn type_file(&mut self, file: &'a str, root: &Node) {
        let stem = schema::type_name(file).unwrap_or(file);
        if !is_path_segment(stem) {
            let message = format!("'{stem}' cannot name a device type");
            let hint = "A type is named by its file: config/types/<name>.yaml, the name lowercase letters, digits, and '_'.";
            self.report(diag::TYPE_FILE, file, stem, root.span, &message, hint);
            return;
        }
        self.fields(file, stem, root.entries().unwrap_or_default(), &TYPE_FIELDS, None);
        if let Some(first) = self.types.get(stem) {
            let message = format!("device type '{stem}' is already defined in {}", first.file);
            let hint = "A type's name is used once in a project, packages included: rename your own type, or remove one of the packages.";
            self.report(diag::TYPE_CLASH, file, stem, root.span, &message, hint);
            return;
        }
        self.types.insert(stem.to_string(), TypeFile { file, root: root.clone() });
    }

    pub(super) fn type_names(&self) -> String {
        if self.types.is_empty() {
            return "The project has no types; iron generate type NAME adds one.".into();
        }
        format!("Types in config/types/: {}.", self.types.keys().cloned().collect::<Vec<_>>().join(", "))
    }

    pub(super) fn resolve_types(&mut self) -> ResolvedTypes<'a> {
        let mut resolved = ResolvedTypes::new();
        for name in self.types.keys().cloned().collect::<Vec<_>>() {
            self.resolve(&name, &mut Vec::new(), &mut resolved);
        }
        resolved
    }

    fn resolve(&mut self, name: &str, descendants: &mut Vec<String>, resolved: &mut ResolvedTypes<'a>) -> Option<Rc<Resolved<'a>>> {
        if let Some(done) = resolved.get(name) {
            return done.clone();
        }
        let (file, root) = self.types.get(name).map(|t| (t.file, t.root.clone()))?;
        descendants.push(name.to_string());
        let base = match root.get("extends") {
            None => Some(Resolved::default()),
            Some(parent) => self.parent(file, name, parent, descendants, resolved),
        };
        descendants.pop();
        let result = base.map(|base| Rc::new(self.extended(file, name, &root, base)));
        resolved.insert(name.to_string(), result.clone());
        result
    }

    fn parent(
        &mut self,
        file: &'a str,
        name: &str,
        extends: &Node,
        descendants: &mut Vec<String>,
        resolved: &mut ResolvedTypes<'a>,
    ) -> Option<Resolved<'a>> {
        let parent = extends.as_str().unwrap_or_default();
        let path = format!("{name}.extends");
        if let Some(at) = descendants.iter().position(|d| d == parent) {
            let chain = descendants[at..].iter().chain([&descendants[at]]).cloned().collect::<Vec<_>>().join(" → ");
            let hint = "Remove one `extends`; put what these types share in a type that extends none of them.";
            self.report(diag::TYPE_EXTENDS, file, &path, extends.span, &format!("types extend each other: {chain}"), hint);
            return None;
        }
        if !self.types.contains_key(parent) {
            if !self.type_file_was_refused(parent) {
                let hint = self.type_names();
                self.report(diag::TYPE_EXTENDS, file, &path, extends.span, &format!("unknown type '{parent}'"), &hint);
            }
            return None;
        }
        self.resolve(parent, descendants, resolved).map(|r| (*r).clone())
    }

    pub(super) fn type_file_was_refused(&self, name: &str) -> bool {
        self.files.keys().any(|file| schema::is_yaml(file) && schema::type_name(file) == Some(name))
    }

    fn extended(&mut self, file: &'a str, name: &str, root: &Node, mut base: Resolved<'a>) -> Resolved<'a> {
        for param in self.named_section(file, name, root, "params", &TYPE_FIELDS) {
            self.param(file, &format!("{name}.params.{}", param.key), &param, &mut base);
        }
        let names = base.names();
        for (section, fields) in [("tags", &mut base.tags), ("commands", &mut base.commands)] {
            let written = self.named_section(file, name, root, section, &TYPE_FIELDS);
            let path = format!("{name}.{section}");
            let lifted = self.lift_fields(file, &path, &written, &names);
            self.merge(fields, lifted, Layer::ChildType, &path);
        }
        let screen: Vec<Entry> = root.entries().unwrap_or_default().iter().filter(|e| e.key == DASHBOARD).cloned().collect();
        let lifted = self.lift_fields(file, name, &screen, &names);
        self.merge(&mut base.dashboard, lifted, Layer::ChildType, name);
        let text = |key: &str| root.get(key).and_then(Node::as_str).map(str::to_string);
        let known = DeviceType {
            at: self.position(file, root.span),
            extends: text("extends"),
            description: text("description"),
            params: base.params.clone(),
            tags: keys(&base.tags),
            commands: keys(&base.commands),
            dashboard: !base.dashboard.is_empty(),
        };
        self.project.types.insert(name.to_string(), known);
        base
    }

    pub(super) fn named_section(&mut self, file: &str, owner: &str, node: &Node, section: &str, known: &[FieldSpec]) -> Vec<Entry> {
        debug_assert!(schema::find(known, section).is_some());
        let Some(value) = node.get(section) else { return Vec::new() };
        value.entries().map(<[Entry]>::to_vec).unwrap_or_else(|| {
            let hint = "Write the section's name, a colon, and one named entry per line below it.";
            self.report(diag::TYPE_FILE, file, &format!("{owner}.{section}"), value.span, &format!("`{section}` must be a mapping"), hint);
            Vec::new()
        })
    }

    fn param(&mut self, file: &str, path: &str, entry: &Entry, resolved: &mut Resolved<'a>) {
        let name = &entry.key;
        if !is_path_segment(name) || RESERVED_PARAMS.contains(&name.as_str()) || schema::find(&INSTANCE_FIELDS, name).is_some() {
            let hint = "Use lowercase letters, digits, and '_'. An instance writes type, tags, and commands beside its parameters, and {instance} is its own name.";
            self.report(diag::TYPE_FILE, file, path, entry.key_span, &format!("'{name}' cannot name a parameter"), hint);
            return;
        }
        let Some(fields) = entry.value.entries() else {
            let hint = format!("Write `{name}: {{}}` for a required parameter, or `{name}: {{ default: 12.0 }}`.");
            self.report(diag::TYPE_FILE, file, path, entry.key_span, "a parameter must be a mapping", &hint);
            return;
        };
        self.fields(file, path, fields, &PARAM_FIELDS, None);
        let inherited = resolved.params.get(name).cloned();
        let mut param = inherited.unwrap_or(TypeParam { kind: None, default: None, description: None });
        if let Some(kind) = entry.value.get("type") {
            param.kind = kind.as_str().and_then(ParamKind::parse);
            if param.kind.is_none() {
                let hint = format!("Use {}.", ParamKind::NAMES);
                self.report(diag::TYPE_FILE, file, &format!("{path}.type"), kind.span, "unknown parameter type", &hint);
            }
        }
        if let Some(text) = entry.value.get("description").and_then(Node::as_str) {
            param.description = Some(text.to_string());
        }
        let written = entry.value.get("default");
        if let Some(default) = written {
            param.default = (!default.is_null()).then_some(default.to_value());
        }
        resolved.defaults.remove(name);
        if let Some(default) = param.default.clone() {
            param.kind = param.kind.or_else(|| argument(None, &default).ok().map(|value| kind_of(&value)));
            match argument(param.kind, &default) {
                Ok(value) => drop(resolved.defaults.insert(name.clone(), value)),
                Err(message) => {
                    let (at, whose) = written
                        .or(entry.value.get("type"))
                        .map_or((entry.key_span, ""), |n| (n.span, if written.is_some() { "" } else { " as the inherited default" }));
                    let hint = "Give a default of the parameter's own type, or `default: null` to make it required.";
                    self.report(diag::PARAM_VALUE, file, &format!("{path}.default"), at, &format!("{message}{whose}"), hint);
                }
            }
        }
        resolved.params.insert(name.clone(), param);
    }

    pub(super) fn lift_fields(&mut self, file: &'a str, path: &str, entries: &[Entry], names: &BTreeSet<String>) -> Vec<Field<'a>> {
        let mut fields = Vec::with_capacity(entries.len());
        for e in entries {
            let path = format!("{path}.{}", e.key);
            if e.key.contains('{') {
                let hint = "Write the name out; {…} is replaced in values only.";
                self.report(diag::SUBSTITUTION, file, &path, e.key_span, "a name cannot hold {…}", hint);
                continue;
            }
            let value = if e.value.is_null() {
                Part { at: Place::new(file, e.value.span), body: Body::Removed }
            } else {
                self.lift(file, &path, &e.value, names)
            };
            fields.push(Field { key: e.key.clone(), at: Place::new(file, e.key_span), written_by_instance: None, value });
        }
        fields
    }

    fn lift(&mut self, file: &'a str, path: &str, node: &Node, names: &BTreeSet<String>) -> Part<'a> {
        let at = Place::new(file, node.span);
        let body = match &node.kind {
            Kind::Scalar { text, quoted } if self.template_is_sound(file, path, node, text, names) => {
                Body::Scalar { text: text.clone(), quoted: *quoted }
            }
            Kind::Scalar { .. } => Body::Refused,
            Kind::Seq(items) => Body::Seq(items.iter().map(|item| self.lift(file, path, item, names)).collect()),
            Kind::Map(entries) if self.is_unquoted_template(file, node, entries) => {
                self.report(diag::SUBSTITUTION, file, path, node.span, "{…} without quotes is a YAML mapping, not a value", QUOTE_BRACES);
                Body::Refused
            }
            Kind::Map(entries) => Body::Map(self.lift_fields(file, path, entries, names)),
        };
        Part { at, body }
    }

    fn is_unquoted_template(&self, file: &str, node: &Node, entries: &[Entry]) -> bool {
        let in_braces = self.files.get(file).is_some_and(|src| src[node.span.start..].starts_with('{'));
        in_braces && entries.iter().any(|e| e.value.span.start == e.value.span.end)
    }

    fn template_is_sound(&mut self, file: &str, path: &str, node: &Node, text: &str, names: &BTreeSet<String>) -> bool {
        if !text.contains('{') {
            return true;
        }
        let (message, hint) = match template_names(text) {
            Err(e) => (
                e.message,
                "Inside {…} goes an expression over the type's parameters, such as {base + 0x10}; quote the whole value.".into(),
            ),
            Ok(used) => {
                match used.iter().find(|n| !names.contains(*n)) {
                    None => return true,
                    Some(unknown) => {
                        let known = names.iter().cloned().collect::<Vec<_>>().join(", ");
                        let hint = format!("Known here: {known}. Declare a parameter under `params:`; a tag is named outside the braces, {{instance}}.<tag>.");
                        (format!("unknown parameter '{unknown}'"), hint)
                    }
                }
            }
        };
        self.report(diag::SUBSTITUTION, file, path, node.span, &message, &hint);
        false
    }

    pub(super) fn merge(&mut self, base: &mut Vec<Field<'a>>, over: Vec<Field<'a>>, layer: Layer, path: &str) {
        for field in over {
            let path = format!("{path}.{}", field.key);
            let known = base.iter().position(|b| b.key == field.key);
            match (field.value.body, known) {
                (Body::Removed, Some(i)) => drop(base.remove(i)),
                (Body::Removed, None) => {
                    let hint = format!("`null` removes what the type defines; it defines here: {}.", keys(base).join(", "));
                    self.report(
                        diag::OVERRIDE,
                        field.at.file,
                        &path,
                        field.at.span(),
                        &format!("there is no '{}' to remove", field.key),
                        &hint,
                    );
                }
                (body, None) => {
                    let body = self.with_nothing_removed(body, layer, &path);
                    base.push(Field { value: Part { at: field.value.at, body }, ..field });
                }
                (body, Some(i)) => {
                    let known = &mut base[i];
                    match layer {
                        Layer::ChildType => known.at = field.at,
                        Layer::Instance => known.written_by_instance = Some(field.at),
                    }
                    match (&mut known.value.body, body) {
                        (Body::Map(fields), Body::Map(over)) => self.merge(fields, over, layer, &path),
                        (_, body) => known.value = Part { at: field.value.at, body: self.with_nothing_removed(body, layer, &path) },
                    }
                }
            }
        }
    }

    fn with_nothing_removed(&mut self, body: Body<'a>, layer: Layer, path: &str) -> Body<'a> {
        let Body::Map(fields) = body else { return body };
        let mut kept = Vec::with_capacity(fields.len());
        self.merge(&mut kept, fields, layer, path);
        Body::Map(kept)
    }
}
