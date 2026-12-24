use crate::package;
use iron_config::diag::{Diagnostic, Location, Report, Rule};
use iron_config::diag::{
    PLC_AMBIGUOUS, PLC_COUNTING, PLC_DIRECTION, PLC_DIRECTORY, PLC_NAMES, PLC_PROGRAM, PLC_SOURCE, PLC_TYPE, PLC_UNASSIGNED, PLC_UNBOUND,
    PLC_UNREAD, PLC_UNSIMULATED, PLC_VARIABLE,
};
use iron_config::model::{Declaration, Project, Source};
use iron_config::schema::{self, in_package};
use iron_config::yaml::{self, line_col};
use iron_config::Files;
use iron_domain::path::{CommandPath, TagPath};
use iron_domain::TagType;
use iron_logic::{st_type, Problem, Program, Refused, Role, Variable, COMPILER};
use std::collections::{BTreeMap, BTreeSet, HashSet};

pub const PLC_DIR: &str = "plc/";
const EXTENSION: &str = ".st";
const NAMES: &str = "/names.yaml";
const BYTE_ORDER_MARK: char = '\u{feff}';
const UNDECODABLE: char = char::REPLACEMENT_CHARACTER;

#[must_use]
pub fn is_source(file: &str) -> bool {
    let hidden = file.rsplit('/').next().is_some_and(|name| name.starts_with('.'));
    file.starts_with(PLC_DIR) && !hidden && file.to_ascii_lowercase().ends_with(EXTENSION)
}

#[must_use]
pub fn is_shared(file: &str) -> bool {
    let inner = in_package(file).map_or(file, |(_, inner)| inner);
    is_source(inner) && !inner[PLC_DIR.len()..].contains('/')
}

pub(crate) fn is_compiled_with(file: &str, connection: &str) -> bool {
    let own = || file.strip_prefix(PLC_DIR).and_then(|inner| inner.strip_prefix(connection)).is_some_and(|inner| inner.starts_with('/'));
    is_shared(file) || (is_source(file) && own())
}

#[must_use]
pub fn is_part_of_a_program(file: &str) -> bool {
    is_source(file) || is_yaml_beside_a_program(file)
}

fn is_yaml_beside_a_program(file: &str) -> bool {
    let hidden = file.rsplit('/').next().is_some_and(|name| name.starts_with('.'));
    file.starts_with(PLC_DIR) && !hidden && schema::is_yaml(&file.to_ascii_lowercase())
}

#[must_use]
pub fn names_of(file: &str) -> Option<&str> {
    file.strip_prefix(PLC_DIR)?.strip_suffix(NAMES).filter(|connection| !connection.contains('/'))
}

#[must_use]
pub fn decode(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(&text).to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    FieldToPlc,
    PlcToScada,
    CommandToPlc,
}

impl Flow {
    #[must_use]
    pub fn describe(self) -> &'static str {
        match self {
            Flow::FieldToPlc => "the program reads it",
            Flow::PlcToScada => "the program computes it",
            Flow::CommandToPlc => "a command writes it, the program reads it",
        }
    }
}

#[derive(Debug, Clone)]
pub struct BoundTag {
    pub path: TagPath,
    pub variable: Variable,
    pub flow: Flow,
}

#[derive(Debug, Clone)]
pub struct BoundCommand {
    pub path: CommandPath,
    pub variable: Variable,
}

#[derive(Debug, Clone)]
pub struct Logic {
    pub connection: String,
    pub program: Program,
    pub tags: Vec<BoundTag>,
    pub commands: Vec<BoundCommand>,
}

impl Logic {
    #[must_use]
    pub fn directory(&self) -> String {
        format!("{PLC_DIR}{}/", self.connection)
    }
}

pub struct Checked {
    pub project: Project,
    pub report: Report,
    pub logic: Vec<Logic>,
}

#[must_use]
pub fn validate(files: &Files) -> Report {
    check(files).report
}

