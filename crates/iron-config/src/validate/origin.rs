use super::Validator;
use crate::diag::{self, Rule, Severity};
use crate::yaml::Span;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const EXPANDED: &str = "<device type instances>";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Place<'a> {
    pub file: &'a str,
    pub start: usize,
    pub end: usize,
}

impl<'a> Place<'a> {
    pub fn new(file: &'a str, span: Span) -> Place<'a> {
        Place { file, start: span.start, end: span.end }
    }

    pub fn span(self) -> Span {
        Span { start: self.start, end: self.end }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Origin<'a> {
    pub at: Place<'a>,
    pub written_by_instance: Option<Place<'a>>,
    pub instance: usize,
    pub already_reported: bool,
}

pub(super) struct Finding {
    rule: Rule,
    path: String,
    origin: usize,
    message: String,
    hint: String,
}

#[derive(Default)]
pub(super) struct Origins<'a> {
    known: Vec<Origin<'a>>,
    findings: Vec<Finding>,
}

impl<'a> Origins<'a> {
    pub fn add(&mut self, origin: Origin<'a>) -> Span {
        self.known.push(origin);
        Span { start: self.known.len() - 1, end: self.known.len() - 1 }
    }

    pub fn origin(&self, span: Span) -> Origin<'a> {
        self.known[span.start]
    }

    pub fn already_reported(&self, span: Span) -> bool {
        self.known[span.start].already_reported
    }

    pub fn locate<'b>(&self, file: &'b str, span: Span) -> (&'b str, Span)
    where
        'a: 'b,
    {
        if file == EXPANDED {
            let at = self.known[span.start].at;
            (at.file, at.span())
        } else {
            (file, span)
        }
    }

    pub fn defer(&mut self, rule: Rule, file: &str, path: &str, span: Span, message: &str, hint: &str) -> bool {
        if file != EXPANDED {
            return false;
        }
        if !self.already_reported(span) {
            self.findings.push(Finding { rule, path: path.into(), origin: span.start, message: message.into(), hint: hint.into() });
        }
        true
    }

    pub fn hold_an_error(&self) -> bool {
        self.findings.iter().any(|f| f.rule.severity() == Severity::Error)
    }

    fn instances_sharing(&self, places: &BTreeSet<Place<'a>>) -> BTreeMap<Place<'a>, usize> {
        let mut sharing: BTreeMap<Place<'a>, BTreeSet<usize>> = BTreeMap::new();
        for origin in self.known.iter().filter(|o| places.contains(&o.at)) {
            sharing.entry(origin.at).or_default().insert(origin.instance);
        }
        sharing.into_iter().map(|(at, instances)| (at, instances.len())).collect()
    }
}

impl<'a> Validator<'a> {
    pub(super) fn report_expanded(&mut self) {
        let findings = std::mem::take(&mut self.origins.findings);
        let origins: Vec<Origin> = findings.iter().map(|f| self.origins.known[f.origin]).collect();
        let sharing = self.origins.instances_sharing(&origins.iter().map(|o| o.at).collect());

        let mut repeats: BTreeMap<(&str, usize), usize> = BTreeMap::new();
        let mut alike: BTreeMap<_, Vec<(&Finding, &Origin)>> = BTreeMap::new();
        for (finding, origin) in findings.iter().zip(&origins) {
            let nth = repeats.entry((finding.rule.code, finding.origin)).or_default();
            alike.entry((origin.at, finding.rule.code, *nth)).or_default().push((finding, origin));
            *nth += 1;
        }

        for ((at, ..), group) in alike {
            let in_every_instance = group.len() == sharing[&at];
            let first = &self.instances[group[0].1.instance].name;
            if in_every_instance {
                let finding = group[0].0;
                let whose = match group.len() {
                    1 => format!("instance {first}"),
                    n => format!("instance {first} and {} more", n - 1),
                };
                self.report_at(finding, at, &whose);
                continue;
            }
            for (finding, origin) in group {
                let position = self.position(at.file, at.span());
                let whose = format!("instance {}, from {}:{}", self.instances[origin.instance].name, position.file, position.line);
                self.report_at(finding, self.place_in_instance(origin, &finding.message), &whose);
            }
        }
    }

    fn report_at(&mut self, finding: &Finding, at: Place, whose: &str) {
        let hint = if finding.rule == diag::EXPR_REFERENCE {
            "Name a tag of the same instance as {instance}.<tag>, and any other tag by its full path."
        } else {
            &finding.hint
        };
        self.report(finding.rule, at.file, &finding.path, at.span(), &format!("{} ({whose})", finding.message), hint);
    }
}
