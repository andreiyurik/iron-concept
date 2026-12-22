use crate::model::{Position, Project};
use crate::schema::{WidgetSpec, WIDGETS};
use iron_domain::path::TagPath;
use iron_domain::TagType;
use serde::Serialize;
use serde_json::Value as Json;
use std::collections::BTreeSet;

pub const MAX_PENS: usize = 6;
pub const SPANS: [&str; 4] = ["10m", "1h", "8h", "24h"];
pub const DEFAULT_SPAN: &str = "1h";
const MAX_UNITS_ON_A_TREND: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Width {
    Quarter,
    Third,
    Half,
    TwoThirds,
    Full,
}

impl Width {
    pub const ALL: [(&'static str, Width); 5] = [
        ("quarter", Width::Quarter),
        ("third", Width::Third),
        ("half", Width::Half),
        ("two_thirds", Width::TwoThirds),
        ("full", Width::Full),
    ];

    #[must_use]
    pub fn name(self) -> &'static str {
        Width::ALL[self as usize].0
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Width> {
        Width::ALL.into_iter().find(|(name, _)| *name == text).map(|(_, width)| width)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Dashboard {
    #[serde(skip)]
    pub at: Position,
    pub title: Option<String>,
    pub widgets: Vec<Widget>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Widget {
    #[serde(flatten)]
    pub show: Show,
    pub title: Option<String>,
    pub width: Width,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Button {
    pub value: Json,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Show {
    Numeric { tag: String },
    Status { tag: String, when_true: Option<String>, when_false: Option<String> },
    Trend { tags: Vec<String>, span: String },
    AlarmPanel { areas: Vec<String> },
    Mimic { mimic: String },
    Faceplate { area: String, widgets: Vec<Widget> },
    CommandButton { command: String, buttons: Vec<Button> },
    Setpoint { command: String },
    Heading { text: String },
    Text { text: String },
}

impl Show {
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Show::Numeric { .. } => "numeric",
            Show::Status { .. } => "status",
            Show::Trend { .. } => "trend",
            Show::AlarmPanel { .. } => "alarm_panel",
            Show::Mimic { .. } => "mimic",
            Show::Faceplate { .. } => "faceplate",
            Show::CommandButton { .. } => "command_button",
            Show::Setpoint { .. } => "setpoint",
            Show::Heading { .. } => "heading",
            Show::Text { .. } => "text",
        }
    }

    #[must_use]
    pub fn spec(&self) -> &'static WidgetSpec {
        WIDGETS.iter().find(|w| w.name == self.name()).unwrap_or(&WIDGETS[0])
    }

    #[must_use]
    pub fn tags(&self) -> Vec<&str> {
        match self {
            Show::Numeric { tag } | Show::Status { tag, .. } => vec![tag],
            Show::Trend { tags, .. } => tags.iter().map(String::as_str).collect(),
            _ => Vec::new(),
        }
    }
}

impl Widget {
    #[must_use]
    pub fn new(show: Show) -> Widget {
        let width = show.spec().width;
        Widget { show, title: None, width }
    }
}

fn walk<'a>(widgets: &'a [Widget], each: &mut dyn FnMut(&'a Show)) {
    for widget in widgets {
        each(&widget.show);
        if let Show::Faceplate { widgets, .. } = &widget.show {
            walk(widgets, each);
        }
    }
}

impl Dashboard {
    #[must_use]
    pub fn canonical(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    #[must_use]
    pub fn tags(&self) -> BTreeSet<&str> {
        let mut tags = BTreeSet::new();
        walk(&self.widgets, &mut |show| tags.extend(show.tags()));
        tags
    }

    #[must_use]
    pub fn commands<'a>(&'a self, project: &'a Project) -> BTreeSet<&'a str> {
        let mut commands = BTreeSet::new();
        walk(&self.widgets, &mut |show| match show {
            Show::CommandButton { command, .. } | Show::Setpoint { command } => _ = commands.insert(command.as_str()),
            Show::Mimic { mimic } => {
                commands.extend(project.mimics.get(mimic).iter().flat_map(|m| m.commands.iter().map(String::as_str)));
            }
            _ => {}
        });
        commands
    }
}

#[must_use]
pub fn tag_widgets(project: &Project, area: &str) -> Vec<Widget> {
    tags_of(project, area)
        .map(|(path, ty, _)| {
            let tag = path.to_string();
            Widget::new(if ty == TagType::Bool { Show::Status { tag, when_true: None, when_false: None } } else { Show::Numeric { tag } })
        })
        .collect()
}

fn tags_of<'a>(project: &'a Project, area: &'a str) -> impl Iterator<Item = (&'a TagPath, TagType, Option<&'a str>)> {
    project.tags.iter().filter(move |(path, _)| path.area().as_str() == area).map(|(path, tag)| (path, tag.ty, tag.unit.as_deref()))
}

#[must_use]
pub fn starting_point(project: &Project, name: &str) -> Vec<Widget> {
    if let Some(shown) = project.dashboards.get(name) {
        return shown.widgets.clone();
    }
    let areas: Vec<String> = project.areas().iter().map(ToString::to_string).collect();
    if !areas.iter().any(|area| area == name) {
        let mut widgets = vec![Widget::new(Show::AlarmPanel { areas: Vec::new() })];
        widgets.extend(areas.into_iter().map(|area| Widget::new(Show::Faceplate { area, widgets: Vec::new() })));
        return widgets;
    }
    let mut widgets = tag_widgets(project, name);
    let mut units = BTreeSet::new();
    let mut pens: Vec<String> = Vec::new();
    for (path, _, unit) in tags_of(project, name).filter(|(_, ty, _)| *ty != TagType::Bool) {
        if pens.len() < MAX_PENS && (units.contains(&unit) || units.len() < MAX_UNITS_ON_A_TREND) {
            units.insert(unit);
            pens.push(path.to_string());
        }
    }
    if !pens.is_empty() {
        let trend = Widget::new(Show::Trend { tags: pens, span: DEFAULT_SPAN.into() });
        widgets.push(Widget { width: Width::Full, ..trend });
    }
    if project.tags.iter().any(|(path, tag)| path.area().as_str() == name && !tag.alarms.is_empty()) {
        widgets.push(Widget::new(Show::AlarmPanel { areas: vec![name.into()] }));
    }
    widgets
}
