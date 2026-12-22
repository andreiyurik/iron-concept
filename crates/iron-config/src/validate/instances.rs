use super::dashboards::Removed;
use super::origin::{Origin, Place, EXPANDED};
use super::types::{argument, keys, Body, Field, Layer, Part, Resolved, INSTANCE_NAME};
use super::Validator;
use crate::diag;
use crate::model::{Instance, Source};
use crate::protocol::Address;
use crate::schema::{in_package, INSTANCE_FIELDS};
use crate::yaml::{Entry, Kind, Node, Span};
use iron_domain::expr::{expand, template_names, Param};
use iron_domain::path::is_path_segment;
use std::collections::BTreeMap;

pub(super) struct Written<'a> {
    pub name: String,
    file: &'a str,
    key: Place<'a>,
    node: Node,
}

const NAMES_SHOWN: usize = 30;
const MAX_EXPANDED_VALUES: usize = 2_000_000;
const MAX_EXPANDED_TEXT: usize = 64 << 20;

#[derive(Default)]
pub(super) struct Expanded {
    values: usize,
    text: usize,
}

impl Expanded {
    fn takes(&mut self, values: usize, text: usize) -> bool {
        self.values += values;
        self.text += text;
        self.is_within_limits()
    }

    fn is_within_limits(&self) -> bool {
        self.values <= MAX_EXPANDED_VALUES && self.text <= MAX_EXPANDED_TEXT
    }
}

struct Expansion<'r> {
    instance: usize,
    arguments: BTreeMap<String, Param>,
    trail: Vec<&'r str>,
}

impl Written<'_> {
    fn arguments(&self) -> impl Iterator<Item = &Entry> {
        self.node.entries().unwrap_or_default().iter().filter(|e| !INSTANCE_FIELDS.iter().any(|f| f.name == e.key))
    }
}

impl<'a> Validator<'a> {
    pub(super) fn instances(&mut self, file: &'a str, section: &Entry) {
        let Some(entries) = section.value.entries() else {
            let hint = "Write one line per device: pump_01: { type: centrifugal_pump, plc: plc_01, base: 0x0100 }.";
            self.report(diag::INSTANCE, file, &section.key, section.key_span, "`instances` must be a mapping", hint);
            return;
        };
        for e in entries {
            let path = format!("{}.{}", section.key, e.key);
            if !is_path_segment(&e.key) {
                let hint = "The name becomes the area of the instance's tags: lowercase letters, digits, and '_', starting with a letter.";
                self.report(diag::INSTANCE, file, &path, e.key_span, &format!("'{}' cannot name an instance", e.key), hint);
            } else if e.value.entries().is_none() {
                let hint = format!("Write `{}: {{ type: <type>, … }}`.", e.key);
                self.report(diag::INSTANCE, file, &path, e.key_span, "an instance must be a mapping", &hint);
            } else if let Some(first) = self.instance_by_name.get(&e.key).map(|i| &self.instances[*i]) {
                let at = self.position(first.file, first.key.span());
                let message = format!("instance '{}' is already defined at {}:{}", e.key, at.file, at.line);
                self.report(diag::INSTANCE_COLLISION, file, &path, e.key_span, &message, "Rename one of them.");
            } else {
                self.instance_by_name.insert(e.key.clone(), self.instances.len());
                self.instances.push(Written { name: e.key.clone(), file, key: Place::new(file, e.key_span), node: e.value.clone() });
            }
        }
    }

    pub(super) fn expand_instances(&mut self) {
        let types = self.resolve_types();
        let written = std::mem::take(&mut self.instances);
        let mut unknown: BTreeMap<&str, Vec<&Written>> = BTreeMap::new();
        for (index, instance) in written.iter().enumerate() {
            let path = format!("instances.{}", instance.name);
            let of = instance.node.get("type");
            let name = of.and_then(Node::as_str).unwrap_or_default();
            match types.get(name) {
                Some(Some(resolved)) => {
                    self.expand_instance(index, instance, name, resolved);
                    if !self.expanded.is_within_limits() {
                        self.report_too_much(instance, name);
                        break;
                    }
                }
                Some(None) => {}
                None if of.is_some() && self.type_file_was_refused(name) => {}
                None if of.is_some() => unknown.entry(name).or_default().push(instance),
                None => {
                    let hint = self.type_names();
                    self.report(diag::INSTANCE, instance.file, &path, instance.key.span(), "an instance needs `type`", &hint);
                }
            }
        }
        for (name, instances) in unknown {
            let first = instances[0];
            let more = if instances.len() > 1 { format!(", here and in {} more instances", instances.len() - 1) } else { String::new() };
            let span = first.node.get("type").map_or(first.key.span(), |n| n.span);
            let (path, hint) = (format!("instances.{}", first.name), self.type_names());
            self.report(diag::INSTANCE, first.file, &path, span, &format!("unknown type '{name}'{more}"), &hint);
        }
        self.warn_of_unused_types(&written);
        self.instances = written;
    }

