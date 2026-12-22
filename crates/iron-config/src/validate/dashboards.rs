use super::mimics::refused_value;
use super::origin::EXPANDED;
use super::types::{keys, Resolved};
use super::Validator;
use crate::dashboard::{tag_widgets, Button, Dashboard, Show, Widget, Width, DEFAULT_SPAN, MAX_PENS, SPANS};
use crate::diag::{self, Rule};
use crate::schema::{self, BUTTON_FIELDS, DASHBOARD, DASHBOARDS, DASHBOARD_FIELDS, WIDGETS};
use crate::yaml::{self, Entry, Node, Span};
use iron_domain::path::is_path_segment;
use iron_domain::TagType;
use serde_json::Value as Json;
use std::collections::BTreeMap;

const SHAPE: &str = "Write `widgets:` and one widget per line below it, such as `- { type: numeric, tag: zone_1.co2 }`.";
const BUTTONS: &str = "Example: buttons: [{ value: true, label: Start }, { value: false, label: Stop }].";

#[derive(Clone, Default)]
pub(super) struct Removed {
    tags: Vec<String>,
    commands: Vec<String>,
}

impl Removed {
    pub fn between(whole: &Resolved, left: &Resolved) -> Removed {
        let gone = |whole: Vec<String>, left: Vec<String>| whole.into_iter().filter(|key| !left.contains(key)).collect();
        Removed { tags: gone(keys(&whole.tags), keys(&left.tags)), commands: gone(keys(&whole.commands), keys(&left.commands)) }
    }
}

pub(super) struct Written<'a> {
    file: &'a str,
    path: String,
    root: Node,
    at: Span,
    removed: Removed,
}

struct Place<'w> {
    file: &'w str,
    path: String,
    area: &'w str,
    removed: &'w Removed,
}

struct FaceplateUse<'a> {
    dashboard: String,
    index: usize,
    file: &'a str,
    path: String,
    span: Span,
}

impl<'a> Validator<'a> {
    pub(super) fn dashboard_file(&mut self, file: &'a str, root: &Node) {
        let stem = file.strip_prefix(DASHBOARDS.location.path()).and_then(|f| f.rsplit_once('.')).map_or(file, |(stem, _)| stem);
        if !is_path_segment(stem) {
            let hint = "A dashboard is named by its file: config/dashboards/<name>.yaml, the name lowercase letters, digits, and '_'.";
            self.report(diag::DASHBOARD, file, stem, root.span, &format!("'{stem}' cannot name a dashboard"), hint);
            return;
        }
        if let Some(first) = self.dashboards.get(stem) {
            let message = format!("dashboard '{stem}' is already written in {}", first.file);
            self.report(diag::DASHBOARD, file, stem, root.span, &message, "Keep one of the two files.");
            return;
        }
        let written = Written { file, path: stem.into(), root: root.clone(), at: root.span, removed: Removed::default() };
        self.dashboards.insert(stem.into(), written);
    }

    pub(super) fn instance_dashboard(&mut self, instance: &str, screen: Entry, removed: Removed) {
        self.dashboards.entry(instance.into()).or_insert_with(|| Written {
            file: EXPANDED,
            path: format!("{instance}.{DASHBOARD}"),
            root: screen.value,
            at: screen.key_span,
            removed,
        });
    }

    pub(super) fn check_dashboards(&mut self) {
        let written = std::mem::take(&mut self.dashboards);
        let mut faceplates = Vec::new();
        for (name, w) in &written {
            let widgets = self.widgets(name, w, &mut faceplates);
            let title = w.root.get("title").and_then(Node::as_str).map(str::to_string);
            let dashboard = Dashboard { at: self.position(w.file, w.at), title, widgets };
            self.project.dashboards.insert(name.clone(), dashboard);
        }
        self.fill_faceplates(faceplates);
    }