#[must_use]
pub fn check(files: &Files) -> Checked {
    let iron_config::Checked { project, mut report, .. } = iron_config::check(files);
    let configuration_is_valid = report.is_valid();
    report.diagnostics.extend(package::check(files));
    let mut directories: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
    let mut shared: Vec<(&str, &str)> = Vec::new();
    for (file, text) in files {
        if is_shared(file) {
            shared.push((file, text));
        } else if is_source(file) {
            let (connection, _) = file[PLC_DIR.len()..].split_once('/').unwrap_or_default();
            directories.entry(connection).or_default().push((file, text));
        }
    }
    if directories.is_empty() {
        for (file, _) in shared.iter().filter(|(file, _)| is_source(file)) {
            report.diagnostics.push(diagnostic(
                PLC_DIRECTORY,
                start_of(file),
                format!("no PLC runs {file}"),
                format!("A file directly in {PLC_DIR} is shared by the programs in {PLC_DIR}<connection>/, and there is none. Put the program there, in a directory named after the PLC's connection in config/connections.yaml."),
            ));
        }
    }
    for (file, connection) in files.keys().filter_map(|file| Some((file, names_of(file)?))) {
        if !directories.contains_key(connection) {
            let message = format!("{file} names the variables of a program that is not in {PLC_DIR}{connection}/");
            report.diagnostics.push(diagnostic(PLC_NAMES, start_of(file), message, "Add the program, or delete this file.".to_string()));
        }
    }
    for file in files.keys().filter(|file| is_yaml_beside_a_program(file) && names_of(file).is_none()) {
        let hint = format!("Rename or move it to {PLC_DIR}<connection>{NAMES}, or delete it.");
        report.diagnostics.push(diagnostic(
            PLC_NAMES,
            start_of(file),
            format!("{file} is not read: a program has one file of names"),
            hint,
        ));
    }
    let mut logic = Vec::new();
    for (connection, mut sources) in directories {
        sources.extend(&shared);
        let undecodable: Vec<Diagnostic> = sources.iter().filter_map(|(file, text)| not_utf8(file, text)).collect();
        if !undecodable.is_empty() {
            report.diagnostics.extend(undecodable);
            continue;
        }
        let program = match Program::compile(&sources) {
            Ok(program) => program,
            Err(refused) => {
                report.diagnostics.extend(refusals(&sources, &refused));
                continue;
            }
        };
        if !configuration_is_valid {
            continue;
        }
        if !project.connections.keys().any(|alias| alias.as_str() == connection) {
            let known: Vec<&str> = project.connections.keys().map(|alias| alias.as_str()).collect();
            report.diagnostics.push(diagnostic(
                PLC_DIRECTORY,
                start_of(sources[0].0),
                format!("{PLC_DIR}{connection}/ names no connection"),
                format!("Name the directory after the PLC's entry in config/connections.yaml ({}).", listed(&known)),
            ));
            continue;
        }
        let mut binding = Binding::new(&program, files, connection);
        let commands = binding.commands(&project, connection);
        let tags = binding.tags(&project, connection, &commands);
        binding.names_without_a_tag();
        binding.unbound_inputs(&sources);
        binding.unsimulated(&sources);
        binding.counting_assumed(&sources);
        binding.wrong_way(&sources, &tags, &commands);
        report.diagnostics.append(&mut binding.diagnostics);
        logic.push(Logic { connection: connection.to_string(), program, tags, commands });
    }
    let mut said = HashSet::with_capacity(report.diagnostics.len());
    report.diagnostics.retain(|d| said.insert(d.clone()));
    Checked { project, report, logic }
}

pub(crate) fn listed(names: &[&str]) -> String {
    if names.is_empty() {
        "it has none".to_string()
    } else {
        names.join(", ")
    }
}

pub(crate) fn diagnostic(rule: Rule, location: Location, message: String, hint: String) -> Diagnostic {
    Diagnostic { code: rule.code, severity: rule.severity(), location, message, hint, requirement: rule.requirement, docs: rule.docs }
}

pub(crate) fn start_of(file: &str) -> Location {
    Location { file: file.to_string(), path: String::new(), line: 1, col: 1, end_line: 1, end_col: 1 }
}

pub(crate) fn span(file: &str, text: &str, path: &str, start: usize, end: usize) -> Location {
    let ((line, col), (end_line, end_col)) = (line_col(text, start), line_col(text, end.max(start)));
    Location { file: file.to_string(), path: path.to_string(), line, col, end_line, end_col }
}