    fn report_too_much(&mut self, instance: &Written<'a>, of: &str) {
        let message = format!(
            "the instances up to '{}' expand to more than {} MiB of text or {MAX_EXPANDED_VALUES} values, and the rest is not checked",
            instance.name,
            MAX_EXPANDED_TEXT >> 20
        );
        let hint = format!("Shorten the texts of type '{of}' and the defaults of its parameters, or split the project.");
        self.report(diag::SUBSTITUTION, instance.file, &format!("instances.{}", instance.name), instance.key.span(), &message, &hint);
    }

    fn warn_of_unused_types(&mut self, instances: &[Written]) {
        let used = |name: &str| {
            instances.iter().any(|i| i.node.get("type").and_then(Node::as_str) == Some(name))
                || self.project.types.values().any(|t| t.extends.as_deref() == Some(name))
        };
        let unused: Vec<_> = self
            .project
            .types
            .iter()
            .filter(|(name, t)| !used(name) && in_package(&t.at.file).is_none())
            .map(|(n, t)| (n.clone(), t.at.file.clone()))
            .collect();
        for (name, file) in unused {
            let hint = format!("Add one under `instances:` in config/tags/, or run iron generate instance NAME --type {name}.");
            let message = "no instance uses this type, so its tags and commands were not checked";
            self.report(diag::TYPE_UNUSED, &file, &name, Span::default(), message, &hint);
        }
    }

    pub(super) fn warn_of_one_device_twice(&mut self) {
        let mut seen: BTreeMap<(&str, String), &str> = BTreeMap::new();
        let mut twice = Vec::new();
        for written in &self.instances {
            let Some(instance) = self.project.instances.get(&written.name) else { continue };
            let addresses = self.addresses_of(&written.name, instance);
            if addresses.len() < 2 {
                continue;
            }
            let first = *seen.entry((&instance.of, format!("{addresses:?}"))).or_insert(&written.name);
            if first != written.name {
                twice.push((written.file, written.name.clone(), written.key.span(), first.to_string()));
            }
        }
        for (file, name, span, first) in twice {
            let message = format!("'{name}' reads and writes the same addresses as '{first}', so it shows that device's values as its own");
            let hint = "Give it the connection or the address of its own device, or remove one of the two.";
            self.report(diag::SAME_DEVICE, file, &format!("instances.{name}"), span, &message, hint);
        }
    }

    fn addresses_of(&self, name: &str, instance: &Instance) -> Vec<&Address> {
        let tags = instance.tags.iter().filter_map(|tag| match &self.project.tags.get(format!("{name}.{tag}").as_str())?.source {
            Some(Source::Device(address)) => Some(address),
            _ => None,
        });
        let commands = instance.commands.iter();
        let targets = commands.filter_map(|c| self.project.commands.get(format!("{name}.{c}").as_str())?.target.device());
        tags.chain(targets).collect()
    }

    fn expand_instance(&mut self, index: usize, instance: &Written<'a>, of: &str, resolved: &Resolved<'a>) {
        let defaults = resolved.defaults.iter().map(|(name, value)| name.len() + value.written_length()).sum();
        if !self.expanded.takes(resolved.defaults.len(), defaults) {
            return;
        }
        let arguments = self.arguments(instance, of, resolved);
        let mut effective = resolved.clone();
        let names = resolved.names();
        let mut overrides = Vec::new();
        for (section, fields) in [("tags", &mut effective.tags), ("commands", &mut effective.commands)] {
            let owner = format!("instances.{}", instance.name);
            let path = format!("{owner}.{section}");
            let mut written = self.named_section(instance.file, &owner, &instance.node, section, &INSTANCE_FIELDS);
            written.retain(|e| {
                let known = fields.iter().any(|f| f.key == e.key);
                if !known {
                    let what = section.trim_end_matches('s');
                    let message = format!("type '{of}' has no {what} '{}'", e.key);
                    let hint = format!(
                        "It has: {}. To add a {what} to this device alone, write it as {}.{} in config/{section}/.",
                        some_of(keys(fields).iter()),
                        instance.name,
                        e.key
                    );
                    self.report(diag::OVERRIDE, instance.file, &format!("{path}.{}", e.key), e.key_span, &message, &hint);
                }
                known
            });
            written.iter().for_each(|e| leaf_paths(&format!("{section}.{}", e.key), &e.value, &mut overrides));
            let lifted = self.lift_fields(instance.file, &path, &written, &names);
            self.merge(fields, lifted, Layer::Instance, &path);
        }
        let removed = Removed::between(resolved, &effective);
        self.keep_hand_written(instance, "tag", &mut effective.tags);
        self.keep_hand_written(instance, "command", &mut effective.commands);

        let mut expansion = Expansion { instance: index, arguments, trail: vec![&instance.name] };
        let tags = self.expanded_file(instance, &effective.tags, &mut expansion);
        let commands = self.expanded_file(instance, &effective.commands, &mut expansion);
        let screens = self.build_fields(&effective.dashboard, &mut expansion);
        if !self.expanded.is_within_limits() {
            return;
        }
        self.tag_file(EXPANDED, &tags);
        self.command_file(EXPANDED, &commands);
        for screen in screens {
            self.instance_dashboard(&instance.name, screen, removed.clone());
        }

        let given: BTreeMap<_, _> =
            instance.arguments().filter(|e| !e.value.is_null()).map(|e| (e.key.clone(), e.value.to_value())).collect();
        let defaults = resolved.params.iter().filter(|(name, _)| !given.contains_key(*name));
        let known = Instance {
            at: self.position(instance.file, instance.key.span()),
            of: of.to_string(),
            defaulted: defaults.filter_map(|(name, p)| Some((name.clone(), p.default.clone()?))).collect(),
            given,
            overrides,
            tags: keys(&effective.tags),
            commands: keys(&effective.commands),
        };
        self.project.instances.insert(instance.name.clone(), known);
    }

