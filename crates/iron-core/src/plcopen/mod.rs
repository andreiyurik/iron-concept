mod read;
mod write;

pub use read::MAX_BYTES;

use crate::edit::inline;
use crate::plc::{self, diagnostic, problem, span, start_of, Flow, Logic, PLC_DIR};
use iron_config::diag::{plural, Diagnostic, Severity, PLC_EXCHANGE, PLC_NOT_CARRIED};
use iron_config::model::{Declaration, Project};
use iron_config::schema::in_package;
use iron_config::yaml::line_col;
use iron_config::Files;
use iron_logic::outline::{self, Configuration, Content, Initial, Kind, Object, Outline, Section, Task, Type, Variable};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

const NAMESPACES: [&str; 2] = ["http://www.plcopen.org/xml/tc6_0200", "http://www.plcopen.org/xml/tc6_0201"];
const XHTML: &str = "http://www.w3.org/1999/xhtml";
const VENDOR: &str = "http://www.3s-software.com/plcopenxml/";
const PLAIN_TEXT: &str = "interfaceasplaintext";
const GLOBALS: &str = "globalvars";
const PRODUCT: &str = "IRON";
const FIXED_TIME: &str = "2000-01-01T00:00:00";
const MAX_QUOTED: usize = 60;
const TURN_ON_PLAIN_TEXT: &str =
    "In CODESYS turn on Tools > Options > PLCopenXML > Additionally export declarations as plain text, and export again.";
const NEW_CONFIGURATION: &str = "task.st";

fn namespace() -> String {
    NAMESPACES[0].to_string()
}

fn vendor(name: &str) -> String {
    format!("{VENDOR}{name}")
}

#[must_use]
pub fn is_ours(xml: &str) -> bool {
    let header = xml.find("<fileHeader").and_then(|at| xml[at..].split('>').next());
    header.is_some_and(|header| header.contains(&format!("productName=\"{PRODUCT}\"")))
}

struct Exchange<'a> {
    sources: Vec<(&'a str, &'a str, Outline)>,
}

struct Incoming {
    object: Object,
    text: String,
    plain: bool,
    comments: Vec<String>,
    comment_outside: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Point {
    pub variable: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub kind: &'static str,
    pub path: String,
    pub address: String,
    pub flow: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Cycle {
    pub task: String,
    pub interval: String,
    pub priority: String,
    pub program: String,
}

pub struct Exported {
    pub xml: String,
    pub points: Vec<Point>,
    pub cycles: Vec<Cycle>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Default, Serialize)]
pub struct Imported {
    #[serde(skip)]
    pub files: Files,
    pub changed: Vec<String>,
    pub emptied: Vec<String>,
    pub added: Vec<String>,
    pub unchanged: Vec<String>,
    pub not_in_the_export: Vec<String>,
    #[serde(skip)]
    pub diagnostics: Vec<Diagnostic>,
}

pub fn connection(files: &Files, given: Option<String>) -> Result<String, String> {
    if let Some(given) = given {
        let connections = iron_config::check(files).project.connections;
        let known: Vec<&str> = connections.keys().map(|alias| alias.as_str()).collect();
        if known.contains(&given.as_str()) {
            return Ok(given);
        }
        return Err(format!("plc: '{given}' is no connection in config/connections.yaml; it has {}", plc::listed(&known)));
    }
    let mut programs: Vec<&str> =
        files.keys().filter(|file| plc::is_source(file)).filter_map(|file| Some(file[PLC_DIR.len()..].split_once('/')?.0)).collect();
    programs.dedup();
    match programs.as_slice() {
        [one] => Ok((*one).to_string()),
        [] => Err("plc: the project has no program yet; name the PLC's connection with --connection".into()),
        many => Err(format!("plc: the project has {} programs; pick one with --connection {}", many.len(), many.join(" | "))),
    }
}

fn refused(diagnostics: &[Diagnostic]) -> bool {
    diagnostics.iter().any(|d| d.severity == Severity::Error)
}

fn sources<'a>(files: &'a Files, connection: &str) -> Result<Vec<(&'a str, &'a str, Outline)>, Vec<Diagnostic>> {
    let directory = format!("{PLC_DIR}{connection}/");
    let mut report = Vec::new();
    let mut sources = Vec::new();
    for (file, text) in files.iter().filter(|(file, _)| plc::is_shared(file) || (file.starts_with(&directory) && plc::is_source(file))) {
        match outline::outline(file, text) {
            Ok(outline) => sources.push((file.as_str(), text.as_str(), outline)),
            Err(found) => report.push(problem(&[(file, text)], &found)),
        }
    }
    if report.is_empty() {
        Ok(sources)
    } else {
        Err(report)
    }
}

