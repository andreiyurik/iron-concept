use super::read::{Arrived, Refusal, MAX_NAMED};
use super::{new_file, not_carried, Imported, Outline};
use crate::plc::{self, diagnostic, span};
use iron_config::diag::{Diagnostic, PLC_EXCHANGE};
use iron_config::Files;
use iron_logic::outline::{self, Content, Kind, Object, Section, Type};
use iron_logic::{Program, Refused};
use std::collections::{BTreeMap, BTreeSet};

const HOW_TO_BRING_IT: &str =
    "Neither a task nor the program in Git uses it. If you need it, rewrite what is named here in the PLC tool and export again.";
const NOTHING_ELSE: &str = "Nothing else is in the file: rewrite this in the PLC tool and export again.";
const CALLED_BY_THE_PLC_ONLY: [&str; 10] = [
    "checkbounds",
    "checkdivint",
    "checkdivlint",
    "checkdivreal",
    "checkdivlreal",
    "checkrangesigned",
    "checkrangeunsigned",
    "checklrangesigned",
    "checklrangeunsigned",
    "checkpointer",
];

pub struct Left {
    what: String,
    why: String,
    at: usize,
}

pub type LeftOut = BTreeMap<String, Left>;
type Sources<'a> = [(&'a str, &'a str, Outline)];

pub fn what(object: &Object) -> String {
    format!("{} {}", object.kind.keyword(), object.name)
}

pub fn key(object: &Object) -> String {
    key_of(object.kind, &object.name)
}

pub fn key_of(kind: Kind, name: &str) -> String {
    let name = name.to_ascii_lowercase();
    if kind == Kind::Globals {
        format!("the variable list {name}")
    } else {
        name
    }
}

fn provided(object: &Object) -> Vec<String> {
    let inner: Vec<&String> = match &object.content {
        Content::Type { ty: Type::Enumeration { values, .. }, .. } => values.iter().map(|(name, _)| name).collect(),
        Content::Unit { sections, .. } if object.kind == Kind::Globals => {
            sections.iter().flat_map(|section| &section.variables).map(|variable| &variable.name).collect()
        }
        _ => Vec::new(),
    };
    inner.into_iter().chain([&object.name]).map(|name| name.to_ascii_lowercase()).collect()
}

pub struct Parts {
    uses: BTreeMap<String, BTreeSet<String>>,
    needed: BTreeSet<String>,
}

impl Parts {
    pub fn of(arrived: &Arrived, sources: &Sources) -> Parts {
        let mut providers: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let objects = arrived.objects.iter().map(|o| (key(&o.object), provided(&o.object)));
        let blocked = arrived.blocked.iter().map(|b| (b.key.clone(), b.provides.iter().cloned().collect()));
        for (key, names) in objects.chain(blocked) {
            names.into_iter().for_each(|name| providers.entry(name).or_default().push(key.clone()));
        }
        let used_in = |text: &str| -> BTreeSet<String> {
            outline::identifiers(text).iter().filter_map(|name| providers.get(name)).flatten().cloned().collect()
        };
        let uses: BTreeMap<String, BTreeSet<String>> = arrived.objects.iter().map(|o| (key(&o.object), used_in(&o.text))).collect();
        let in_git = || sources.iter().flat_map(|(_, _, outline)| &outline.objects);
        let mut roots: Vec<String> = in_git().filter(|o| o.kind != Kind::Configuration).map(key).collect();
        let configured = in_git().filter_map(|o| match &o.content {
            Content::Configuration(configuration) => Some(&configuration.tasks),
            _ => None,
        });
        let programs: Vec<String> =
            configured.chain([&arrived.tasks]).flatten().flat_map(|t| &t.programs).map(|p| p.program.to_ascii_lowercase()).collect();
        if programs.is_empty() {
            let kinds = arrived.objects.iter().map(|o| (o.object.kind, key(&o.object)));
            let kinds = kinds.chain(arrived.blocked.iter().map(|b| (b.kind, b.key.clone())));
            roots.extend(kinds.filter(|(kind, _)| *kind == Kind::Program).map(|(_, key)| key));
        }
        roots.extend(programs);
        roots.extend(used_in(&arrived.globals.iter().map(Section::to_string).collect::<String>()));
        let mut needed = BTreeSet::new();
        while let Some(next) = roots.pop() {
            if needed.insert(next.clone()) {
                roots.extend(uses.get(&next).into_iter().flatten().cloned());
            }
        }
        Parts { uses, needed }
    }