    fn arguments(&mut self, instance: &Written<'a>, of: &str, resolved: &Resolved) -> BTreeMap<String, Param> {
        let mut arguments = resolved.defaults.clone();
        arguments.insert(INSTANCE_NAME.into(), Param::Text(instance.name.clone()));
        let known = some_of(resolved.params.keys());
        for e in instance.arguments() {
            let path = format!("instances.{}.{}", instance.name, e.key);
            let Some(param) = resolved.params.get(&e.key) else {
                let hint = format!("Parameters of {of}: {known}. A field of one of its tags is overridden under `tags:`.");
                self.report(
                    diag::UNKNOWN_PARAM,
                    instance.file,
                    &path,
                    e.key_span,
                    &format!("type '{of}' has no parameter '{}'", e.key),
                    &hint,
                );
                continue;
            };
            if e.value.is_null() {
                continue;
            }
            match argument(param.kind, &e.value.to_value()) {
                Ok(value) => drop(arguments.insert(e.key.clone(), value)),
                Err(message) => {
                    arguments.remove(&e.key);
                    let hint = param.description.clone().unwrap_or_else(|| format!("Correct the value of '{}'.", e.key));
                    self.report(diag::PARAM_VALUE, instance.file, &path, e.value.span, &format!("'{}': {message}", e.key), &hint);
                }
            }
        }
        let missing: Vec<&str> = resolved
            .params
            .iter()
            .filter(|(name, p)| p.default.is_none() && instance.node.get(name).is_none_or(Node::is_null))
            .map(|(n, _)| n.as_str())
            .collect();
        if !missing.is_empty() {
            let message = format!("instance '{}' of '{of}' needs {}", instance.name, some_of(missing.iter()));
            let about = resolved.params[missing[0]].description.as_ref().map(|d| format!(" — {d}")).unwrap_or_default();
            let hint = format!("Add `{}: <value>` beside `type:`{about}.", missing[0]);
            self.report(diag::MISSING_PARAM, instance.file, &format!("instances.{}", instance.name), instance.key.span(), &message, &hint);
        }
        arguments
    }

    fn keep_hand_written(&mut self, instance: &Written<'a>, what: &str, fields: &mut Vec<Field<'a>>) {
        fields.retain(|f| {
            let path = format!("{}.{}", instance.name, f.key);
            let declared = &self.project.declared;
            let by_hand = if what == "tag" { declared.tags.get(path.as_str()) } else { declared.commands.get(path.as_str()) };
            let Some(at) = by_hand.map(|d| d.at().clone()) else { return true };
            let message = format!("{what} {path} of this instance is also written by hand at {}:{}", at.file, at.line);
            let hint = format!("Rename the hand-written {what}, or remove it and override the type's fields under this instance.");
            self.report(
                diag::INSTANCE_COLLISION,
                instance.file,
                &format!("instances.{}", instance.name),
                instance.key.span(),
                &message,
                &hint,
            );
            false
        });
    }

