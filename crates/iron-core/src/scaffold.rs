use crate::edit::{self, Edit, Member, Value};
use iron_config::diag::Report;
use iron_config::Files;

pub const AGENTS_MD: &str = include_str!("agents.md");

pub const COLLABORATION: [(&str, &str); 3] =
    [("AGENTS.md", AGENTS_MD), (".mcp.json", include_str!("mcp.json")), (".github/CODEOWNERS", include_str!("codeowners"))];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Template {
    Blank,
    Greenhouse,
    PumpStation,
    Boiler,
}

type ExampleFiles = &'static [(&'static str, &'static str)];

macro_rules! example {
    ($dir:literal: $($file:literal),+ $(,)?) => {
        &[$(($file, include_str!(concat!("../../../examples/", $dir, "/", $file)))),+]
    };
}

const GREENHOUSE: ExampleFiles = example!("greenhouse":
    "config/connections.yaml",
    "config/commands/lights.yaml",
    "config/commands/vent.yaml",
    "config/dashboards/greenhouse.yaml",
    "config/tags/site.yaml",
    "config/tags/zone_1.yaml",
    "config/tags/zone_2.yaml",
    "config/types/greenhouse_zone.yaml",
    "test/sim/scenarios/frost_night.yaml",
);

const PUMP_STATION: ExampleFiles = example!("pump_station":
    "config/connections.yaml",
    "config/dashboards/pump_station.yaml",
    "config/mimics/pump_station.svg",
    "config/tags/pumps.yaml",
    "config/tags/station.yaml",
    "config/types/pump.yaml",
    "test/sim/scenarios/tank_draining.yaml",
);

const BOILER: ExampleFiles = example!("boiler":
    "config/connections.yaml",
    "config/commands/boiler.yaml",
    "config/dashboards/boiler_house.yaml",
    "config/tags/boiler.yaml",
    "test/sim/scenarios/overheat.yaml",
);

impl Template {
    pub const ALL: [Template; 4] = [Template::Blank, Template::Greenhouse, Template::PumpStation, Template::Boiler];
    pub const NAMES: [&str; 4] = ["blank", "greenhouse", "pump_station", "boiler"];
    const PLANNED: [&str; 1] = ["workshop"];

    pub const DEFAULT: Template = Template::Blank;

    pub fn parse(name: &str) -> Result<Template, String> {
        match Self::ALL.into_iter().find(|t| t.name() == name) {
            Some(template) => Ok(template),
            None if Self::PLANNED.contains(&name) => Err(format!("the '{name}' template does not exist yet")),
            None => Err(format!("unknown template '{name}'; templates: {}", Self::NAMES.join(", "))),
        }
    }

    #[must_use]
    pub fn edits(self) -> Vec<Edit> {
        match self {
            Template::Blank => vec![blank_tag()],
            Template::Greenhouse | Template::PumpStation | Template::Boiler => Vec::new(),
        }
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Template::Blank => "blank",
            Template::Greenhouse => "greenhouse",
            Template::PumpStation => "pump_station",
            Template::Boiler => "boiler",
        }
    }

    fn files(self) -> ExampleFiles {
        match self {
            Template::Blank => &[],
            Template::Greenhouse => GREENHOUSE,
            Template::PumpStation => PUMP_STATION,
            Template::Boiler => BOILER,
        }
    }
}

pub fn scaffold(template: Template) -> Result<Files, Report> {
    let mut files: Files = template.files().iter().map(|(path, text)| ((*path).to_string(), (*text).to_string())).collect();
    let edited = edit::apply(&files, &template.edits())?;
    files.extend(edited);
    files.extend(COLLABORATION.map(|(path, text)| (path.to_string(), text.to_string())));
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
