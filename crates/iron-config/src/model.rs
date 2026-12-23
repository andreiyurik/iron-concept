use crate::dashboard::Dashboard;
use crate::mimic::Mimic;
use crate::protocol::{Address, Settings};
use crate::schema::POLICIES;
use crate::yaml::{Member, Value};
use iron_domain::alarm::NamedAlarm;
use iron_domain::auth::Role;
use iron_domain::command::{grace, CommandDef};
use iron_domain::expr::Expr;
use iron_domain::history::{in_force_for, InForce, Retention};
use iron_domain::path::{Alias, AreaName, CommandPath, Leaf, TagPath};
use iron_domain::rule::NamedRule;
use iron_domain::scaling::Scaling;
use iron_domain::sim::Generator;
use iron_domain::time::Millis;
use iron_domain::transport::{Ownership, DEFAULT_HEARTBEAT_INTERVAL};
use iron_domain::TagType;
use std::collections::{BTreeMap, BTreeSet};

pub const DEFAULT_SCAN_RATE: Millis = Millis::from_secs(1);
pub const DEFAULT_DEADBAND: f64 = 0.0;
pub const BOOL_DEADBAND: f64 = 0.0;
pub const DEFAULT_ADJUSTABLE: bool = true;
pub const DEFAULT_ON_DELAY: Millis = Millis::ZERO;
pub const DEFAULT_OFF_DELAY: Millis = Millis::ZERO;
pub const DEFAULT_ALARM_DEADBAND: f64 = 0.0;
pub const MAX_PORT: u16 = u16::MAX;
pub const DEFAULT_TIMEOUT: Millis = Millis::from_secs(1);
pub const DEFAULT_RETRIES: u32 = 1;
pub const MAX_RETRIES: u32 = 100;
pub const DEFAULT_REQUIRES_ROLE: Role = iron_domain::command::DEFAULT_ROLE;
pub const DEFAULT_REQUIRES_CONFIRM: bool = iron_domain::command::DEFAULT_REQUIRES_CONFIRM;
pub const DEFAULT_FEEDBACK_TIMEOUT: Millis = iron_domain::command::DEFAULT_FEEDBACK_TIMEOUT;
pub const DEFAULT_FEEDBACK_TOLERANCE_SHARE_OF_LIMITS: f64 = iron_domain::command::DEFAULT_TOLERANCE_SHARE_OF_LIMITS;
pub const COMMAND_TTL: Millis = iron_domain::command::DEFAULT_TTL;

#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Device(Address),
    Sim(Generator),
    Unsupported(String),
}