fn refusals(sources: &[(&str, &str)], refused: &Refused) -> Vec<Diagnostic> {
    let whole = |message: String, hint: &str| vec![diagnostic(PLC_PROGRAM, start_of(sources[0].0), message, hint.to_string())];
    match refused {
        Refused::Source(problems) => problems.iter().map(|p| problem(sources, p)).collect(),
        Refused::Programs(n) => whole(
            format!("the directory runs {n} program instances; exactly one is supported"),
            "Declare one PROGRAM instance in the CONFIGURATION, and call the other logic from it as function blocks.",
        ),
        Refused::CompilerStopped => whole(
            format!("{COMPILER} stopped on this program without a diagnostic"),
            "This is a fault of the compiler, not a verdict on the program. Take out the last change to find what it stops on.",
        ),
        Refused::NoMemory => whole(
            "there is not enough free memory to check this program".to_string(),
            "The compiler needs 256 MB of address space for its stack, and more for a large program: close other programs, or raise the process's memory limit.",
        ),
        Refused::StillBusy => whole(
            "this program was not checked: the check of an earlier one ran out of time and is still running".to_string(),
            "Try again in a minute. Restarting this `iron` command ends the earlier check at once.",
        ),
        Refused::TimeRanOut(time) => whole(
            format!("{COMPILER} did not finish checking this program in {} s", time.as_secs()),
            "Split its longest expressions, calls, and blocks, and leave out the blocks and libraries it does not use. If the computer is busy or slow, try again when it is free.",
        ),
        Refused::NoCycleTime => whole(
            "the program has no cycle time".to_string(),
            "Write a task.st beside the program: a CONFIGURATION with TASK main_task(INTERVAL := T#100ms, PRIORITY := 1) and run the program in it.",
        ),
        Refused::CycleTime(interval) => whole(
            format!("the task's interval ({interval:?}) is not a whole number of milliseconds"),
            "Simulated time counts milliseconds: use an INTERVAL such as T#10ms or T#100ms.",
        ),
    }
}

pub(crate) fn problem(sources: &[(&str, &str)], p: &Problem) -> Diagnostic {
    let (file, text) = sources.iter().find(|(file, _)| *file == p.file).unwrap_or(&sources[0]);
    let page =
        p.code.as_ref().map(|code| format!("{COMPILER} reports {code}: https://www.ironplc.com/reference/compiler/problems/{code}.html"));
    let hint = [Some(p.help.clone()).filter(|help| !help.is_empty()), page].into_iter().flatten().collect::<Vec<_>>().join(" ");
    diagnostic(PLC_SOURCE, span(file, text, "", p.start, p.end), p.message.clone(), hint)
}

fn not_utf8(file: &str, text: &str) -> Option<Diagnostic> {
    let start = text.find(UNDECODABLE)?;
    Some(diagnostic(
        PLC_SOURCE,
        span(file, text, "", start, start + UNDECODABLE.len_utf8()),
        format!("{file} is not UTF-8 text"),
        "Save it as UTF-8 in the PLC tool or an editor; older Windows tools write the system's code page.".to_string(),
    ))
}

fn declaration_in(sources: &[(&str, &str)], name: &str) -> Location {
    let at = sources.iter().find_map(|(file, text)| Some((file, text, word(text, name)?)));
    at.map_or_else(|| start_of(sources[0].0), |(file, text, start)| span(file, text, name, start, start + name.len()))
}

fn variable_name(path: &str) -> String {
    path.replace('.', "_")
}

struct GivenName {
    variable: String,
    at: Location,
    used: bool,
}

struct Binding<'a> {
    program: &'a Program,
    diagnostics: Vec<Diagnostic>,
    names_file: String,
    given: BTreeMap<String, GivenName>,
    named: BTreeMap<String, String>,
}

struct Side<'a> {
    what: &'a str,
    path: &'a str,
    ty: TagType,
    declaration: Option<&'a Declaration>,
}

fn on_connection(source: Option<&Source>, connection: &str) -> bool {
    source.and_then(Source::device).is_some_and(|address| address.host() == connection)
}