    fn widgets(&mut self, name: &str, w: &Written<'a>, faceplates: &mut Vec<FaceplateUse<'a>>) -> Vec<Widget> {
        self.fields(w.file, &w.path, w.root.entries().unwrap_or_default(), &DASHBOARD_FIELDS, None);
        let path = format!("{}.widgets", w.path);
        let written = w.root.get("widgets");
        let Some(items) = written.and_then(Node::items).filter(|items| !items.is_empty()) else {
            let (span, path) = written.map_or((w.at, &w.path), |n| (n.span, &path));
            self.report(diag::DASHBOARD, w.file, path, span, "a dashboard needs a list of widgets", SHAPE);
            return Vec::new();
        };
        let mut widgets = Vec::with_capacity(items.len());
        for (i, node) in items.iter().enumerate() {
            let place = Place { file: w.file, path: format!("{path}[{i}]"), area: name, removed: &w.removed };
            let Some(widget) = self.widget(&place, node) else { continue };
            if let (Show::Faceplate { .. }, Some(area)) = (&widget.show, node.get("area")) {
                let path = format!("{}.area", place.path);
                faceplates.push(FaceplateUse { dashboard: name.into(), index: widgets.len(), file: w.file, path, span: area.span });
            }
            widgets.push(widget);
        }
        widgets
    }

    fn wrong(&mut self, at: &Place, rule: Rule, field: &str, span: Span, message: &str, hint: &str) {
        self.report(rule, at.file, &format!("{}.{field}", at.path), span, message, hint);
    }

    fn widget(&mut self, at: &Place, node: &Node) -> Option<Widget> {
        let Some(entries) = node.entries() else {
            self.report(diag::DASHBOARD, at.file, &at.path, node.span, "a widget must be a mapping", SHAPE);
            return None;
        };
        let kind = self.needed(at, node, "type")?;
        let Some(spec) = WIDGETS.iter().find(|w| w.name == kind) else {
            let hint = format!("Widgets: {}.", WIDGETS.iter().map(|w| w.name).collect::<Vec<_>>().join(", "));
            let span = node.get("type").map_or(node.span, |n| n.span);
            self.wrong(at, diag::DASHBOARD, "type", span, &format!("unknown widget '{kind}'"), &hint);
            return None;
        };
        self.fields(at.file, &at.path, entries, spec.fields, None);
        let text = |key: &str| node.get(key).and_then(Node::as_str).map(str::to_string);
        let show = match spec.name {
            "numeric" => Show::Numeric { tag: self.shown_tag(at, node, Some(false))? },
            "status" => {
                Show::Status { tag: self.shown_tag(at, node, Some(true))?, when_true: text("when_true"), when_false: text("when_false") }
            }
            "trend" => self.trend(at, node)?,
            "alarm_panel" => Show::AlarmPanel { areas: self.areas_shown(at, node) },
            "mimic" => Show::Mimic { mimic: self.shown_mimic(at, node)? },
            "faceplate" => Show::Faceplate { area: self.needed(at, node, "area")?, widgets: Vec::new() },
            "command_button" => self.command_button(at, node)?,
            "setpoint" => Show::Setpoint { command: self.shown_command(at, node)? },
            "heading" => Show::Heading { text: self.needed(at, node, "text")? },
            _ => Show::Text { text: self.needed(at, node, "text")? },
        };
        let width = self.choice(at, node, "width", &Width::ALL.map(|(name, _)| name)).and_then(|w| Width::parse(&w));
        Some(Widget { show, title: text("title"), width: width.unwrap_or(spec.width) })
    }

    fn needed(&mut self, at: &Place, node: &Node, field: &str) -> Option<String> {
        let written = node.get(field);
        let text = written.filter(|n| !n.is_null()).and_then(Node::as_str).filter(|text| !text.is_empty());
        if text.is_none() {
            let (span, path) = written.map_or((node.span, at.path.clone()), |n| (n.span, format!("{}.{field}", at.path)));
            let hint = format!("Write `{field}:` and one value.");
            self.report(diag::DASHBOARD, at.file, &path, span, &format!("this widget needs `{field}`"), &hint);
        }
        text.map(str::to_string)
    }

    fn choice(&mut self, at: &Place, node: &Node, field: &str, known: &[&str]) -> Option<String> {
        let written = node.get(field)?;
        let chosen = written.as_str().filter(|text| known.contains(text));
        if chosen.is_none() {
            let hint = format!("Use {}.", schema::listed(known, "or"));
            self.wrong(at, diag::DASHBOARD, field, written.span, &format!("unknown `{field}`"), &hint);
        }
        chosen.map(str::to_string)
    }

