use super::Validator;
use crate::binding::{self, Need};
use crate::diag::{self, Rule};
use crate::mimic::{self, CommandUse, Mimic, TagUse};
use crate::model::Command;
use crate::yaml::Span;
use iron_domain::path::is_path_segment;
use iron_domain::TagType;
use std::collections::BTreeSet;

impl Validator<'_> {
    pub(super) fn mimics(&mut self) {
        let files = self.files;
        for (file, src) in files.iter().filter(|(file, _)| mimic::is_mimic_file(file)) {
            let before = self.diags.len();
            let name = file.trim_start_matches(mimic::DIR).trim_end_matches(".svg");
            if !is_path_segment(name) {
                let hint = "Rename it to lowercase letters, digits, and underscores, such as config/mimics/pump_station.svg; the name is the screen's address.";
                self.at(diag::BAD_VALUE, file, 0, "", "a mimic's file name is its address and must be a lowercase path segment", hint);
            }
            let reading = mimic::read(src);
            for f in &reading.findings {
                self.at(f.rule, file, f.at, &f.path, &f.message, &f.hint);
            }
            self.mimic_tags(file, &reading.tags);
            self.mimic_commands(file, &reading.commands);
            if self.diags.len() == before {
                let commands = reading.commands.into_iter().map(|c| c.command).collect();
                self.project.mimics.insert(name.to_string(), Mimic { title: reading.title, svg: reading.svg, commands });
            }
        }
    }

    fn at(&mut self, rule: Rule, file: &str, at: usize, path: &str, message: &str, hint: &str) {
        self.report(rule, file, path, Span { start: at, end: at }, message, hint);
    }

    fn mimic_tags(&mut self, file: &str, uses: &[TagUse]) {
        let mut reported = BTreeSet::new();
        for TagUse { at, tag, need } in uses {
            if !reported.insert((*at, tag.as_str(), *need)) {
                continue;
            }
            let Some(known) = self.project.tags.get(tag.as_str()) else {
                let hint = "Bind a tag that exists under config/tags/; `iron explain` lists them.";
                self.at(diag::MIMIC_TAG, file, *at, tag, &format!("no tag named '{tag}'"), hint);
                continue;
            };
            let is_bool = known.ty == TagType::Bool;
            match need {
                Need::Bool if !is_bool => {
                    let hint = "Bind a bool tag, or use data-iron-format, data-iron-fill, or data-iron-color-map for a number.";
                    self.at(
                        diag::MIMIC_TAG,
                        file,
                        *at,
                        tag,
                        &format!("'{tag}' is not a bool tag, so it has no true/false to switch on"),
                        hint,
                    );
                }
                Need::Numeric if is_bool => {
                    let hint = "Bind a numeric tag, or use data-iron-class-true/false, animate, or visible for a bool.";
                    self.at(diag::MIMIC_TAG, file, *at, tag, &format!("'{tag}' is a bool tag, so it has no level to scale or color"), hint);
                }
                _ => {}
            }
        }
    }

    fn mimic_commands(&mut self, file: &str, uses: &[CommandUse]) {
        for CommandUse { at, command, value } in uses {
            let Some(known) = self.project.commands.get(command.as_str()) else {
                let hint = "Bind a command defined under config/commands/; a mimic never writes a tag.";
                self.at(diag::MIMIC_COMMAND, file, *at, command, &format!("no command named '{command}'"), hint);
                continue;
            };
            if let Some((message, hint)) = refused_value(command, known, value) {
                self.at(diag::MIMIC_COMMAND, file, *at, command, &message, hint);
            }
        }
    }
}

pub(super) fn refused_value(command: &str, known: &Command, value: &str) -> Option<(String, &'static str)> {
    let numeric = known.def.ty != TagType::Bool;
    let Some(sent) = binding::command_value(value, numeric) else {
        let expected = if numeric { "a number" } else { "true or false" };
        return Some((format!("'{command}' takes {expected}, not '{value}'"), "Give the button a value of the command's type."));
    };
    let (low, high) = known.def.limits.filter(|(low, high)| sent < *low || sent > *high)?;
    Some((format!("'{command}' accepts {low} to {high}; the button would send {value}"), "Send a value inside the command's limits."))
}