fn single(text: &str) -> Result<(Object, bool), (usize, String)> {
    let mut outline = outline::outline("", text).map_err(|p| (line_col(text, p.start).0, p.message))?;
    match (outline.objects.len(), outline.objects.pop()) {
        (1, Some(object)) => Ok((object, !outline.comments_outside.is_empty())),
        (n, _) => Err((1, format!("{n} declarations are here instead of one"))),
    }
}

fn no_code(body: &str) -> bool {
    outline::same_code(body, "")
}

fn standalone_type(text: &str, object: &Object) -> String {
    let own = &text[object.span.clone()];
    if object.shares_its_type_block {
        format!("TYPE\n  {own}\nEND_TYPE\n")
    } else {
        format!("{own}\n")
    }
}

fn point(kind: &'static str, path: &str, declaration: Option<&Declaration>, variable: &iron_logic::Variable, flow: Flow) -> Point {
    let field = if kind == "command" { "target" } else { "source" };
    let address = declaration.and_then(|d| d.effective().iter().find(|m| m.key == field)).map(|m| inline(&m.value));
    Point {
        variable: variable.name().to_string(),
        ty: variable.type_name().to_string(),
        kind,
        path: path.to_string(),
        address: address.unwrap_or_default(),
        flow: flow.describe(),
    }
}

fn points(project: &Project, logic: &Logic) -> Vec<Point> {
    let commands = logic
        .commands
        .iter()
        .map(|c| point("command", c.path.as_str(), project.declared.commands.get(&c.path), &c.variable, Flow::FieldToPlc));
    let tags = logic.tags.iter().map(|t| point("tag", t.path.as_str(), project.declared.tags.get(&t.path), &t.variable, t.flow));
    commands.chain(tags).collect()
}

fn interval(task: &Task) -> String {
    if task.interval_us.is_multiple_of(1000) {
        format!("{} ms", task.interval_us / 1000)
    } else {
        format!("{} us", task.interval_us)
    }
}

pub fn export(files: &Files, connection: &str) -> Result<Exported, Vec<Diagnostic>> {
    let plc::Checked { project, report, logic } = plc::check(files);
    if !report.is_valid() {
        return Err(report.diagnostics);
    }
    let Some(logic) = logic.iter().find(|logic| logic.connection == connection) else {
        let place = format!("{PLC_DIR}{connection}/");
        let hint = "Write the program there first, or import one with iron plc import.".to_string();
        let missing = diagnostic(PLC_EXCHANGE, start_of(&place), format!("there is no program in {place}"), hint);
        return Err(vec![missing]);
    };
    let exchange = Exchange { sources: sources(files, connection)? };
    let mut found = Vec::new();
    for (file, text, outline) in &exchange.sources {
        if let Some(at) = write::unwritable(text) {
            found.push(diagnostic(
                PLC_EXCHANGE,
                span(file, text, "", at, at + 1),
                "this control character cannot be written in XML".to_string(),
                "Delete it, or write it with a $ escape inside a string.".to_string(),
            ));
        }
        for comment in &outline.comments_outside {
            found.push(not_carried(
                span(file, text, "", comment.start, comment.end),
                "not exported: a comment that belongs to no declaration".to_string(),
                "It stays in this file. To export it, move it above the declaration it describes.",
            ));
        }
        let configuration = outline.objects.iter().find(|o| o.kind == Kind::Configuration && outline::has_comments(&text[o.span.clone()]));
        if let Some(configuration) = configuration {
            found.push(not_carried(
                span(file, text, "", configuration.span.start, configuration.span.end),
                format!("not exported: the comments inside CONFIGURATION {}", configuration.name),
                "PLCopen XML has no place for them; they stay in this file as long as the task is not changed in the PLC tool.",
            ));
        }
    }
    if refused(&found) {
        return Err(found);
    }
    let configurations = exchange.sources.iter().flat_map(|(_, _, outline)| &outline.objects).filter_map(|object| match &object.content {
        Content::Configuration(configuration) => Some(configuration),
        _ => None,
    });
    let cycles = configurations
        .flat_map(|c| &c.tasks)
        .flat_map(|task| task.programs.iter().map(move |instance| (task, instance)))
        .map(|(task, instance)| Cycle {
            task: task.name.clone(),
            interval: interval(task),
            priority: task.priority.clone(),
            program: instance.program.clone(),
        })
        .collect();
    let xml = write::document(connection, &exchange);
    Ok(Exported { xml, points: points(&project, logic), cycles, diagnostics: found })
}

