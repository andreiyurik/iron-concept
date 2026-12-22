mod alarms;
mod commands;
mod connections;
mod expressions;
mod historian;
mod mimics;
mod notifications;
mod process;
mod rule_reach;
mod rules;
mod shared;
mod tags;

use crate::diag::{self, Diagnostic, Location, Report, Rule};
use crate::files::Files;
use crate::model::{AlarmInfo, Project, Setting};
use crate::schema::{self, FileKind, Kind, CONFIG_DIR, FILES};
use crate::yaml::{self, Node, Span};
use iron_domain::alarm::NamedAlarm;
use iron_domain::expr::{Expr, Type};
use iron_domain::TagType;
use std::collections::{BTreeMap, BTreeSet};

pub use notifications::{missing_secrets, TELEGRAM_TOKEN_VARIABLE};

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
    diags: Vec<Diagnostic>,
    project: Project,
    pending: Vec<Pending>,
    processes: Vec<process::ProcessSite>,
    feedback: Vec<FeedbackRef>,
    rule_writes: BTreeMap<String, Vec<rule_reach::RuleWrite>>,
    commands: BTreeSet<String>,
    max_blocks: BTreeMap<String, Option<Option<f64>>>,
    modbus: Vec<ModbusUse>,
}

#[derive(Clone)]
struct FeedbackRef {
    file: String,
    path: String,
    span: Span,
    tag: String,
    ty: Option<TagType>,
    unit: Option<String>,
}

struct ModbusUse {
    file: String,
    path: String,
    span: Span,
    host: String,
    width: Option<usize>,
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
    for (file, src) in files.iter().filter(|(f, _)| schema::is_yaml(f)) {
        match FileKind::of(file) {
            Some(kind) => {
                if let Some(root) = v.read(file, src) {
                    v.file(kind.kind, file, &root);
                }
            }
            None if file.starts_with(CONFIG_DIR) => v.not_validated(file),
            None => {}
        }
    }
    v.check_expressions();
    v.order_derived();
    v.check_processes();
    v.check_feedback();
    v.check_rule_reach();
    v.check_modbus_connections();
    v.mimics();
    v.diags.sort_by_key(|d| (d.location.file.clone(), d.location.line, d.location.col));
    let report = Report { tags: v.project.tags.len(), commands: v.commands.len(), diagnostics: v.diags };
    Checked { report, project: v.project }
}

impl<'a> Validator<'a> {
    fn new(files: &'a Files) -> Validator<'a> {
        Validator {
            files,
            diags: Vec::new(),
            project: Project::default(),
            pending: Vec::new(),
            processes: Vec::new(),
            feedback: Vec::new(),
            rule_writes: BTreeMap::new(),
            commands: BTreeSet::new(),
            max_blocks: BTreeMap::new(),
            modbus: Vec::new(),
        }
    }

    fn file(&mut self, kind: Kind, file: &str, root: &Node) {
        match kind {
            Kind::Tags => self.tag_file(file, root),
            Kind::Commands => self.command_file(file, root),
            Kind::Connections => self.connections(file, root),
            Kind::Historian => self.historian(file, root),
            Kind::Notifications => self.notifications(file, root),
        }
    }

    fn not_validated(&mut self, file: &str) {
        let kinds: Vec<&str> = FILES.iter().map(|k| k.what).collect();
        let hint = format!("The current build checks {} only.", schema::listed(&kinds, "and"));
        self.report(diag::NOT_VALIDATED, file, "", Span::default(), "this file is not validated yet", &hint);
    }

    fn report(&mut self, rule: Rule, file: &str, path: &str, span: Span, message: &str, hint: &str) {
        let src = self.files.get(file).map_or("", String::as_str);
        let (line, col) = yaml::line_col(src, span.start);
        let (end_line, end_col) = yaml::line_col(src, span.end.max(span.start));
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
                (diag::YAML_SYNTAX, "Fix the YAML syntax; nothing else in this file was checked.")
            } else {
                (diag::YAML_SUBSET, "IRON reads a subset of YAML that programs can edit without losing comments. Write the value out in full; use a device type for repetition.")
            };
            self.report(rule, file, &p.path, p.span, &p.message, hint);
        }
        root.filter(|_| clean)
    }
}
