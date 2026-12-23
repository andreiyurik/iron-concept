mod alarms;
mod commands;
mod connections;
mod dashboards;
mod expressions;
mod historian;
mod instances;
mod mimics;
mod notifications;
mod origin;
mod process;
mod rule_reach;
mod rules;
mod shared;
mod tags;
mod types;

use crate::diag::{self, Diagnostic, Location, Report, Rule, Severity};
use crate::files::Files;
use crate::model::{AlarmInfo, Connection, Position, Project, Setting};
use crate::protocol::{Access, Address};
use crate::schema::{self, FileKind, Kind, CONFIG_DIR, FILES, TYPES};
use crate::yaml::{self, Lines, Node, Span};
use iron_domain::alarm::NamedAlarm;
use iron_domain::expr::{Expr, Type};
use iron_domain::path::CommandPath;
use iron_domain::TagType;
use origin::Origins;
use std::collections::{BTreeMap, BTreeSet};
use types::{TypeFile, QUOTE_BRACES};

pub(crate) use shared::DURATION_HINT;

pub use connections::missing_passwords;
pub use notifications::{missing_secrets, TELEGRAM_TOKEN_VARIABLE};
pub use types::argument;

struct Pending {
    file: String,
    path: String,
    span: Span,
    expr: Expr,
    want: Type,
    tag: Option<String>,
}

struct Validator<'a> {
    files: &'a Files,
    lines: BTreeMap<&'a str, Lines<'a>>,
    diags: Vec<Diagnostic>,
    project: Project,
    pending: Vec<Pending>,
    processes: Vec<process::ProcessSite>,
    feedback: Vec<FeedbackRef>,
    rule_writes: BTreeMap<String, Vec<rule_reach::RuleWrite>>,
    max_step_spans: BTreeMap<String, Span>,
    waits: Vec<Wait>,
    commands: BTreeSet<String>,
    connections: BTreeMap<String, Connection>,
    uses: Vec<ConnectionUse>,
    types: BTreeMap<String, TypeFile<'a>>,
    instances: Vec<instances::Written<'a>>,
    instance_by_name: BTreeMap<String, usize>,
    origins: Origins<'a>,
    expanded: instances::Expanded,
    dashboards: BTreeMap<String, dashboards::Written<'a>>,
}

#[derive(Clone)]
struct FeedbackRef {
    file: String,
    path: String,
    span: Span,
    tag: String,
    ty: Option<TagType>,
    unit: Option<String>,
    target: Option<Address>,
}

struct Wait {
    file: String,
    command: CommandPath,
    target: Span,
    feedback_timeout: Option<Span>,
}

struct ConnectionUse {
    file: String,
    path: String,
    span: Span,
    address: Address,
    ty: Option<TagType>,
    access: Access,
}

type Alarms = (Vec<NamedAlarm>, BTreeMap<String, AlarmInfo>, Vec<Setting>);

pub struct Checked {
    pub report: Report,
    pub project: Project,
}

#[must_use]
pub fn validate(files: &Files) -> Report {
    check(files).report
}

#[must_use]
pub fn check(files: &Files) -> Checked {
    let mut v = Validator::new(files);
    let mut connections = None;
    for (file, src) in files.iter().filter(|(f, _)| schema::is_yaml(f)) {
        match FileKind::of(file) {
            Some(kind) => {
                let Some(root) = v.read(file, src) else { continue };
                if kind.kind == Kind::Connections {
                    connections = Some((file, root));
                } else {
                    v.file(kind.kind, file, &root);
                }
            }
            None if file.starts_with(CONFIG_DIR) => v.not_validated(file),
            None => {}
        }
    }
    v.expand_instances();
    if let Some((file, root)) = &connections {
        v.file(Kind::Connections, file, root);
    }
    v.check_expressions();
    v.order_derived();
    v.check_processes();
    v.check_feedback();
    v.check_waits();
    v.warn_of_one_device_twice();
    v.check_rule_reach();
    v.check_connections();
    v.check_commanded_connections();
    v.mimics();
    v.check_dashboards();
    v.report_expanded();
    v.diags.sort_by_key(|d| (d.location.file.clone(), d.location.line, d.location.col));
    let report = Report { tags: v.project.tags.len(), commands: v.commands.len(), diagnostics: v.diags };
    Checked { report, project: v.project }
}