    fn known_tag(&mut self, at: &Place, field: &str, node: &Node, bool_wanted: Option<bool>) -> Option<String> {
        let path = node.as_str().unwrap_or_default();
        let Some(known) = self.project.tags.get(path) else {
            if !left_out(at, &at.removed.tags, path) {
                let message = format!("no tag named '{path}'");
                self.wrong(
                    at,
                    diag::DASHBOARD_TAG,
                    field,
                    node.span,
                    &message,
                    "Show a tag that exists under config/tags/, by its full path.",
                );
            }
            return None;
        };
        let (message, hint) = match (bool_wanted, known.ty == TagType::Bool) {
            (Some(true), false) => (format!("'{path}' is not a bool tag, so it has no status"), "Use `type: numeric` for a number."),
            (Some(false), true) => (format!("'{path}' is a bool tag, not a number"), "Use `type: status` for a bool."),
            _ => return Some(path.into()),
        };
        self.wrong(at, diag::DASHBOARD_TAG, field, node.span, &message, hint);
        None
    }

    fn shown_tag(&mut self, at: &Place, node: &Node, bool_wanted: Option<bool>) -> Option<String> {
        self.needed(at, node, "tag")?;
        self.known_tag(at, "tag", node.get("tag")?, bool_wanted)
    }

    fn trend(&mut self, at: &Place, node: &Node) -> Option<Show> {
        let written = node.get("tags");
        let Some(items) = written.and_then(Node::items).filter(|items| (1..=MAX_PENS).contains(&items.len())) else {
            let span = written.map_or(node.span, |n| n.span);
            let hint = "Example: tags: [station.flow, station.tank_level].";
            self.wrong(at, diag::DASHBOARD, "tags", span, &format!("a trend takes a list of 1 to {MAX_PENS} tags"), hint);
            return None;
        };
        let tags: Vec<String> = items.iter().filter_map(|item| self.known_tag(at, "tags", item, None)).collect();
        let span = self.choice(at, node, "span", &SPANS).unwrap_or_else(|| DEFAULT_SPAN.into());
        (!tags.is_empty()).then_some(Show::Trend { tags, span })
    }

    fn is_area(&self, name: &str) -> bool {
        self.project.areas().iter().any(|area| area.as_str() == name)
    }

    fn unknown_area(&mut self, at: (&str, &str, Span), name: &str) {
        let areas: Vec<String> = self.project.areas().iter().map(ToString::to_string).collect();
        let hint = format!("Areas in this project: {}.", areas.join(", "));
        self.report(diag::DASHBOARD_REFERENCE, at.0, at.1, at.2, &format!("no area named '{name}'"), &hint);
    }

    fn areas_shown(&mut self, at: &Place, node: &Node) -> Vec<String> {
        let Some(written) = node.get("areas") else { return Vec::new() };
        let Some(items) = written.items().filter(|items| !items.is_empty()) else {
            let hint = "Example: areas: [station]. Without `areas` the panel lists the whole site.";
            self.wrong(at, diag::DASHBOARD, "areas", written.span, "`areas` must be a list of areas", hint);
            return Vec::new();
        };
        let mut areas = Vec::with_capacity(items.len());
        for item in items {
            let name = item.as_str().unwrap_or_default();
            if !self.is_area(name) {
                self.unknown_area((at.file, &format!("{}.areas", at.path), item.span), name);
            }
            areas.push(name.to_string());
        }
        areas
    }

    fn shown_mimic(&mut self, at: &Place, node: &Node) -> Option<String> {
        let name = self.needed(at, node, "mimic")?;
        let file = format!("{}{name}.svg", crate::mimic::DIR);
        if !self.files.contains_key(&file) {
            let span = node.get("mimic").map_or(node.span, |n| n.span);
            let hint = "Name a drawing of config/mimics/ without its .svg.";
            self.wrong(at, diag::DASHBOARD_REFERENCE, "mimic", span, &format!("there is no {file}"), hint);
            return None;
        }
        Some(name)
    }