impl Source {
    #[must_use]
    pub fn device(&self) -> Option<&Address> {
        match self {
            Source::Device(address) => Some(address),
            Source::Sim(_) | Source::Unsupported(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tag {
    pub ty: TagType,
    pub unit: Option<String>,
    pub description: Option<String>,
    pub signal: Option<String>,
    pub source: Option<Source>,
    pub simulate: Option<Generator>,
    pub derived: Option<Expr>,
    pub scan_rate: Option<Millis>,
    pub deadband: f64,
    pub range: Option<(f64, f64)>,
    pub scaling: Option<Scaling>,
    pub alarms: Vec<NamedAlarm>,
    pub alarm_info: BTreeMap<String, AlarmInfo>,
}

impl Tag {
    #[must_use]
    pub fn decimals(&self) -> Option<u8> {
        const RANGE_STEPS: f64 = 1000.0;
        const FINEST: u8 = 6;
        let step = match (self.ty, self.range) {
            (TagType::Bool, _) => return None,
            (ty, _) if !matches!(ty, TagType::Float32 | TagType::Float64) && self.scaling.is_none() => return Some(0),
            _ if self.deadband > 0.0 => self.deadband,
            (_, Some((low, high))) if high > low => (high - low) / RANGE_STEPS,
            _ => return None,
        };
        let resolves = |digits: &u8| 10f64.powi(-i32::from(*digits)) <= step * (1.0 + 1e-9);
        Some((0..FINEST).find(resolves).unwrap_or(FINEST))
    }

    #[must_use]
    pub fn simulation(&self) -> Option<&Generator> {
        match (&self.source, &self.simulate) {
            (Some(Source::Sim(generator)), _) | (_, Some(generator)) => Some(generator),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Command {
    pub def: CommandDef,
    pub target: Source,
    pub unit: Option<String>,
    pub description: Option<String>,
    pub protection: Option<String>,
    pub rules: Vec<NamedRule>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AlarmInfo {
    pub priority: u8,
    pub message: String,
    pub suppressed_when: Option<Expr>,
    pub cause: Option<String>,
    pub consequence: Option<String>,
    pub operator_action: Option<String>,
    pub adjustable: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Connection {
    pub timeout: Millis,
    pub retries: u32,
    pub settings: Settings,
}

impl Connection {
    #[must_use]
    pub fn endpoint(&self) -> String {
        self.settings.endpoint()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipient {
    pub channel: String,
    pub address: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub after: Millis,
    pub notify: Vec<String>,
}

pub const DEFAULT_ALIVE_EVERY: Millis = Millis::from_hours(24);
pub const DEFAULT_PING_EVERY: Millis = Millis::from_mins(5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Liveness {
    pub every: Millis,
    pub notify: Vec<String>,
    pub ping_every: Millis,
}

impl Default for Liveness {
    fn default() -> Liveness {
        Liveness { every: DEFAULT_ALIVE_EVERY, notify: Vec::new(), ping_every: DEFAULT_PING_EVERY }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Notifications {
    pub recipients: BTreeMap<String, Recipient>,
    pub policies: BTreeMap<u8, Vec<Step>>,
    pub liveness: Liveness,
    pub link: Option<String>,
}

impl Notifications {
    #[must_use]
    pub fn priority_of(policy: &str) -> Option<u8> {
        POLICIES.iter().position(|p| p.name == policy).and_then(|i| u8::try_from(i + 1).ok())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamKind {
    Number,
    Integer,
    Bool,
    Text,
}

impl ParamKind {
    pub const NAMES: &str = "number, integer, bool, or text";

    #[must_use]
    pub fn parse(name: &str) -> Option<ParamKind> {
        Some(match name {
            "number" => ParamKind::Number,
            "integer" => ParamKind::Integer,
            "bool" => ParamKind::Bool,
            "text" => ParamKind::Text,
            _ => return None,
        })
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            ParamKind::Number => "number",
            ParamKind::Integer => "integer",
            ParamKind::Bool => "bool",
            ParamKind::Text => "text",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TypeParam {
    pub kind: Option<ParamKind>,
    pub default: Option<Value>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeviceType {
    pub at: Position,
    pub extends: Option<String>,
    pub description: Option<String>,
    pub params: BTreeMap<String, TypeParam>,
    pub tags: Vec<String>,
    pub commands: Vec<String>,
    pub dashboard: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Instance {
    pub at: Position,
    pub of: String,
    pub given: BTreeMap<String, Value>,
    pub defaulted: BTreeMap<String, Value>,
    pub overrides: Vec<String>,
    pub tags: Vec<String>,
    pub commands: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Project {
    pub tags: BTreeMap<TagPath, Tag>,
    pub commands: BTreeMap<CommandPath, Command>,
    pub derived_order: Vec<TagPath>,
    pub connections: BTreeMap<Alias, Connection>,
    pub historian: Retention,
    pub notifications: Option<Notifications>,
    pub mimics: BTreeMap<String, Mimic>,
    pub dashboards: BTreeMap<String, Dashboard>,
    pub types: BTreeMap<String, DeviceType>,
    pub instances: BTreeMap<String, Instance>,
    pub declared: Declarations,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Position {
    pub file: String,
    pub line: usize,
    pub col: usize,
}

pub type Fields = Vec<Member>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Field {
    Direct(&'static str),
    InAlarm { alarm: String, field: &'static str },
}

impl Field {
    #[must_use]
    pub fn dotted(&self) -> String {
        match self {
            Field::Direct(field) => (*field).to_string(),
            Field::InAlarm { alarm, field } => format!("alarms.{alarm}.{field}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
    pub field: Field,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Misplaced {
    NoParent(Field),
    NotWritten(Field),
    AlreadyWritten(Field),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Declaration {
    at: Position,
    written: Fields,
    defaulted: Vec<Field>,
    effective: Fields,
}

impl Declaration {
    pub fn new(at: Position, written: Fields, defaults: Vec<Setting>, overrides: Vec<Setting>) -> Result<Declaration, Misplaced> {
        let mut effective = written.clone();
        let mut defaulted = Vec::with_capacity(defaults.len());
        for d in defaults {
            place(&mut effective, &d.field, d.value, Placement::Default)?;
            defaulted.push(d.field);
        }
        for o in overrides {
            place(&mut effective, &o.field, o.value, Placement::Override)?;
        }
        Ok(Declaration { at, written, defaulted, effective })
    }

    #[must_use]
    pub fn at(&self) -> &Position {
        &self.at
    }

    #[must_use]
    pub fn written(&self) -> &Fields {
        &self.written
    }

    #[must_use]
    pub fn defaulted(&self) -> &[Field] {
        &self.defaulted
    }

    #[must_use]
    pub fn effective(&self) -> &Fields {
        &self.effective
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Placement {
    Default,
    Override,
}

fn place(fields: &mut Fields, field: &Field, value: Value, placement: Placement) -> Result<(), Misplaced> {
    let target = match field {
        Field::Direct(_) => fields,
        Field::InAlarm { alarm, .. } => {
            let alarms = map_in(fields, "alarms").ok_or_else(|| Misplaced::NoParent(field.clone()))?;
            map_in(alarms, alarm).ok_or_else(|| Misplaced::NoParent(field.clone()))?
        }
    };
    let key = match field {
        Field::Direct(key) | Field::InAlarm { field: key, .. } => *key,
    };
    match (target.iter_mut().find(|m| m.key == key), placement) {
        (None, Placement::Default) => target.push(Member { key: key.to_string(), value }),
        (Some(existing), Placement::Override) => existing.value = value,
        (Some(_), Placement::Default) => return Err(Misplaced::AlreadyWritten(field.clone())),
        (None, Placement::Override) => return Err(Misplaced::NotWritten(field.clone())),
    }
    Ok(())
}

fn map_in<'a>(fields: &'a mut Fields, key: &str) -> Option<&'a mut Fields> {
    match fields.iter_mut().find(|m| m.key == key).map(|m| &mut m.value) {
        Some(Value::Map(inner)) => Some(inner),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Declarations {
    pub tags: BTreeMap<TagPath, Declaration>,
    pub commands: BTreeMap<CommandPath, Declaration>,
    pub connections: BTreeMap<Alias, Declaration>,
}

impl Project {
    #[must_use]
    pub fn addresses_behind(&self, tag: &str) -> Vec<&Address> {
        self.device_tags_behind(tag).into_iter().map(|(_, _, address)| address).collect()
    }

    #[must_use]
    pub fn device_tags_behind(&self, tag: &str) -> Vec<(&TagPath, &Tag, &Address)> {
        let (mut waiting, mut seen, mut read) = (vec![tag], BTreeSet::new(), Vec::new());
        while let Some(path) = waiting.pop() {
            let Some((path, tag)) = self.tags.get_key_value(path).filter(|(path, _)| seen.insert(*path)) else { continue };
            if let Some(Source::Device(address)) = &tag.source {
                read.push((path, tag, address));
            }
            waiting.extend(tag.derived.iter().flat_map(|derived| derived.refs()));
        }
        read
    }

    #[must_use]
    pub fn connection_of(&self, address: &Address) -> (Alias, Connection) {
        match self.connections.get_key_value(address.host()) {
            Some((alias, connection)) => (alias.clone(), connection.clone()),
            None => (Alias::of_host(address.host()), address.protocol().literal(address.host())),
        }
    }

    #[must_use]
    pub fn grace_of(&self, command: &Command) -> Millis {
        let (timeout, retries) = command.target.device().map_or((DEFAULT_TIMEOUT, DEFAULT_RETRIES), |target| {
            let (_, connection) = self.connection_of(target);
            (connection.timeout, connection.retries)
        });
        grace(DEFAULT_HEARTBEAT_INTERVAL, timeout, retries)
    }

    #[must_use]
    pub fn only_screens_differ(&self, other: &Project) -> bool {
        let Project {
            tags,
            commands,
            derived_order,
            connections,
            historian,
            notifications,
            mimics,
            dashboards,
            types,
            instances,
            declared,
        } = self;
        (*mimics != other.mimics || *dashboards != other.dashboards)
            && *tags == other.tags
            && *commands == other.commands
            && *derived_order == other.derived_order
            && *connections == other.connections
            && *historian == other.historian
            && *notifications == other.notifications
            && *types == other.types
            && *instances == other.instances
            && *declared == other.declared
    }

    #[must_use]
    pub fn in_force(&self, heartbeat: Millis) -> InForce {
        let default = in_force_for(heartbeat, Millis::ZERO);
        let tags = self
            .tags
            .iter()
            .map(|(path, tag)| (path.clone(), tag.scan_rate.map_or(default, |scan_rate| in_force_for(heartbeat, scan_rate))))
            .collect();
        InForce { default, tags }
    }

    #[must_use]
    pub fn areas(&self) -> Vec<AreaName> {
        let areas: BTreeSet<AreaName> = self.tags.keys().map(TagPath::area).collect();
        areas.into_iter().collect()
    }

    #[must_use]
    pub fn derived_evaluated_by(&self, areas: &[AreaName]) -> BTreeSet<TagPath> {
        let owned = |path: &TagPath| path.in_any(areas);
        let mut known: BTreeSet<&str> =
            self.tags.iter().filter(|(path, tag)| tag.source.is_some() && owned(path)).map(|(path, _)| path.as_str()).collect();
        let mut evaluated = BTreeSet::new();
        for path in &self.derived_order {
            let Some(expr) = self.tags.get(path).and_then(|t| t.derived.as_ref()) else { continue };
            if owned(path) && expr.refs().iter().all(|r| known.contains(r)) {
                known.insert(path.as_str());
                evaluated.insert(path.clone());
            }
        }
        evaluated
    }

    #[must_use]
    pub fn server_derived(&self, ownership: &[Ownership]) -> Vec<TagPath> {
        let by_edges: BTreeSet<TagPath> = ownership.iter().flat_map(|o| self.derived_evaluated_by(&o.areas)).collect();
        self.derived_order.iter().filter(|path| !by_edges.contains(*path)).cloned().collect()
    }
}

pub const NOTIFY_TAG_PREFIX: &str = "_iron.server.notify";
pub const NOTIFY_CHANNEL_TAGS: [&str; 4] = ["failing", "queued", "dropped", "undeliverable"];
pub const DELIVERY_ALARM: &str = "delivery";
pub const HISTORIAN_FULL_ALARM: &str = "full";
pub const SYSTEM_ALARM_PRIORITY: u8 = 1;

#[must_use]
pub fn historian_full_tag() -> TagPath {
    TagPath::reserved(Leaf::new("server.historian")).leaf(Leaf::new("full"))
}

#[must_use]
pub fn historian_full_alarm() -> AlarmInfo {
    AlarmInfo {
        priority: SYSTEM_ALARM_PRIORITY,
        message: "History is not being stored: the data disk is nearly full".to_string(),
        suppressed_when: None,
        cause: Some("The disk holding the data directory has less free room than the reserve the alarm journal and the other stores need.".to_string()),
        consequence: Some("Alarms, the alarm journal, and notifications keep working; trends will show a gap for the time history was not stored.".to_string()),
        operator_action: Some("Free space on the data disk or shorten the raw retention in config/historian.yaml; history resumes by itself once there is room.".to_string()),
        adjustable: false,
    }
}
pub const PING_URL_VARIABLE: &str = "IRON_PING_URL";

#[must_use]
pub fn channel_variable(channel: &str) -> Option<&'static str> {
    (channel == "telegram").then_some(crate::validate::TELEGRAM_TOKEN_VARIABLE)
}

#[must_use]
pub fn delivery_alarm_tag(channel: &str) -> Option<TagPath> {
    TagPath::parse(&format!("{NOTIFY_TAG_PREFIX}.{channel}.failing")).ok()
}

#[must_use]
pub fn notify_health_tags(n: &Notifications) -> Vec<TagPath> {
    let channels: BTreeSet<&str> = n.recipients.values().map(|r| r.channel.as_str()).collect();
    let tags = channels.iter().flat_map(|c| NOTIFY_CHANNEL_TAGS.iter().map(move |t| format!("{NOTIFY_TAG_PREFIX}.{c}.{t}")));
    tags.chain([format!("{NOTIFY_TAG_PREFIX}.ping.failing")]).filter_map(|t| TagPath::parse(&t).ok()).collect()
}

#[must_use]
pub fn policy_name(priority: u8) -> Option<&'static str> {
    POLICIES.get(usize::from(priority).checked_sub(1)?).map(|p| p.name)
}