impl<'a> Validator<'a> {
    fn new(files: &'a Files) -> Validator<'a> {
        Validator {
            files,
            lines: files.iter().map(|(file, src)| (file.as_str(), Lines::of(src))).collect(),
            diags: Vec::new(),
            project: Project::default(),
            pending: Vec::new(),
            processes: Vec::new(),
            feedback: Vec::new(),
            rule_writes: BTreeMap::new(),
            max_step_spans: BTreeMap::new(),
            waits: Vec::new(),
            commands: BTreeSet::new(),
            connections: BTreeMap::new(),
            uses: Vec::new(),
            types: BTreeMap::new(),
            instances: Vec::new(),
            instance_by_name: BTreeMap::new(),
            origins: Origins::default(),
            expanded: instances::Expanded::default(),
            dashboards: BTreeMap::new(),
        }
    }

    fn has_errors(&self) -> bool {
        self.diags.iter().any(|d| d.severity == Severity::Error) || self.origins.hold_an_error()
    }

    fn file(&mut self, kind: Kind, file: &'a str, root: &Node) {
        match kind {
            Kind::Tags => self.tag_file(file, root),
            Kind::Commands => self.command_file(file, root),
            Kind::Connections => self.connections(file, root),
            Kind::Historian => self.historian(file, root),
            Kind::Notifications => self.notifications(file, root),
            Kind::Types => self.type_file(file, root),
            Kind::Dashboards => self.dashboard_file(file, root),
        }
    }

    fn not_validated(&mut self, file: &str) {
        let kinds: Vec<&str> = FILES.iter().map(|k| k.what).collect();
        let hint = format!("The current build checks {} only.", schema::listed(&kinds, "and"));
        self.report(diag::NOT_VALIDATED, file, "", Span::default(), "this file is not validated yet", &hint);
    }

    fn line_col(&self, file: &str, offset: usize) -> (usize, usize) {
        self.lines.get(file).map_or((1, 1), |lines| lines.line_col(offset))
    }

    fn position(&self, file: &str, span: Span) -> Position {
        let (file, span) = self.origins.locate(file, span);
        let (line, col) = self.line_col(file, span.start);
        Position { file: file.into(), line, col }
    }

    fn report(&mut self, rule: Rule, file: &str, path: &str, span: Span, message: &str, hint: &str) {
        if self.origins.defer(rule, file, path, span, message, hint) {
            return;
        }
        let (line, col) = self.line_col(file, span.start);
        let (end_line, end_col) = self.line_col(file, span.end.max(span.start));
        self.diags.push(Diagnostic {
            code: rule.code,
            severity: rule.severity(),
            location: Location { file: file.into(), path: path.into(), line, col, end_line, end_col },
            message: message.into(),
            hint: hint.into(),
            requirement: rule.requirement,
            docs: rule.docs,
        });
    }

    fn read(&mut self, file: &str, src: &str) -> Option<Node> {
        let (root, problems) = yaml::parse(src);
        let clean = problems.is_empty();
        for p in problems {
            let (rule, hint) = if p.syntax {
                (
                    diag::YAML_SYNTAX,
                    if TYPES.location.holds(file) { QUOTE_BRACES } else { "Fix the YAML syntax; nothing else in this file was checked." },
                )
            } else {
                (diag::YAML_SUBSET, "IRON reads a subset of YAML that programs can edit without losing comments. Write the value out in full; use a device type for repetition.")
            };
            self.report(rule, file, &p.path, p.span, &p.message, p.hint.as_deref().unwrap_or(hint));
        }
        root.filter(|_| clean)
    }
}
