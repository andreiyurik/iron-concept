use crate::package;
use crate::plant::Plant;
use crate::plc::{self, Logic};
use iron_config::diag::{Report, Severity};
use iron_config::model::{Project, Tag};
use iron_config::schema::SCENARIOS_DIR;
use iron_config::yaml::{self, Node};
use iron_config::Files;
use iron_domain::alarm::{AlarmDef, AlarmKey, Detector, NamedAlarm};
use iron_domain::alarm_state::SuppressionGate;
use iron_domain::command::check_value;
use iron_domain::expr::Expr;
use iron_domain::path::TagPath;
use iron_domain::time::{Millis, Timestamp};
use iron_domain::{Quality, Sample, TagType, Value};
use serde::Serialize;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

pub const TIME_LIMIT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Outcome {
    pub name: String,
    pub file: String,
    pub passed: bool,
    pub failures: Vec<String>,
}

pub fn test(files: &Files, limit: Duration) -> Result<Vec<Outcome>, Report> {
    let checked = plc::check(files);
    if !checked.report.is_valid() {
        return Err(checked.report);
    }
    let deadline = Instant::now() + limit;
    let mut outcomes = scenarios(files, &checked, deadline);
    for name in package::names(files) {
        outcomes.extend(of_package(name, &package::contents(files, name), deadline));
    }
    Ok(outcomes)
}

fn scenarios(files: &Files, checked: &plc::Checked, deadline: Instant) -> Vec<Outcome> {
    let scenarios = files.iter().filter(|(file, _)| file.starts_with(SCENARIOS_DIR));
    scenarios.map(|(file, src)| run_until(file, src, &checked.project, &checked.logic, Some(deadline))).collect()
}

fn of_package(name: &str, contents: &Files, deadline: Instant) -> Vec<Outcome> {
    if !contents.keys().any(|file| file.starts_with(SCENARIOS_DIR)) {
        return Vec::new();
    }
    let checked = plc::check(contents);
    let directory = package::directory(name);
    if !checked.report.is_valid() {
        let errors = checked.report.diagnostics.iter().filter(|d| d.severity == Severity::Error);
        let failures = errors.map(|d| format!("{directory}{}:{}: {} [{}]", d.location.file, d.location.line, d.message, d.code)).collect();
        return vec![Outcome { name: name.to_string(), file: format!("{directory}{}", package::MANIFEST), passed: false, failures }];
    }
    let outcomes = scenarios(contents, &checked, deadline).into_iter();
    outcomes.map(|o| Outcome { name: format!("{name}/{}", o.name), file: format!("{directory}{}", o.file), ..o }).collect()
}

const NUMBERS_EQUAL_WITHIN: f64 = 1e-6;

pub(crate) struct Engine {
    pub(crate) samples: BTreeMap<String, Sample>,
    alarms: BTreeMap<AlarmKey, Watched>,
}

struct Watched {
    def: AlarmDef,
    detector: Detector,
    suppression: Option<Suppression>,
}

struct Suppression {
    condition: Expr,
    gate: SuppressionGate,
    holds: bool,
    tag_readable: bool,
    suppressed: bool,
}

impl Suppression {
    fn judge(&mut self, t: Timestamp, on_delay: Millis) {
        self.suppressed = self.gate.judge(t, self.holds, self.tag_readable, on_delay).unwrap_or(self.suppressed);
    }
}

impl Watched {
    fn new(tag: &Tag, alarm: &NamedAlarm) -> Watched {
        let condition = tag.alarm_info.get(&alarm.name).and_then(|info| info.suppressed_when.clone());
        let suppression = condition.map(|condition| Suppression {
            condition,
            gate: SuppressionGate::default(),
            holds: false,
            tag_readable: false,
            suppressed: false,
        });
        Watched { def: alarm.def, detector: Detector::default(), suppression }
    }

    fn update(&mut self, t: Timestamp, sample: Option<Sample>, inputs: &dyn Fn(&str) -> Option<Sample>) {
        self.poll(t);
        let readable = sample.filter(|s| s.quality != Quality::Bad);
        let seen = readable.unwrap_or(Sample { value: Value::Number(0.0), quality: Quality::Bad });
        let _ = self.detector.update(&self.def, t, seen.value, seen.quality);
        if let Some(suppression) = &mut self.suppression {
            suppression.holds = suppression.condition.suppresses(inputs);
            suppression.tag_readable = readable.is_some();
            suppression.judge(t, self.def.on_delay);
        }
    }

    fn poll(&mut self, t: Timestamp) {
        let _ = self.detector.poll(&self.def, t);
        if let Some(suppression) = &mut self.suppression {
            suppression.judge(t, self.def.on_delay);
        }
    }