    fn expanded_file<'r>(&mut self, instance: &Written<'a>, fields: &'r [Field<'a>], expansion: &mut Expansion<'r>) -> Node {
        let origin = Origin { at: instance.key, written_by_instance: None, instance: expansion.instance, already_reported: false };
        let span = self.origins.add(origin);
        let area = Node { span, kind: Kind::Map(self.build_fields(fields, expansion)) };
        Node { span, kind: Kind::Map(vec![Entry { key: instance.name.clone(), key_span: span, value: area }]) }
    }

    fn build_fields<'r>(&mut self, fields: &'r [Field<'a>], expansion: &mut Expansion<'r>) -> Vec<Entry> {
        let mut entries = Vec::with_capacity(fields.len());
        for f in fields {
            if !self.expanded.takes(0, f.key.len()) {
                break;
            }
            let origin =
                Origin { at: f.at, written_by_instance: f.written_by_instance, instance: expansion.instance, already_reported: false };
            let key_span = self.origins.add(origin);
            expansion.trail.push(&f.key);
            let value = self.build(&f.value, f.written_by_instance, expansion);
            expansion.trail.pop();
            entries.push(Entry { key: f.key.clone(), key_span, value });
        }
        entries
    }

    fn build<'r>(&mut self, part: &'r Part<'a>, written_by_instance: Option<Place<'a>>, expansion: &mut Expansion<'r>) -> Node {
        let origin = Origin { at: part.at, written_by_instance, instance: expansion.instance, already_reported: false };
        let reported = Origin { already_reported: true, ..origin };
        let nothing = Kind::Scalar { text: String::new(), quoted: false };
        let plain = match &part.body {
            Body::Scalar { text, .. } if !text.contains('{') => text.len(),
            _ => 0,
        };
        let (origin, kind) = match &part.body {
            _ if !self.expanded.takes(1, plain) => (reported, nothing),
            Body::Scalar { text, quoted } if !text.contains('{') => (origin, Kind::Scalar { text: text.clone(), quoted: *quoted }),
            Body::Scalar { text, quoted } => {
                let known = |name: &String| expansion.arguments.contains_key(name);
                if !template_names(text).is_ok_and(|names| names.iter().all(known)) {
                    (reported, nothing)
                } else {
                    match expand(text, &|name| expansion.arguments.get(name).cloned()) {
                        Ok(value) if !self.expanded.takes(0, value.written_length()) => (reported, nothing),
                        Ok(Param::Text(text)) => (origin, Kind::Scalar { text, quoted: *quoted }),
                        Ok(value) => (origin, Kind::Scalar { text: value.to_string(), quoted: false }),
                        Err(e) => {
                            let span = self.origins.add(origin);
                            let hint = "Correct the parameter's value, or the expression in the type.";
                            self.report(diag::SUBSTITUTION, EXPANDED, &expansion.trail.join("."), span, &e.message, hint);
                            (reported, nothing)
                        }
                    }
                }
            }
            Body::Seq(items) => {
                let items: Vec<Node> = items.iter().map(|item| self.build(item, written_by_instance, expansion)).collect();
                let incomplete = items.iter().any(|item| self.origins.already_reported(item.span));
                (if incomplete { reported } else { origin }, Kind::Seq(items))
            }
            Body::Map(fields) => (origin, Kind::Map(self.build_fields(fields, expansion))),
            Body::Removed | Body::Refused => (reported, nothing),
        };
        Node { span: self.origins.add(origin), kind }
    }

    pub(super) fn place_in_instance(&self, origin: &Origin<'a>, message: &str) -> Place<'a> {
        self.written_place(origin, message).unwrap_or(self.instances[origin.instance].key)
    }

    pub(super) fn decided_by_instance(&self, expanded: Span) -> bool {
        self.written_place(&self.origins.origin(expanded), "").is_some()
    }

    fn written_place(&self, origin: &Origin<'a>, message: &str) -> Option<Place<'a>> {
        if origin.written_by_instance.is_some() {
            return origin.written_by_instance;
        }
        let instance = &self.instances[origin.instance];
        let template = self.files.get(origin.at.file).map_or("", |src| &src[origin.at.start..origin.at.end]);
        let used = template_names(template).unwrap_or_default();
        let given: Vec<&Entry> = used.iter().filter_map(|name| instance.arguments().find(|e| e.key == *name)).collect();
        let named = given.iter().find(|e| e.value.as_str().is_some_and(|text| message.contains(text)));
        named.or(given.last()).map(|e| Place::new(instance.file, e.value.span))
    }
}

fn some_of<T: AsRef<str>>(names: impl ExactSizeIterator<Item = T>) -> String {
    let more = names.len().saturating_sub(NAMES_SHOWN);
    let shown: Vec<T> = names.take(NAMES_SHOWN).collect();
    let shown = shown.iter().map(T::as_ref).collect::<Vec<_>>().join(", ");
    if more == 0 {
        shown
    } else {
        format!("{shown}, and {more} more")
    }
}

fn leaf_paths(path: &str, node: &Node, out: &mut Vec<String>) {
    match node.entries() {
        Some(entries) if !entries.is_empty() => entries.iter().for_each(|e| leaf_paths(&format!("{path}.{}", e.key), &e.value, out)),
        _ => out.push(path.to_string()),
    }
}
