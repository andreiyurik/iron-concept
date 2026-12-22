use crate::dashboard::Width;
use crate::protocol::Protocol;
use iron_domain::history::Retention;
use Shape::{Bool, Literal, Mapping, Named, Number, Steps, Text, Texts};

pub const CONFIG_DIR: &str = "config/";
pub const SCENARIOS_DIR: &str = "test/sim/scenarios/";
pub const PACKAGES_DIR: &str = "packages/";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Tags,
    Commands,
    Connections,
    Historian,
    Notifications,
    Types,
    Dashboards,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Location {
    Directory(&'static str),
    File(&'static str),
}

impl Location {
    #[must_use]
    pub fn path(self) -> &'static str {
        match self {
            Location::Directory(path) | Location::File(path) => path,
        }
    }

    #[must_use]
    pub fn holds(self, file: &str) -> bool {
        match self {
            Location::Directory(dir) => file.starts_with(dir),
            Location::File(path) => file == path,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Text,
    Number,
    Bool,
    Literal,
    Texts(&'static [&'static str]),
    Mapping(&'static [FieldSpec]),
    Named(&'static [FieldSpec]),
    Steps(&'static [FieldSpec]),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldSpec {
    pub name: &'static str,
    pub shape: Shape,
}

pub(crate) const fn field(name: &'static str, shape: Shape) -> FieldSpec {
    FieldSpec { name, shape }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileKind {
    pub kind: Kind,
    pub location: Location,
    pub what: &'static str,
    pub editable: bool,
    pub fields: &'static [FieldSpec],
}

pub const EVIDENCE_DOCUMENT: &str = "document";
pub const EVIDENCE_AT: &str = "at";
pub const EVIDENCE_QUOTE: &str = "quote";
pub const QUOTE_MAX_CHARS: usize = 200;
pub const EVIDENCE_KEYS: [&str; 3] = [EVIDENCE_DOCUMENT, EVIDENCE_AT, EVIDENCE_QUOTE];
pub const EVIDENCE: FieldSpec = field("evidence", Texts(&EVIDENCE_KEYS));

pub const SCALING_FIELDS: [FieldSpec; 2] = [field("raw", Number), field("engineering", Number)];

pub const ALARM_FIELDS: [FieldSpec; 13] = [
    field("limit", Number),
    field("state", Bool),
    field("priority", Number),
    field("message", Text),
    field("deadband", Number),
    field("on_delay", Text),
    field("off_delay", Text),
    field("suppressed_when", Text),
    field("adjustable", Bool),
    field("cause", Text),
    field("consequence", Text),
    field("operator_action", Text),
    EVIDENCE,
];

pub const TAG_FIELDS: [FieldSpec; 13] = [
    field("source", Text),
    field("simulate", Text),
    field("derived", Text),
    field("type", Text),
    field("unit", Text),
    field("description", Text),
    field("scan_rate", Text),
    field("deadband", Number),
    field("range", Number),
    field("scaling", Mapping(&SCALING_FIELDS)),
    field("signal", Text),
    field("alarms", Named(&ALARM_FIELDS)),
    EVIDENCE,
];

pub const RULE_FIELDS: [FieldSpec; 10] = [
    field("when", Text),
    field("until", Text),
    field("at", Text),
    field("from", Text),
    field("to", Text),
    field("days", Text),
    field("on_delay", Text),
    field("off_delay", Text),
    field("value", Literal),
    field("release", Literal),
];

pub const COMMAND_FIELDS: [FieldSpec; 15] = [
    field("target", Text),
    field("type", Text),
    field("unit", Text),
    field("description", Text),
    field("requires_role", Text),
    field("requires_confirm", Bool),
    field("cooldown", Text),
    field("limits", Number),
    field("max_step", Number),
    field("feedback_tag", Text),
    field("feedback_timeout", Text),
    field("feedback_tolerance", Number),
    field("protection", Text),
    field("rules", Named(&RULE_FIELDS)),
    EVIDENCE,
];

const fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut i = 0;
    while i < a.len() && i < b.len() && a[i] == b[i] {
        i += 1;
    }
    i == a.len() && i == b.len()
}

const fn joined<const N: usize>(lists: &[&[FieldSpec]]) -> ([FieldSpec; N], usize) {
    let mut fields = [EVIDENCE; N];
    let (mut len, mut list) = (0, 0);
    while list < lists.len() {
        let mut i = 0;
        while i < lists[list].len() {
            let mut known = 0;
            while known < len && !same(fields[known].name, lists[list][i].name) {
                known += 1;
            }
            if known == len {
                fields[len] = lists[list][i];
                len += 1;
            }
            i += 1;
        }
        list += 1;
    }
    (fields, len)
}

const JOINED_CONNECTION_FIELDS: ([FieldSpec; 64], usize) = joined(Protocol::CONNECTION_FIELDS);
pub const CONNECTION_FIELDS: &[FieldSpec] = JOINED_CONNECTION_FIELDS.0.split_at(JOINED_CONNECTION_FIELDS.1).0;

pub const HISTORIAN_FIELDS: [FieldSpec; 1] = [field("retention", Texts(&Retention::KEYS))];

pub const CHANNEL_FIELDS: [FieldSpec; 1] = [field("telegram", Text)];
pub const STEP_FIELDS: [FieldSpec; 2] = [field("after", Text), field("notify", Text)];
pub const POLICIES: [FieldSpec; 4] = [
    field("critical", Steps(&STEP_FIELDS)),
    field("high", Steps(&STEP_FIELDS)),
    field("medium", Steps(&STEP_FIELDS)),
    field("low", Steps(&STEP_FIELDS)),
];
pub const LIVENESS_FIELDS: [FieldSpec; 3] = [field("every", Text), field("notify", Text), field("ping_every", Text)];
pub const NOTIFICATION_FIELDS: [FieldSpec; 4] = [
    field("recipients", Named(&CHANNEL_FIELDS)),
    field("policies", Mapping(&POLICIES)),
    field("liveness", Mapping(&LIVENESS_FIELDS)),
    field("link", Text),
];

pub const PARAM_FIELDS: [FieldSpec; 3] = [field("type", Text), field("default", Literal), field("description", Text)];
pub const BUTTON_FIELDS: [FieldSpec; 2] = [field("value", Literal), field("label", Text)];
const WIDGET_TYPE: FieldSpec = field("type", Text);
const WIDGET_TITLE: FieldSpec = field("title", Text);
const WIDGET_WIDTH: FieldSpec = field("width", Text);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WidgetSpec {
    pub name: &'static str,
    pub width: Width,
    pub fields: &'static [FieldSpec],
}

macro_rules! widgets {
    ($($name:literal, $width:ident, [$($field:expr),*];)*) => {
        pub const WIDGETS: &[WidgetSpec] = &[
            $(WidgetSpec { name: $name, width: Width::$width, fields: &[WIDGET_TYPE, $($field),*] }),*
        ];
        const JOINED_WIDGET_FIELDS: ([FieldSpec; 64], usize) = joined(&[$(&[WIDGET_TYPE, $($field),*]),*]);
    };
}

widgets! {
    "numeric", Quarter, [field("tag", Text), WIDGET_TITLE, WIDGET_WIDTH];
    "status", Quarter, [field("tag", Text), field("when_true", Text), field("when_false", Text), WIDGET_TITLE, WIDGET_WIDTH];
    "trend", Half, [field("tags", Literal), field("span", Text), WIDGET_TITLE, WIDGET_WIDTH];
    "alarm_panel", Full, [field("areas", Literal), WIDGET_TITLE, WIDGET_WIDTH];
    "mimic", Full, [field("mimic", Text), WIDGET_TITLE, WIDGET_WIDTH];
    "faceplate", Half, [field("area", Text), WIDGET_TITLE, WIDGET_WIDTH];
    "command_button", Quarter, [field("command", Text), field("buttons", Steps(&BUTTON_FIELDS)), WIDGET_TITLE, WIDGET_WIDTH];
    "setpoint", Half, [field("command", Text), WIDGET_TITLE, WIDGET_WIDTH];
    "heading", Full, [field("text", Text)];
    "text", Full, [field("text", Text), WIDGET_WIDTH];
}

pub const DASHBOARD_FIELDS: [FieldSpec; 2] =
    [field("title", Text), field("widgets", Steps(JOINED_WIDGET_FIELDS.0.split_at(JOINED_WIDGET_FIELDS.1).0))];
pub const DASHBOARD: &str = "dashboard";

pub const TYPE_FIELDS: [FieldSpec; 6] = [
    field("extends", Text),
    field("description", Text),
    field("params", Named(&PARAM_FIELDS)),
    field("tags", Named(&TAG_FIELDS)),
    field("commands", Named(&COMMAND_FIELDS)),
    field(DASHBOARD, Mapping(&DASHBOARD_FIELDS)),
];

pub const INSTANCES: &str = "instances";
pub const INSTANCE_FIELDS: [FieldSpec; 3] =
    [field("type", Text), field("tags", Named(&TAG_FIELDS)), field("commands", Named(&COMMAND_FIELDS))];

pub const TAGS: FileKind =
    FileKind { kind: Kind::Tags, location: Location::Directory("config/tags/"), what: "tags", editable: true, fields: &TAG_FIELDS };
pub const COMMANDS: FileKind = FileKind {
    kind: Kind::Commands,
    location: Location::Directory("config/commands/"),
    what: "commands",
    editable: true,
    fields: &COMMAND_FIELDS,
};
pub const CONNECTIONS: FileKind = FileKind {
    kind: Kind::Connections,
    location: Location::File("config/connections.yaml"),
    what: "connections",
    editable: true,
    fields: CONNECTION_FIELDS,
};
pub const HISTORIAN: FileKind = FileKind {
    kind: Kind::Historian,
    location: Location::File("config/historian.yaml"),
    what: "the historian",
    editable: false,
    fields: &HISTORIAN_FIELDS,
};
pub const NOTIFICATIONS: FileKind = FileKind {
    kind: Kind::Notifications,
    location: Location::File("config/notifications.yaml"),
    what: "notifications",
    editable: false,
    fields: &NOTIFICATION_FIELDS,
};

pub const TYPES: FileKind = FileKind {
    kind: Kind::Types,
    location: Location::Directory("config/types/"),
    what: "device types",
    editable: true,
    fields: &TYPE_FIELDS,
};

pub const DASHBOARDS: FileKind = FileKind {
    kind: Kind::Dashboards,
    location: Location::Directory("config/dashboards/"),
    what: "dashboards",
    editable: true,
    fields: &DASHBOARD_FIELDS,
};

pub static FILES: [FileKind; 7] = [TAGS, COMMANDS, CONNECTIONS, HISTORIAN, NOTIFICATIONS, TYPES, DASHBOARDS];

impl FileKind {
    #[must_use]
    pub fn of(file: &str) -> Option<&'static FileKind> {
        match in_package(file) {
            Some((_, inner)) => Some(&TYPES).filter(|types| types.location.holds(inner)),
            None => FILES.iter().find(|kind| kind.location.holds(file)),
        }
    }
}

#[must_use]
pub fn in_package(file: &str) -> Option<(&str, &str)> {
    file.strip_prefix(PACKAGES_DIR)?.split_once('/')
}

#[must_use]
pub fn type_name(file: &str) -> Option<&str> {
    let own = in_package(file).map_or(file, |(_, inner)| inner);
    own.strip_prefix(TYPES.location.path())?.rsplit_once('.').map(|(stem, _)| stem)
}

#[must_use]
pub fn is_yaml(file: &str) -> bool {
    file.ends_with(".yaml") || file.ends_with(".yml")
}

#[must_use]
pub fn names(fields: &[FieldSpec]) -> Vec<&'static str> {
    fields.iter().map(|f| f.name).collect()
}

#[must_use]
pub fn find<'a>(fields: &'a [FieldSpec], name: &str) -> Option<&'a FieldSpec> {
    fields.iter().find(|f| f.name == name)
}

#[must_use]
pub fn known_fields(fields: &[FieldSpec]) -> String {
    format!("Known fields: {}.", names(fields).join(", "))
}

#[must_use]
pub fn listed(items: &[&str], conjunction: &str) -> String {
    match items {
        [] => String::new(),
        [one] => (*one).to_string(),
        [a, b] => format!("{a} {conjunction} {b}"),
        [init @ .., last] => format!("{}, {conjunction} {last}", init.join(", ")),
    }
}