    fn state(&self) -> &'static str {
        match (self.detector.active, &self.suppression) {
            (false, _) => "normal",
            (true, Some(suppression)) if suppression.suppressed => "suppressed",
            (true, _) => "active",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    Set,
    Command,
    Expect,
}

#[must_use]
pub fn run(file: &str, src: &str, project: &Project, logic: &[Logic]) -> Outcome {
    run_until(file, src, project, logic, None)
}

fn run_until(file: &str, src: &str, project: &Project, logic: &[Logic], deadline: Option<Instant>) -> Outcome {
    let mut name = file.rsplit('/').next().unwrap_or(file).trim_end_matches(".yaml").to_string();
    let (root, problems) = yaml::parse(src);
    let mut failures: Vec<String> =
        problems.iter().map(|p| format!("line {}: {}", yaml::line_col(src, p.span.start).0, p.message)).collect();
    let Some(root) = root.filter(|_| failures.is_empty()) else {
        if failures.is_empty() {
            failures.push("the scenario file is empty".into());
        }
        return Outcome { name, file: file.into(), passed: false, failures };
    };
    for e in root.entries().unwrap_or_default() {
        if !["name", "timeline", "assertions"].contains(&e.key.as_str()) {
            failures.push(format!("unknown key '{}' (expected name, timeline, assertions)", e.key));
        }
    }
    if let Some(n) = root.get("name").and_then(Node::as_str) {
        name = n.to_string();
    }

    let mut steps: Vec<(Millis, Step, &Node)> = Vec::new();
    let timeline = [("set", Step::Set), ("command", Step::Command)];
    let assertions = [("expect", Step::Expect)];
    for (key, time_key, bodies) in [("timeline", "t", &timeline[..]), ("assertions", "at", &assertions[..])] {
        let Some(items) = root.get(key).map(Node::items) else { continue };
        let Some(items) = items else {
            failures.push(format!("`{key}` must be a list"));
            continue;
        };
        for (i, item) in items.iter().enumerate() {
            for e in item.entries().unwrap_or_default() {
                if e.key != time_key && !bodies.iter().any(|(body_key, _)| e.key == *body_key) {
                    failures.push(format!("{key}[{i}]: '{}' is not supported yet", e.key));
                }
            }
            let written: Vec<(Step, &Node)> = bodies.iter().filter_map(|(body_key, step)| Some((*step, item.get(body_key)?))).collect();
            match item.get(time_key).map(Node::as_millis) {
                Some(Some(t)) if !written.is_empty() => steps.extend(written.into_iter().map(|(step, body)| (t, step, body))),
                Some(None) => failures.push(format!("{key}[{i}]: `{time_key}` is not a duration (write 0s, 500ms, 2m)")),
                _ => failures.push(format!(
                    "{key}[{i}]: needs `{time_key}` and `{}`",
                    bodies.iter().map(|(b, _)| *b).collect::<Vec<_>>().join("` or `")
                )),
            }
        }
    }
    if !steps.iter().any(|(_, step, _)| *step == Step::Expect) {
        failures.push("a scenario with no assertions checks nothing".into());
    }
    steps.sort_by_key(|(t, step, _)| (*t, *step));

    let alarms = project.tags.iter().flat_map(|(path, tag)| {
        tag.alarms.iter().map(move |a| (AlarmKey { tag: path.clone(), alarm: a.name.clone() }, Watched::new(tag, a)))
    });
    let mut engine = Engine { samples: BTreeMap::new(), alarms: alarms.collect() };
    let mut memories: Vec<_> = logic.iter().map(|l| l.program.memory()).collect();
    let mut plant = match Plant::start(project, logic, &mut memories, &mut engine) {
        Ok(plant) => plant,
        Err(failure) => {
            failures.push(failure);
            return Outcome { name, file: file.into(), passed: false, failures };
        }
    };
    for (offset, step, body) in steps {
        let at = format!("at {}s", offset.as_ms() as f64 / 1000.0);
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            failures.push(stopped_at_time_limit(&at));
            break;
        }
        let t = Timestamp::EPOCH.saturating_add(offset);
        let cycles_until = if step == Step::Expect { offset.saturating_add(Millis::ONE) } else { offset };
        if let Err(failure) = plant.run_cycles_before(cycles_until, deadline, project, &mut engine) {
            failures.push(failure);
            break;
        }
        match step {
            Step::Set => engine.set(t, &at, body, project, &mut plant, &mut failures),
            Step::Command => command(&at, body, project, &mut plant, &mut failures),
            Step::Expect => engine.expect(t, &at, body, project, &mut failures),
        }
    }
    Outcome { name, file: file.into(), passed: failures.is_empty(), failures }
}

pub(crate) fn stopped_at_time_limit(at: &str) -> String {
    format!("stopped before {at}: the run reached its time limit; run fewer or shorter scenarios")
}

fn literal(node: &Node, ty: TagType) -> Option<Value> {
    if ty == TagType::Bool {
        node.as_bool().map(Value::Bool)
    } else {
        node.as_f64().map(Value::Number)
    }
}

