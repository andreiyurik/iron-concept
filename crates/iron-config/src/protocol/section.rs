use super::opcua::Fingerprint;
use super::Problem;
use crate::diag;
use crate::model::{Field, Setting};
use crate::yaml::{Entry, Node, Span, Value};
use iron_domain::time::Millis;

pub struct Section<'a> {
    entry: &'a Entry,
    pub(crate) defaults: Vec<Setting>,
    pub(crate) problems: Vec<(&'static str, Span, Problem)>,
}

impl<'a> Section<'a> {
    #[must_use]
    pub fn new(entry: &'a Entry) -> Section<'a> {
        Section { entry, defaults: Vec::new(), problems: Vec::new() }
    }

    #[must_use]
    pub fn name(&self) -> &'a str {
        &self.entry.key
    }

    fn default(&mut self, field: &'static str, value: String) {
        self.defaults.push(Setting { field: Field::Direct(field), value: Value::Raw(value) });
    }

    pub fn problem(&mut self, field: &'static str, problem: Problem) {
        if let Some(node) = self.entry.value.get(field) {
            self.problems.push((field, node.span, problem));
        }
    }

    pub fn text(&self, field: &'static str) -> Option<&'a str> {
        self.entry.value.get(field).and_then(Node::as_str)
    }

    pub fn fingerprint(&mut self, field: &'static str) -> Option<Fingerprint> {
        let parsed = Fingerprint::parse(self.text(field)?);
        if parsed.is_none() {
            let hint = "Write the 64 hexadecimal digits of the certificate's SHA-256, with or without colons.";
            self.problem(field, Problem::new(diag::CONNECTION, "not a SHA-256 fingerprint", hint));
        }
        parsed
    }

    #[must_use]
    pub fn has(&self, field: &str) -> bool {
        self.entry.value.get(field).is_some()
    }

    pub fn host(&mut self) -> String {
        if self.entry.value.get("host").is_none() {
            self.default("host", self.name().to_string());
        }
        let host = self.text("host").unwrap_or(self.name()).to_string();
        if host.contains('@') {
            let hint = "Write only the address in `host:`. A password never belongs in configuration.";
            self.problem("host", Problem::new(diag::CONNECTION, "`host` holds a user or a password", hint));
        } else if let Some(problem) = super::host::problem(&host) {
            self.problem("host", problem);
        }
        host
    }

    pub fn require(&mut self, field: &str, because: &'static str, problem: Problem) {
        if let (None, Some(reason)) = (self.entry.value.get(field), self.entry.value.get(because)) {
            self.problems.push((because, reason.span, problem));
        }
    }

    pub fn whole<T: TryFrom<u32> + Copy + Into<u32>>(&mut self, field: &'static str, (min, max): (T, T), default: T) -> T {
        let (low, high): (u32, u32) = (min.into(), max.into());
        let Some(node) = self.entry.value.get(field) else {
            let shown: u32 = default.into();
            self.default(field, shown.to_string());
            return default;
        };
        let written = node.as_f64().filter(|n| n.fract() == 0.0 && (f64::from(low)..=f64::from(high)).contains(n));
        if written.is_none() {
            let message = format!("`{field}` must be a whole number, from {low} to {high}");
            self.problems.push((field, node.span, Problem::new(diag::CONNECTION, &message, "Correct the value.")));
        }
        written.and_then(|n| T::try_from(n as u32).ok()).unwrap_or(default)
    }

    pub fn optional_whole<T: TryFrom<u32> + Copy + Into<u32>>(&mut self, field: &'static str, range: (T, T)) -> Option<T> {
        self.entry.value.get(field).is_some().then(|| self.whole(field, range, range.0))
    }

    pub fn one_of<T>(&mut self, field: &'static str, parse: fn(&str) -> Option<T>, problem: Problem, default: (&str, T)) -> T {
        let Some(node) = self.entry.value.get(field) else {
            self.default(field, default.0.to_string());
            return default.1;
        };
        node.as_str().and_then(parse).unwrap_or_else(|| {
            self.problems.push((field, node.span, problem));
            default.1
        })
    }

    pub fn positive_duration(&mut self, field: &'static str, default: Millis) -> Millis {
        let Some(node) = self.entry.value.get(field) else {
            self.default(field, default.text());
            return default;
        };
        let written = node.as_millis();
        if written == Some(Millis::ZERO) {
            let message = format!("{field} must be greater than zero");
            let hint = format!("Write a {field} such as {}.", default.text());
            self.problems.push((field, node.span, Problem::new(diag::ZERO_TIMEOUT, &message, &hint)));
        } else if written.is_none() {
            self.problems.push((field, node.span, Problem::new(diag::DURATION, "not a duration", crate::validate::DURATION_HINT)));
        }
        written.unwrap_or(default)
    }
}