fn not_carried(location: iron_config::diag::Location, message: String, hint: &str) -> Diagnostic {
    diagnostic(PLC_NOT_CARRIED, location, message, hint.to_string())
}

fn compact(text: &str) -> String {
    if text.contains(['\'', '"']) {
        text.to_string()
    } else {
        let text: String = text.split_whitespace().collect();
        let value = text.split_once('#').filter(|(ty, _)| outline::elementary(ty).is_some_and(|ty| ty != Type::Elementary("TIME".into())));
        without_outer_parentheses(value.map_or(text.as_str(), |(_, value)| value)).to_string()
    }
}

fn without_outer_parentheses(text: &str) -> &str {
    let Some(inner) = text.strip_prefix('(').and_then(|text| text.strip_suffix(')')) else { return text };
    let mut depth = 0_i32;
    let closes_early = inner.chars().any(|c| {
        depth += i32::from(c == '(') - i32::from(c == ')');
        depth < 0
    });
    if closes_early {
        text
    } else {
        without_outer_parentheses(inner)
    }
}

fn plain_initial(initial: &Initial) -> Initial {
    match initial {
        Initial::Simple(value) => Initial::Simple(compact(value)),
        Initial::Array(values) => Initial::Array(values.iter().map(|(count, value)| (count.clone(), plain_initial(value))).collect()),
        Initial::Structure(members) => {
            Initial::Structure(members.iter().map(|(name, value)| (name.clone(), plain_initial(value))).collect())
        }
    }
}

fn plain_type(ty: &Type) -> Type {
    match ty {
        Type::Array { dimensions, of } => Type::Array {
            dimensions: dimensions.iter().map(|(lower, upper)| (compact(lower), compact(upper))).collect(),
            of: Box::new(plain_type(of)),
        },
        Type::Subrange { of, lower, upper } => Type::Subrange { of: of.clone(), lower: compact(lower), upper: compact(upper) },
        Type::Structure(members) => Type::Structure(members.iter().map(plain_variable).collect()),
        other => other.clone(),
    }
}

fn plain_variable(variable: &Variable) -> Variable {
    Variable { name: variable.name.clone(), ty: plain_type(&variable.ty), initial: variable.initial.as_ref().map(plain_initial) }
}

fn gathered(sections: &[Section]) -> Vec<Section> {
    let plain = |s: &Section| Section { variables: s.variables.iter().map(plain_variable).collect(), ..s.clone() };
    joined(sections.iter().map(plain))
}

fn joined(sections: impl Iterator<Item = Section>) -> Vec<Section> {
    let mut gathered: BTreeMap<_, Vec<Variable>> = BTreeMap::new();
    for section in sections {
        gathered.entry((section.scope, section.storage)).or_default().extend(section.variables);
    }
    let filled = gathered.into_iter().filter(|(_, variables)| !variables.is_empty());
    filled.map(|((scope, storage), variables)| Section { scope, storage, variables }).collect()
}

fn difference(one: &Content, other: &Content) -> Option<String> {
    let whole = |content: &Content| match content {
        Content::Type { ty: Type::Structure(members), .. } => {
            members.iter().map(|m| plain_variable(m).to_string().trim_end_matches(";\n").to_string()).collect()
        }
        Content::Type { ty, initial } => {
            let ty = plain_type(ty);
            vec![initial.as_ref().map_or_else(|| ty.to_string(), |initial| format!("{ty} := {}", plain_initial(initial)))]
        }
        Content::Unit { returns, sections } => {
            let of_sections = gathered(sections).into_iter().flat_map(|section| {
                let place = section
                    .storage
                    .map_or_else(|| section.scope.keyword().to_string(), |s| format!("{} {}", section.scope.keyword(), s.keyword()));
                section.variables.into_iter().map(move |variable| format!("{} in {place}", variable.to_string().trim_end_matches(";\n")))
            });
            returns.iter().map(|ty| plain_type(ty).to_string()).chain(of_sections).collect()
        }
        Content::Configuration(_) => Vec::new(),
    };
    let (one, other): (Vec<String>, Vec<String>) = (whole(one), whole(other));
    if one == other {
        return None;
    }
    let only_in = |these: &[String], those: &[String]| {
        let known: BTreeSet<&String> = those.iter().collect();
        these.iter().find(|part| !known.contains(part)).cloned()
    };
    only_in(&one, &other).or_else(|| only_in(&other, &one)).or_else(|| Some("the order of its variables".to_string()))
}