fn command(at: &str, body: &Node, project: &Project, plant: &mut Plant, failures: &mut Vec<String>) {
    for e in body.entries().unwrap_or_default() {
        let sent = match project.commands.get(e.key.as_str()) {
            None => Err(format!("unknown command '{}'", e.key)),
            Some(command) => literal(&e.value, command.def.ty)
                .ok_or_else(|| format!("wrong value type for '{}'", e.key))
                .and_then(|value| check_value(&command.def, value).map_err(|refusal| format!("'{}' is refused: {refusal}", e.key)))
                .and_then(|value| plant.command(&e.key, value)),
        };
        failures.extend(sent.err().map(|message| format!("{at}: {message}")));
    }
}

impl Engine {
    fn set(&mut self, t: Timestamp, at: &str, body: &Node, project: &Project, plant: &mut Plant, failures: &mut Vec<String>) {
        for e in body.entries().unwrap_or_default() {
            let value = match project.tags.get(e.key.as_str()) {
                None => Err(format!("unknown tag '{}'", e.key)),
                Some(tag) if tag.derived.is_some() => Err(format!("'{}' is derived and cannot be set", e.key)),
                Some(_) if plant.computes(&e.key) => Err(format!(
                    "'{}' is computed by the PLC program and cannot be set; set what the program reads, or send a command",
                    e.key
                )),
                Some(tag) => literal(&e.value, tag.ty).ok_or_else(|| format!("wrong value type for '{}'", e.key)),
            };
            match value {
                Ok(value) => {
                    plant.hold(&e.key);
                    self.samples.insert(e.key.clone(), Sample { value, quality: Quality::Good });
                }
                Err(message) => failures.push(format!("{at}: {message}")),
            }
        }
        self.settle(t, project);
    }

    pub(crate) fn settle(&mut self, t: Timestamp, project: &Project) {
        for path in &project.derived_order {
            let Some(expr) = project.tags.get(path).and_then(|t| t.derived.as_ref()) else { continue };
            let result = expr.evaluate(&|name| self.samples.get(name).copied());
            match result.value {
                Some(value) => drop(self.samples.insert(path.to_string(), Sample { value, quality: result.quality })),
                None => drop(self.samples.remove(path.as_str())),
            }
        }
        let current = |name: &str| self.samples.get(name).copied();
        for (key, watched) in &mut self.alarms {
            watched.update(t, current(key.tag.as_str()), &current);
        }
    }

    fn expect(&mut self, t: Timestamp, at: &str, body: &Node, project: &Project, failures: &mut Vec<String>) {
        self.alarms.values_mut().for_each(|watched| watched.poll(t));
        for e in body.entries().unwrap_or_default() {
            let key =
                e.key.rsplit_once('.').and_then(|(tag, alarm)| Some(AlarmKey { tag: TagPath::parse(tag).ok()?, alarm: alarm.to_string() }));
            let Some((tag, watched)) = key.and_then(|k| Some((k.tag.to_string(), self.alarms.get(&k)?))) else {
                match project.tags.get(e.key.as_str()) {
                    Some(tag) => failures.extend(self.differs(&e.key, tag.ty, &e.value).map(|message| format!("{at}: {message}"))),
                    None => {
                        failures.push(format!("{at}: '{}' is not a tag or an alarm (write <tag path> or <tag path>.<alarm name>)", e.key))
                    }
                }
                continue;
            };
            let got = watched.state();
            match e.value.as_str() {
                Some(want) if want == got => {}
                Some(want @ ("active" | "normal" | "suppressed")) => {
                    let seen = self.samples.get(&tag).map_or_else(
                        || "has no value".to_string(),
                        |s| match s.value {
                            Value::Number(n) => format!("= {n}, quality {:?}", s.quality),
                            Value::Bool(b) => format!("= {b}, quality {:?}", s.quality),
                        },
                    );
                    failures.push(format!("{at}: expected {} {want}, got {got} ({tag} {seen})", e.key));
                }
                _ => failures.push(format!("{at}: '{}' must be `active`, `normal`, or `suppressed`", e.key)),
            }
        }
    }
    fn differs(&self, path: &str, ty: TagType, node: &Node) -> Option<String> {
        let Some(want) = literal(node, ty) else {
            return Some(format!("'{path}' is not an alarm (write <tag path>.<alarm name>); as a tag it takes a {} value", ty.name()));
        };
        let got = self.samples.get(path);
        let equal = got.is_some_and(|sample| match (want, sample.value) {
            (Value::Bool(want), Value::Bool(got)) => want == got,
            (Value::Number(want), Value::Number(got)) => (want - got).abs() <= NUMBERS_EQUAL_WITHIN,
            _ => false,
        });
        let shown = |value: Value| match value {
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => n.to_string(),
        };
        (!equal).then(|| {
            let got = got.map_or_else(|| "no value".to_string(), |sample| shown(sample.value));
            format!("expected {path} {}, got {got}", shown(want))
        })
    }
}