    fn shown_command(&mut self, at: &Place, node: &Node) -> Option<String> {
        let command = self.needed(at, node, "command")?;
        if self.project.commands.contains_key(command.as_str()) {
            return Some(command);
        }
        if !left_out(at, &at.removed.commands, &command) {
            let is_tag = self.project.tags.contains_key(command.as_str());
            let message = if is_tag { format!("'{command}' is a tag, not a command") } else { format!("no command named '{command}'") };
            let hint = "Name a command defined under config/commands/ or by a device type; a screen never writes a tag.";
            let span = node.get("command").map_or(node.span, |n| n.span);
            self.wrong(at, diag::DASHBOARD_COMMAND, "command", span, &message, hint);
        }
        None
    }

    fn command_button(&mut self, at: &Place, node: &Node) -> Option<Show> {
        let command = self.shown_command(at, node)?;
        let written = node.get("buttons");
        let Some(items) = written.and_then(Node::items).filter(|items| !items.is_empty()) else {
            let (span, path) = written.map_or((node.span, at.path.clone()), |n| (n.span, format!("{}.buttons", at.path)));
            self.report(diag::DASHBOARD, at.file, &path, span, "this widget needs `buttons`, a list", BUTTONS);
            return None;
        };
        let mut buttons: Vec<Button> = Vec::with_capacity(items.len());
        for (i, item) in items.iter().enumerate() {
            let place = Place { path: format!("{}.buttons[{i}]", at.path), ..*at };
            let Some(button) = self.button(&place, item, &command) else { continue };
            if buttons.iter().any(|b| b.value == button.value) {
                let message = format!("another button of this card sends {}", button.value);
                let span = item.get("value").map_or(item.span, |n| n.span);
                self.wrong(&place, diag::DASHBOARD, "value", span, &message, "Give each button of a card a value of its own.");
                continue;
            }
            buttons.push(button);
        }
        (!buttons.is_empty()).then_some(Show::CommandButton { command, buttons })
    }

    fn button(&mut self, at: &Place, node: &Node, command: &str) -> Option<Button> {
        let Some(entries) = node.entries() else {
            self.report(diag::DASHBOARD, at.file, &at.path, node.span, "a button must be a mapping", BUTTONS);
            return None;
        };
        self.fields(at.file, &at.path, entries, &BUTTON_FIELDS, None);
        let label = self.needed(at, node, "label");
        let written = self.needed(at, node, "value")?;
        if let Some((message, hint)) = refused_value(command, self.project.commands.get(command)?, &written) {
            self.wrong(at, diag::DASHBOARD_COMMAND, "value", node.get("value")?.span, &message, hint);
            return None;
        }
        let value = yaml::number(&written).map_or_else(|| Json::Bool(written == "true"), yaml::number_json);
        Some(Button { value, label: label? })
    }

    fn fill_faceplates(&mut self, uses: Vec<FaceplateUse>) {
        let screens: BTreeMap<String, Vec<Widget>> = self.project.dashboards.iter().map(|(n, d)| (n.clone(), d.widgets.clone())).collect();
        for used in uses {
            let shown = screens[&used.dashboard].get(used.index).map(|w| &w.show);
            let Some(Show::Faceplate { area, .. }) = shown else { continue };
            if !self.is_area(area) {
                self.unknown_area((used.file, &used.path, used.span), area);
                continue;
            }
            let content = screens.get(area).cloned().unwrap_or_else(|| tag_widgets(&self.project, area));
            if content.iter().any(|w| matches!(w.show, Show::Faceplate { .. })) {
                let message = format!("the dashboard of '{area}' holds faceplates itself");
                let hint = "A faceplate goes one level deep: place the inner areas on this dashboard directly.";
                self.report(diag::DASHBOARD_REFERENCE, used.file, &used.path, used.span, &message, hint);
                continue;
            }
            let widget = self.project.dashboards.get_mut(&used.dashboard).and_then(|d| d.widgets.get_mut(used.index));
            if let Some(Show::Faceplate { widgets, .. }) = widget.map(|w| &mut w.show) {
                *widgets = content;
            }
        }
    }
}

fn left_out(at: &Place, removed: &[String], path: &str) -> bool {
    path.split_once('.').is_some_and(|(area, name)| area == at.area && removed.iter().any(|r| r == name))
}