fn given_names(file: &str, text: &str) -> (BTreeMap<String, GivenName>, Vec<Diagnostic>) {
    let said = |start: usize, end: usize, message: String| {
        diagnostic(PLC_NAMES, span(file, text, "", start, end), message, "Write one line for each: pump_1.fault: xP1_Flt".to_string())
    };
    let (root, problems) = yaml::parse(text);
    let mut diagnostics: Vec<Diagnostic> = problems.into_iter().map(|p| said(p.span.start, p.span.end, p.message)).collect();
    let mut given = BTreeMap::new();
    let entries = root.as_ref().map(|root| root.entries().ok_or(root.span));
    match entries {
        Some(Err(at)) if diagnostics.is_empty() => {
            diagnostics.push(said(at.start, at.end, format!("{file} is not a list of tags and variables")));
        }
        Some(Ok(entries)) => {
            for entry in entries {
                match entry.value.as_str() {
                    Some(variable) => {
                        let at = span(file, text, &entry.key, entry.key_span.start, entry.key_span.end);
                        given.insert(entry.key.clone(), GivenName { variable: variable.to_string(), at, used: false });
                    }
                    None => diagnostics.push(said(entry.key_span.start, entry.key_span.end, format!("{} names no variable", entry.key))),
                }
            }
        }
        _ => {}
    }
    (given, diagnostics)
}