struct Merge<'a> {
    files: &'a Files,
    connection: &'a str,
    sources: Vec<(&'a str, &'a str, Outline)>,
    edits: BTreeMap<String, Vec<(Range<usize>, String)>>,
    imported: Imported,
}

pub fn import(files: &Files, connection: &str, file: &str, xml: &str) -> Result<Imported, Vec<Diagnostic>> {
    let arrived = read::read(file, xml);
    if refused(&arrived.diagnostics) {
        return Err(arrived.diagnostics);
    }
    let mut merge = Merge {
        files,
        connection,
        sources: sources(files, connection)?,
        edits: BTreeMap::new(),
        imported: Imported { diagnostics: arrived.diagnostics, ..Imported::default() },
    };
    if arrived.objects.is_empty() && arrived.tasks.is_empty() && arrived.globals.is_empty() {
        let hint = "Tick the program's objects in the PLC tool's export dialog and export again.".to_string();
        let empty = diagnostic(PLC_EXCHANGE, start_of(file), "the file holds no program, type, or task".to_string(), hint);
        return Err(vec![empty]);
    }
    let mut twice: BTreeMap<String, usize> = BTreeMap::new();
    for incoming in &arrived.objects {
        *twice.entry(incoming.object.name.to_ascii_lowercase()).or_default() += 1;
    }
    if let Some((name, _)) = twice.iter().find(|(_, count)| **count > 1) {
        let hint = "Export one application at a time.".to_string();
        let said = diagnostic(PLC_EXCHANGE, start_of(file), format!("the file declares {name} more than once"), hint);
        return Err(vec![said]);
    }
    for incoming in &arrived.objects {
        merge.object(incoming);
    }
    merge.configuration(arrived.application, arrived.tasks, arrived.globals);
    let named = |name: &str| twice.contains_key(&name.to_ascii_lowercase());
    let here = merge.sources.iter().flat_map(|(_, _, outline)| &outline.objects);
    let kept = here.filter(|o| o.kind != Kind::Configuration && !named(&o.name)).map(|o| format!("{} {}", o.kind.keyword(), o.name));
    merge.imported.not_in_the_export.extend(kept);
    let imported = merge.finish();
    let vendored = imported.files.keys().filter_map(|changed| Some((changed, in_package(changed)?.0)));
    let vendored: Vec<Diagnostic> = vendored
        .map(|(changed, package)| {
            let hint = "Undo the change in the PLC tool, or copy the block into plc/ under a name of your own and use that.".to_string();
            diagnostic(PLC_EXCHANGE, start_of(changed), format!("the export changes a block of package '{package}'"), hint)
        })
        .collect();
    if vendored.is_empty() {
        Ok(imported)
    } else {
        Err(vendored)
    }
}