    pub fn leave_out_the_blocked<'a>(&self, arrived: &'a Arrived) -> Result<LeftOut, Vec<&'a Refusal>> {
        let needed: Vec<&Refusal> = arrived.blocked.iter().filter(|b| self.needed.contains(&b.key)).flat_map(|b| &b.reasons).collect();
        if !needed.is_empty() {
            return Err(needed);
        }
        let first = |reasons: &[Refusal]| {
            let more = if reasons.len() > 1 { format!(" (and {} more reasons)", reasons.len() - 1) } else { String::new() };
            reasons.first().map(|reason| (format!("{}{more}", reason.message), reason.at)).unwrap_or_default()
        };
        let left = arrived.blocked.iter().map(|b| {
            let (why, at) = first(&b.reasons);
            (b.key.clone(), Left { what: b.what.clone(), why, at })
        });
        let mut left = left.collect();
        self.spread(arrived, &mut left);
        Ok(left)
    }

    fn spread(&self, arrived: &Arrived, left: &mut LeftOut) {
        let mut users: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (at, object) in arrived.objects.iter().enumerate() {
            for used in self.uses.get(&key(&object.object)).into_iter().flatten() {
                users.entry(used).or_default().push(at);
            }
        }
        let mut spreading: Vec<String> = left.keys().cloned().collect();
        while let Some(gone) = spreading.pop() {
            let why = left.get(&gone).map(|left| format!("it uses {}", left.what)).unwrap_or_default();
            for user in users.get(gone.as_str()).into_iter().flatten().map(|at| &arrived.objects[*at]) {
                let key = key(&user.object);
                if !left.contains_key(&key) {
                    left.insert(key.clone(), Left { what: what(&user.object), why: why.clone(), at: user.at });
                    spreading.push(key);
                }
            }
        }
    }

    pub fn leave_out_what_does_not_compile(
        &self,
        files: &Files,
        connection: &str,
        arrived: &Arrived,
        imported: &Imported,
        left: &mut LeftOut,
    ) -> bool {
        let unused = arrived.objects.iter().filter(|o| !self.needed.contains(&key(&o.object)) && !left.contains_key(&key(&o.object)));
        let unused: BTreeMap<String, &super::Incoming> = unused.map(|o| (new_file(connection, &o.object), o)).collect();
        if unused.is_empty() {
            return false;
        }
        let mut after: BTreeMap<&String, &String> = files.iter().collect();
        after.extend(&imported.files);
        let sources = after.into_iter().filter(|(file, _)| plc::is_compiled_with(file, connection));
        let sources: Vec<(&str, &str)> = sources.map(|(file, text)| (file.as_str(), text.as_str())).collect();
        let Err(Refused::Source(problems)) = Program::compile(&sources) else { return false };
        let before = left.len();
        for problem in &problems {
            if let Some(broken) = unused.get(&problem.file) {
                let why = format!("the compiler refuses it: {}", problem.message);
                left.entry(key(&broken.object)).or_insert_with(|| Left { what: what(&broken.object), why, at: broken.at });
            }
        }
        self.spread(arrived, left);
        left.len() > before
    }
}

pub fn refusals(file: &str, xml: &str, reasons: &[&Refusal]) -> Vec<Diagnostic> {
    let shown = reasons.iter().take(MAX_NAMED);
    let mut said: Vec<Diagnostic> =
        shown.map(|r| diagnostic(PLC_EXCHANGE, span(file, xml, "", r.at, r.at), r.message.clone(), r.hint.to_string())).collect();
    if reasons.len() > MAX_NAMED {
        let more = format!("{} more problems are not shown", reasons.len() - MAX_NAMED);
        said.push(diagnostic(PLC_EXCHANGE, plc::start_of(file), more, "Solve these first.".to_string()));
    }
    said
}

pub fn nothing_left(file: &str, xml: &str, left: &LeftOut) -> Vec<Diagnostic> {
    let reason = |Left { what, why, at }: &Left| Refusal { at: *at, message: format!("{what}: {why}"), hint: NOTHING_ELSE };
    let reasons: Vec<Refusal> = left.values().map(reason).collect();
    refusals(file, xml, &reasons.iter().collect::<Vec<_>>())
}

pub fn name_what_differs(file: &str, xml: &str, arrived: &Arrived, left: LeftOut, imported: &mut Imported) {
    for Left { what, why, at } in left.values().take(MAX_NAMED) {
        let said = format!("not imported: {what}: {why}");
        imported.diagnostics.push(not_carried(span(file, xml, "", *at, *at), said, HOW_TO_BRING_IT));
    }
    imported.left_out = left.into_values().map(|left| left.what).collect();
    let checks = arrived.objects.iter().filter(|o| CALLED_BY_THE_PLC_ONLY.contains(&key(&o.object).as_str()));
    for check in checks {
        imported.diagnostics.push(not_carried(
            span(file, xml, "", check.at, check.at),
            format!("the PLC calls {} by itself, a scenario does not", check.object.name),
            "In a scenario an index outside its array or a division by zero stops the program instead of being corrected.",
        ));
    }
}