impl<'a> Binding<'a> {
    fn new(program: &'a Program, files: &Files, connection: &str) -> Binding<'a> {
        let names_file = format!("{PLC_DIR}{connection}{NAMES}");
        let (given, diagnostics) = files.get(&names_file).map(|text| given_names(&names_file, text)).unwrap_or_default();
        Binding { program, diagnostics, names_file, given, named: BTreeMap::new() }
    }

    fn names_without_a_tag(&mut self) {
        let unused = self.given.iter().filter(|(_, name)| !name.used);
        let said = unused.map(|(path, name)| {
            let message = format!("{path} is no tag or command of this PLC");
            diagnostic(PLC_NAMES, name.at.clone(), message, "Use the full path, as iron explain prints it, or delete the line.".to_string())
        });
        self.diagnostics.extend(said);
    }

    fn own_variable(&mut self, side: &Side, name: &str, at: &Location) -> Option<Variable> {
        let mut found = self.program.variables().iter().filter(|v| v.name().eq_ignore_ascii_case(name));
        let (message, hint) = match (found.next(), found.next()) {
            (Some(variable), None) if variable.is_elementary() => return Some(variable.clone()),
            (Some(variable), None) => (
                format!("{name} is {}, and a {} holds one value", variable.type_name(), side.what),
                "Copy the member or element into a variable of its own in the program.",
            ),
            (Some(_), Some(_)) => (format!("the program declares {name} more than once"), "Rename one of them in the program."),
            (None, _) => (
                format!("the program has no variable {name}"),
                "Name a variable of the PROGRAM or a global variable, without the name of its list.",
            ),
        };
        self.diagnostics.push(diagnostic(PLC_NAMES, at.clone(), format!("{} {}: {message}", side.what, side.path), hint.to_string()));
        None
    }

    fn can_be_driven(&mut self, side: &Side, variable: &Variable) -> bool {
        if variable.is_writable() {
            return true;
        }
        self.report(
            PLC_NAMES,
            side,
            format!(
                "{} {} drives {}, which the compiler holds constant: it has an initial value and the program never assigns it",
                side.what,
                side.path,
                variable.name()
            ),
            format!("Declare {} in VAR_INPUT of the program or in VAR_GLOBAL, or remove its initial value.", variable.name()),
        );
        false
    }

    fn commands(&mut self, project: &Project, connection: &str) -> Vec<BoundCommand> {
        let mut bound = Vec::new();
        for (path, command) in project.commands.iter().filter(|(_, c)| on_connection(Some(&c.target), connection)) {
            let side = Side { what: "command", path: path.as_str(), ty: command.def.ty, declaration: project.declared.commands.get(path) };
            let Some(variable) = self.variable(&side) else { continue };
            if self.given.contains_key(path.as_str()) && matches!(variable.role(), Role::Internal | Role::Global) {
                if !self.can_be_driven(&side, &variable) {
                    continue;
                }
            } else if variable.role() != Role::Input {
                self.report(
                    PLC_DIRECTION,
                    &side,
                    format!("command {path} writes {}, which is not a VAR_INPUT of the program", variable.name()),
                    format!("Declare {} in the program's VAR_INPUT: a command asks, and the program decides.", variable.name()),
                );
                continue;
            }
            bound.push(BoundCommand { path: path.clone(), variable });
        }
        bound
    }

    fn tags(&mut self, project: &Project, connection: &str, commands: &[BoundCommand]) -> Vec<BoundTag> {
        let commanded: BTreeSet<&str> = commands.iter().map(|c| c.variable.name()).collect();
        let mut bound = Vec::new();
        for (path, tag) in project.tags.iter().filter(|(_, t)| on_connection(t.source.as_ref(), connection)) {
            let side = Side { what: "tag", path: path.as_str(), ty: tag.ty, declaration: project.declared.tags.get(path) };
            let Some(variable) = self.variable(&side) else { continue };
            let driven = match variable.role() {
                Role::Input => true,
                Role::Output => false,
                Role::Internal | Role::Global => variable.assigned().is_none(),
            };
            let field_input = driven && !commanded.contains(variable.name());
            if field_input && !self.can_be_driven(&side, &variable) {
                continue;
            }
            let flow = match (field_input, driven) {
                (true, _) => Flow::FieldToPlc,
                (false, true) => Flow::CommandToPlc,
                (false, false) => Flow::PlcToScada,
            };
            bound.push(BoundTag { path: path.clone(), variable, flow });
        }
        bound
    }

    fn variable(&mut self, side: &Side) -> Option<Variable> {
        let given = self.given.get_mut(side.path).map(|name| {
            name.used = true;
            (name.variable.clone(), name.at.clone())
        });
        let name = given.as_ref().map_or_else(|| variable_name(side.path), |(name, _)| name.clone());
        let key = name.to_ascii_lowercase();
        if let Some(other) = self.named.insert(key, side.path.to_string()).filter(|other| other != side.path) {
            self.report(
                PLC_AMBIGUOUS,
                side,
                format!("{} and {other} are both the variable {name} in the PLC program", side.path),
                format!(
                    "Rename one of them, or give each its variable in {}: a dot becomes an underscore, and Structured Text ignores case.",
                    self.names_file
                ),
            );
            return None;
        }
        let program = self.program;
        if let Some((name, at)) = given {
            return self.own_variable(side, &name, &at).filter(|variable| self.agrees_on_the_type(side, variable));
        }
        let found = program.variables().iter().find(|v| v.name().eq_ignore_ascii_case(&name));
        let Some(variable) = found.filter(|v| matches!(v.role(), Role::Input | Role::Output)) else {
            let section = if side.what == "command" { "VAR_INPUT" } else { "VAR_OUTPUT (or VAR_INPUT, when the field drives it)" };
            let message = match found {
                Some(_) => format!("{} {} is {name} in the PLC program, which is not in its VAR_INPUT or VAR_OUTPUT", side.what, side.path),
                None => format!("{} {} has no variable {name} in the PLC program", side.what, side.path),
            };
            self.report(
                PLC_VARIABLE,
                side,
                message,
                format!(
                    "Declare {name} : {}; in the program's {section}, or name the program's own variable for it in {}.",
                    st_type(side.ty),
                    self.names_file
                ),
            );
            return None;
        };
        self.agrees_on_the_type(side, variable).then(|| variable.clone())
    }

    fn agrees_on_the_type(&mut self, side: &Side, variable: &Variable) -> bool {
        let name = variable.name();
        if !variable.carries(side.ty) {
            self.report(
                PLC_TYPE,
                side,
                format!(
                    "{} {} is {}, but the PLC program declares {name} : {}",
                    side.what,
                    side.path,
                    side.ty.name(),
                    variable.type_name()
                ),
                format!("Declare {name} : {}; or correct the {}'s type.", st_type(side.ty), side.what),
            );
            return false;
        }
        true
    }

    fn counting_assumed(&mut self, sources: &[(&str, &str)]) {
        if let Some(assumed) = self.program.counting_assumed() {
            self.diagnostics.push(Diagnostic {
                code: PLC_COUNTING.code,
                severity: PLC_COUNTING.severity(),
                requirement: PLC_COUNTING.requirement,
                ..problem(sources, assumed)
            });
        }
    }

    fn unsimulated(&mut self, sources: &[(&str, &str)]) {
        for (name, site) in self.program.unsimulated() {
            let text = sources.iter().find(|(file, _)| *file == site.file).map_or("", |(_, text)| text);
            self.diagnostics.push(diagnostic(
                PLC_UNSIMULATED,
                span(&site.file, text, "", site.start, site.end),
                format!("IRON does not simulate what the attribute {name} does"),
                "Check in the PLC tool what it changes there: a scenario passes or fails as if it were absent.".to_string(),
            ));
        }
    }

    fn unbound_inputs(&mut self, sources: &[(&str, &str)]) {
        let unbound: Vec<&Variable> = self
            .program
            .variables()
            .iter()
            .filter(|v| v.role() == Role::Input || v.address().is_some_and(|address| address.starts_with("%I")))
            .filter(|v| !self.named.contains_key(&v.name().to_ascii_lowercase()))
            .collect();
        for variable in unbound {
            let name = variable.name();
            self.diagnostics.push(diagnostic(
                PLC_UNBOUND,
                declaration_in(sources, name),
                format!("no tag or command is the program's input {name}; it keeps its initial value in iron test --sim"),
                "Add a tag for a field signal or a command for an operator's request, or make it an internal VAR.".to_string(),
            ));
        }
    }

    fn wrong_way(&mut self, sources: &[(&str, &str)], tags: &[BoundTag], commands: &[BoundCommand]) {
        for BoundTag { path, variable, flow } in tags {
            let name = variable.name();
            match (flow, variable.role(), variable.assigned()) {
                (Flow::FieldToPlc, _, Some(site)) => {
                    let text = sources.iter().find(|(file, _)| *file == site.file).map_or("", |(_, text)| text);
                    self.diagnostics.push(diagnostic(
                        PLC_DIRECTION,
                        span(&site.file, text, name, site.start, site.end),
                        format!("the program assigns its own VAR_INPUT {name}, but the field drives the tag {path}"),
                        format!("Declare {name} in VAR_OUTPUT if the program computes it, or assign another variable."),
                    ));
                }
                (Flow::PlcToScada, Role::Output, None) => self.diagnostics.push(diagnostic(
                    PLC_UNASSIGNED,
                    declaration_in(sources, name),
                    format!("the program never assigns its VAR_OUTPUT {name}, so the tag {path} never changes"),
                    format!("Assign {name} in the program, or declare it in VAR_INPUT if the field drives it."),
                )),
                _ => {}
            }
        }
        let inputs = tags.iter().filter(|t| t.flow == Flow::FieldToPlc).map(|t| (t.path.as_str(), &t.variable));
        let inputs = inputs.chain(commands.iter().map(|c| (c.path.as_str(), &c.variable)));
        for (path, variable) in inputs.filter(|(_, variable)| !variable.is_read() && variable.assigned().is_none()) {
            let name = variable.name();
            self.diagnostics.push(diagnostic(
                PLC_UNREAD,
                declaration_in(sources, name),
                format!("the program never reads {name}, so {path} has no effect on it"),
                format!("Use {name} in the program, or declare it in VAR_OUTPUT if the program computes it."),
            ));
        }
    }

    fn report(&mut self, rule: Rule, side: &Side, message: String, hint: String) {
        let mut location = start_of("");
        if let Some(at) = side.declaration.map(Declaration::at) {
            let width = side.path.rsplit('.').next().map_or(0, |leaf| leaf.chars().count());
            location = Location {
                file: at.file.clone(),
                path: side.path.to_string(),
                line: at.line,
                col: at.col,
                end_line: at.line,
                end_col: at.col + width,
            };
        }
        self.diagnostics.push(diagnostic(rule, location, message, hint));
    }
}

fn word(text: &str, name: &str) -> Option<usize> {
    let (text, name) = (text.to_ascii_lowercase(), name.to_ascii_lowercase());
    let part = |c: char| c.is_ascii_alphanumeric() || c == '_';
    text.match_indices(&name).map(|(at, _)| at).find(|&at| {
        let (before, after) = (text[..at].chars().next_back(), text[at + name.len()..].chars().next());
        !before.is_some_and(part) && !after.is_some_and(part)
    })
}