impl Merge<'_> {
    fn edit(&mut self, file: &str, range: Range<usize>, text: &str) {
        let windows = self.files.get(file).is_some_and(|whole| whole.contains("\r\n"));
        let text = if windows { text.replace("\r\n", "\n").replace('\n', "\r\n") } else { text.to_string() };
        self.edits.entry(file.to_string()).or_default().push((range, text));
    }

    fn comments_lost(&mut self, file: &str, text: &str, span_of: &Range<usize>, what: &str) {
        if outline::has_comments(&text[span_of.clone()]) {
            self.imported.diagnostics.push(not_carried(
                span(file, text, "", span_of.start, span_of.end),
                format!("the comments in the declaration of {what} are lost: the export does not have them"),
                TURN_ON_PLAIN_TEXT,
            ));
        }
    }

    fn comments_not_carried(&mut self, incoming: &Incoming, file: &str, ours: &str, what: &str) {
        let ours = outline::comments(ours);
        let is_missing = |comment: &&str| !ours.contains(&outline::words_of_a_comment(comment));
        let missing: Vec<&str> = incoming.comments.iter().map(String::as_str).filter(is_missing).collect();
        if let Some(first) = missing.first() {
            let short: String = first.chars().take(MAX_QUOTED).collect();
            let more = if missing.len() > 1 { format!(" and {} more", missing.len() - 1) } else { String::new() };
            self.imported.diagnostics.push(not_carried(
                start_of(file),
                format!("not carried: the comment \"{short}\"{more} on the variables of {what}"),
                TURN_ON_PLAIN_TEXT,
            ));
        }
    }

    fn object(&mut self, incoming: &Incoming) {
        let (theirs, text) = (&incoming.object, incoming.text.as_str());
        let what = format!("{} {}", theirs.kind.keyword(), theirs.name);
        let found = self.sources.iter().find_map(|(file, whole, outline)| {
            let ours = outline.objects.iter().find(|o| o.kind != Kind::Configuration && o.name.eq_ignore_ascii_case(&theirs.name))?;
            Some((file.to_string(), *whole, ours.clone()))
        });
        let Some((file, whole, ours)) = found else {
            self.add(&format!("{}.st", theirs.name.to_ascii_lowercase()), text);
            self.comments_not_carried(
                incoming,
                &format!("{PLC_DIR}{}/{}.st", self.connection, theirs.name.to_ascii_lowercase()),
                "",
                &what,
            );
            self.imported.added.push(what);
            return;
        };
        self.comments_not_carried(incoming, &file, &whole[ours.declaration.clone()], &what);
        if incoming.comment_outside {
            self.imported.diagnostics.push(not_carried(
                start_of(&file),
                format!("a comment before or after the declaration of {what} in the PLC tool is not carried"),
                "Move it inside the declaration there and export again, or write it into this file.",
            ));
        }
        let body_differs = ours.kind != theirs.kind || !outline::same_code(&whole[ours.body.clone()], &text[theirs.body.clone()]);
        let declaration_differs = if incoming.plain {
            ours.name != theirs.name || !outline::same_code(&whole[ours.declaration.clone()], &text[theirs.declaration.clone()])
        } else {
            difference(&ours.content, &theirs.content).is_some()
        };
        if !body_differs && !declaration_differs {
            self.imported.unchanged.push(what);
            return;
        }
        if ours.kind != theirs.kind {
            self.edit(&file, ours.span.clone(), text.trim_end());
        } else if theirs.kind == Kind::Type && ours.shares_its_type_block {
            self.edit(&file, ours.span.clone(), &outline::without_its_type_block(text));
        } else {
            if declaration_differs {
                let theirs = &text[theirs.declaration.clone()];
                self.edit(&file, ours.declaration.clone(), if ours.kind == Kind::Type { theirs.trim_end() } else { theirs });
            }
            if body_differs {
                self.edit(&file, ours.body.clone(), &text[theirs.body.clone()]);
            }
        }
        if declaration_differs && !incoming.plain {
            self.comments_lost(&file, whole, &ours.declaration, &what);
        }
        let emptied = theirs.kind != Kind::Type && no_code(&text[theirs.body.clone()]) && !no_code(&whole[ours.body.clone()]);
        if emptied { &mut self.imported.emptied } else { &mut self.imported.changed }.push(what);
    }

    fn add(&mut self, name: &str, text: &str) {
        let file = format!("{PLC_DIR}{}/{name}", self.connection);
        let end = self.files.get(&file).map_or(0, String::len);
        let separator = if self.files.get(&file).is_some_and(|text| !text.is_empty() && !text.ends_with('\n')) { "\n" } else { "" };
        self.edit(&file, end..end, &format!("{separator}{}\n", text.trim_end()));
    }

    fn configuration(&mut self, application: Option<(String, String)>, tasks: Vec<Task>, globals: Vec<Section>) {
        let globals = joined(globals.into_iter());
        let ours = self.sources.iter().find_map(|(file, whole, outline)| {
            outline.objects.iter().find_map(|o| match &o.content {
                Content::Configuration(c) => Some((file.to_string(), *whole, o.clone(), c.clone())),
                _ => None,
            })
        });
        if tasks.is_empty() && globals.is_empty() {
            self.imported.not_in_the_export.extend(ours.map(|(_, _, o, _)| format!("CONFIGURATION {}", o.name)));
            return;
        }
        let Some((file, whole, object, now)) = ours else {
            let (configuration, resource) = application.unwrap_or_default();
            let named = |name: &str, otherwise: &str| if outline::is_name(name) { name.to_string() } else { otherwise.to_string() };
            let content = Configuration { globals, resource: named(&resource, "Application"), processor: "PLC".to_string(), tasks };
            let name = named(&configuration, "Device");
            self.add(NEW_CONFIGURATION, &outline::declaration(Kind::Configuration, &name, &Content::Configuration(content)));
            self.imported.added.push(format!("CONFIGURATION {name}"));
            return;
        };
        let what = format!("CONFIGURATION {}", object.name);
        let missing = |part: &str| format!("the {part} of {what}");
        if tasks.is_empty() {
            self.imported.not_in_the_export.push(missing("tasks"));
        }
        if globals.is_empty() && !now.globals.is_empty() {
            self.imported.not_in_the_export.push(missing("global variables"));
        }
        let comparable = |tasks: &[Task]| {
            let mut shown: Vec<(String, u64, String, Vec<String>)> = tasks
                .iter()
                .map(|t| {
                    let mut programs: Vec<String> = t.programs.iter().map(|p| p.program.to_ascii_lowercase()).collect();
                    programs.sort();
                    (t.name.to_ascii_lowercase(), t.interval_us, t.priority.clone(), programs)
                })
                .collect();
            shown.sort();
            shown
        };
        let same_tasks = tasks.is_empty() || comparable(&tasks) == comparable(&now.tasks);
        let same_globals = globals.is_empty() || gathered(&globals) == gathered(&now.globals);
        if same_tasks && same_globals {
            self.imported.unchanged.push(what);
            return;
        }
        let instances: BTreeMap<String, String> =
            now.tasks.iter().flat_map(|t| &t.programs).map(|p| (p.program.to_ascii_lowercase(), p.name.clone())).collect();
        let mut next = Configuration {
            globals: if same_globals { now.globals.clone() } else { globals },
            tasks: if same_tasks { now.tasks.clone() } else { tasks },
            ..now
        };
        for program in next.tasks.iter_mut().flat_map(|t| &mut t.programs) {
            if let Some(name) = instances.get(&program.program.to_ascii_lowercase()) {
                program.name.clone_from(name);
            }
        }
        self.comments_lost(&file, whole, &object.span, &what);
        self.edit(&file, object.span.clone(), &outline::declaration(Kind::Configuration, &object.name, &Content::Configuration(next)));
        self.imported.changed.push(what);
    }

    fn finish(mut self) -> Imported {
        for (file, mut edits) in self.edits {
            let before = self.files.get(&file).map_or("", String::as_str);
            edits.sort_by_key(|(range, _)| range.start);
            let (mut text, mut at) = (String::with_capacity(before.len()), 0);
            for (range, with) in edits {
                text.push_str(&before[at..range.start]);
                text.push_str(&with);
                at = range.end;
            }
            text.push_str(&before[at..]);
            self.imported.files.insert(file, text);
        }
        self.imported
    }
}

