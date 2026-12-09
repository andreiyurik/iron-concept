use crate::edit::{self, Edit, Member, Value};
use iron_config::diag::Report;
use iron_config::Files;

pub const AGENTS_MD: &str = include_str!("agents.md");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Template {
    Blank,
    Greenhouse,
}

const GREENHOUSE: [(&str, &str); 6] = [
    ("config/connections.yaml", include_str!("../../../examples/greenhouse/config/connections.yaml")),
    ("config/commands/vent.yaml", include_str!("../../../examples/greenhouse/config/commands/vent.yaml")),
    ("config/tags/site.yaml", include_str!("../../../examples/greenhouse/config/tags/site.yaml")),
    ("config/tags/zone_1.yaml", include_str!("../../../examples/greenhouse/config/tags/zone_1.yaml")),
    ("config/tags/zone_2.yaml", include_str!("../../../examples/greenhouse/config/tags/zone_2.yaml")),
    ("test/sim/scenarios/frost_night.yaml", include_str!("../../../examples/greenhouse/test/sim/scenarios/frost_night.yaml")),
];

impl Template {
    pub const NAMES: [&str; 2] = ["blank", "greenhouse"];
    const PLANNED: [&str; 2] = ["pump_station", "workshop"];

    pub const DEFAULT: Template = Template::Blank;

    pub fn parse(name: &str) -> Result<Template, String> {
        match name {
            "blank" => Ok(Template::Blank),
            "greenhouse" => Ok(Template::Greenhouse),
            planned if Self::PLANNED.contains(&planned) => Err(format!("the '{planned}' template does not exist yet")),
            other => Err(format!("unknown template '{other}'; templates: {}", Self::NAMES.join(", "))),
        }
    }

    #[must_use]
    pub fn edits(self) -> Vec<Edit> {
        match self {
            Template::Blank => vec![blank_tag()],
            Template::Greenhouse => Vec::new(),
        }
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Template::Blank => "blank",
            Template::Greenhouse => "greenhouse",
        }
    }
}

pub fn scaffold(template: Template) -> Result<Files, Report> {
    let mut files = match template {
        Template::Blank => edit::apply(&Files::new(), &template.edits())?,
        Template::Greenhouse => {
            let copied: Files = GREENHOUSE.iter().map(|(path, text)| ((*path).to_string(), (*text).to_string())).collect();
            edit::apply(&copied, &[])?;
            copied
        }
    };
    files.insert("AGENTS.md".into(), AGENTS_MD.into());
    Ok(files)
}

fn blank_tag() -> Edit {
    let text = |t: &str| Value::Text(t.into());
    let raw = |t: &str| Value::Raw(t.into());
    let temperature = Value::Map(vec![
        Member::new("source", text("sim://sine:15:25:60s")),
        Member::new("type", raw("float32")),
        Member::new("unit", text("°C")),
        Member::new("range", Value::Seq(vec![raw("0"), raw("40")])),
    ]);
    Edit::Add {
        file: "config/tags/site.yaml".into(),
        path: vec![],
        key: "site".into(),
        value: Value::Map(vec![Member::new("temperature", temperature)]),
    }
}
