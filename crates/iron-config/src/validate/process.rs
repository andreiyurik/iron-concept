use super::Validator;
use crate::diag::{self, Rule};
use crate::model::Tag;
use crate::yaml::{Node, Span};
use iron_domain::expr::{ErrorKind, Type};
use iron_domain::path::TagPath;
use iron_domain::sim::{ranks, Generator};
use std::collections::BTreeMap;

pub(super) struct ProcessSite {
    file: String,
    path: String,
    span: Span,
    tag: String,
}

struct Finding {
    rule: Rule,
    site: usize,
    message: String,
    hint: &'static str,
}

const GIVE_IT_A_SIMULATION: &str =
    "A process generator reads the simulated value of other tags: give each one a `simulate:` generator or a `sim://` source, with no `scaling`.";

fn type_name(ty: Type) -> &'static str {
    match ty {
        Type::Number => "a number",
        Type::Bool => "a boolean",
    }
}

impl Validator<'_> {
    pub(super) fn note_process(&mut self, file: &str, path: &str, node: &Node, tag_path: &TagPath, tag: &Tag) {
        if !tag.simulation().is_some_and(Generator::is_process) {
            return;
        }
        let field = if node.get("simulate").is_some() { "simulate" } else { "source" };
        let Some(generator_node) = node.get(field) else { return };
        let site = ProcessSite { file: file.into(), path: format!("{path}.{field}"), span: generator_node.span, tag: tag_path.to_string() };
        self.processes.push(site);
    }

    pub(super) fn check_processes(&mut self) {
        let mut found = self.reference_and_type_findings();
        found.extend(self.cycle_findings());
        for Finding { rule, site, message, hint } in found {
            let site = &self.processes[site];
            let (file, path, span, text) = (site.file.clone(), site.path.clone(), site.span, format!("{}: {message}", site.tag));
            self.report(rule, &file, &path, span, &text, hint);
        }
    }

    fn reference_and_type_findings(&self) -> Vec<Finding> {
        let mut found = Vec::new();
        let types = |name: &str| self.project.tags.get(name).map(|t| t.ty.expr_type());
        for (site, process) in self.processes.iter().enumerate() {
            let Some(tag) = self.project.tags.get(process.tag.as_str()) else { continue };
            let Some(generator) = tag.simulation() else { continue };
            let mut add = |rule, message: String, hint| found.push(Finding { rule, site, message, hint });
            if tag.scaling.is_some() {
                add(
                    diag::PROCESS_REF,
                    "this tag has `scaling`, and a process generator works on held values before scaling".into(),
                    GIVE_IT_A_SIMULATION,
                );
            }
            for name in generator.refs() {
                let problem = match self.project.tags.get(name) {
                    None => Some(format!("reads unknown tag '{name}'")),
                    Some(read) if read.simulation().is_none() => Some(format!("reads '{name}', which has no simulation")),
                    Some(read) if read.scaling.is_some() => Some(format!("reads '{name}', which has `scaling`")),
                    Some(_) => None,
                };
                if let Some(problem) = problem {
                    add(diag::PROCESS_REF, problem, GIVE_IT_A_SIMULATION);
                }
            }
            let Some(expression) = generator.expression() else { continue };
            match expression.check(&types) {
                Err(e) if e.kind == ErrorKind::UnknownReference => {}
                Err(e) => add(diag::PROCESS_TYPE, e.message, "Numbers and booleans do not mix: compare first, then combine."),
                Ok(produced) => {
                    let wanted = generator.kind().unwrap_or(tag.ty.expr_type());
                    if produced != wanted {
                        let message =
                            format!("the expression produces {}, but this generator needs {}", type_name(produced), type_name(wanted));
                        add(diag::PROCESS_TYPE, message, "Check the tag's `type`, and that follow and integrate take a number.");
                    }
                }
            }
        }
        found
    }

    fn cycle_findings(&self) -> Vec<Finding> {
        let names: Vec<&str> = self.processes.iter().map(|s| s.tag.as_str()).collect();
        let site_of: BTreeMap<&str, usize> = names.iter().enumerate().map(|(site, name)| (*name, site)).collect();
        let dependencies: Vec<Vec<usize>> = names
            .iter()
            .map(|name| {
                let refs = self.project.tags.get(*name).and_then(Tag::simulation).map(Generator::refs).unwrap_or_default();
                refs.iter().filter_map(|read| site_of.get(*read).copied()).collect()
            })
            .collect();
        let message = "this process generator is part of a cycle of process generators, or reads one";
        let hint = "Break the cycle: at least one generator must read tags that do not read it back, such as a constant or a sine.";
        ranks(&dependencies)
            .err()
            .into_iter()
            .flatten()
            .map(|site| Finding { rule: diag::PROCESS_CYCLE, site, message: message.to_string(), hint })
            .collect()
    }
}