impl Exported {
    #[must_use]
    pub fn text(&self, file: &str) -> String {
        let scheme = self.points.first().and_then(|p| p.address.split_once("://")).map_or("", |(scheme, _)| scheme);
        let mut out = match scheme {
            "opcua" => "Publish these variables over OPC UA: in CODESYS add a symbol configuration and tick them there. IRON reads and writes the nodes:\n",
            "s7" => "TIA Portal does not import PLCopen XML: copy the code from plc/ as SCL sources. IRON reads and writes these addresses:\n",
            "mqtt" => "Send and receive these topics in the PLC program, with the MQTT library of your PLC tool; IRON reads and publishes them, and the code in plc/ does not do it:\n",
            _ => "Map these variables to the PLC's registers in the PLC tool; IRON reads and writes the addresses:\n",
        }
        .to_string();
        let width = |of: fn(&Point) -> &str| self.points.iter().map(|p| of(p).len()).max().unwrap_or(0);
        let (names, types) = (width(|p| &p.variable), width(|p| &p.ty));
        for p in &self.points {
            out.push_str(&format!("  {:names$}  {:types$}  {}  {} {}, {}\n", p.variable, p.ty, p.address, p.kind, p.path, p.flow));
        }
        for c in &self.cycles {
            let Cycle { task, interval, priority, program } = c;
            out.push_str(&format!("Task {task}: calls {program} every {interval}, priority {priority}. Check it after the import.\n"));
        }
        if scheme == "s7" {
            return out;
        }
        out.push_str(&format!("In CODESYS: select Application, then Project > Import PLCopenXML > {file}\n"));
        out
    }
}

impl Imported {
    #[must_use]
    pub fn text(&self) -> String {
        let mut out = String::new();
        for (said, names) in [
            ("changed", &self.changed),
            ("changed, and lost all its code", &self.emptied),
            ("added", &self.added),
            ("not in the export, kept as it is", &self.not_in_the_export),
        ] {
            names.iter().for_each(|name| out.push_str(&format!("  {said}: {name}\n")));
        }
        out.push_str(&format!("  {} unchanged\n", plural(self.unchanged.len(), "declaration")));
        out
    }
}
