use crate::yaml::Value;
use iron_domain::alarm::AlarmDef;
use iron_domain::decode::ByteOrder;
use iron_domain::expr::Expr;
use iron_domain::history::{in_force_for, InForce, Retention};
use iron_domain::poll::MAX_REGISTERS;
use iron_domain::scaling::Scaling;
use iron_domain::sim::Generator;
use iron_domain::source::ModbusSource;
use iron_domain::transport::area;
use iron_domain::TagType;
use std::collections::{BTreeMap, BTreeSet};

pub const DEFAULT_SCAN_RATE_MS: i64 = 1_000;
pub const DEFAULT_DEADBAND: f64 = 0.0;
pub const BOOL_DEADBAND: f64 = 0.0;
pub const DEFAULT_ADJUSTABLE: bool = true;
pub const DEFAULT_ON_DELAY_MS: i64 = 0;
pub const DEFAULT_OFF_DELAY_MS: i64 = 0;
pub const DEFAULT_ALARM_DEADBAND: f64 = 0.0;
pub const DEFAULT_PORT: u16 = 502;
pub const MAX_PORT: u16 = u16::MAX;
pub const DEFAULT_UNIT: u8 = 1;
pub const DEFAULT_ORDER: ByteOrder = ByteOrder::Abcd;
pub const DEFAULT_TIMEOUT_MS: i64 = 1_000;
pub const DEFAULT_RETRIES: u32 = 1;
pub const DEFAULT_MAX_BLOCK: u16 = MAX_REGISTERS;
pub const DEFAULT_MAX_GAP: u16 = 0;

#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Modbus(ModbusSource),
    Sim(Generator),
    Unsupported(String),
}

#[derive(Debug, Clone)]
pub struct Tag {
    pub ty: TagType,
    pub unit: Option<String>,
    pub description: Option<String>,
    pub signal: Option<String>,
    pub source: Option<Source>,
    pub simulate: Option<Generator>,
    pub derived: Option<Expr>,
    pub scan_rate_ms: Option<i64>,
    pub deadband: f64,
    pub range: Option<(f64, f64)>,
    pub scaling: Option<Scaling>,
    pub alarms: Vec<(String, AlarmDef)>,
    pub alarm_info: BTreeMap<String, AlarmInfo>,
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
    pub host: String,
    pub port: u16,
    pub unit: u8,
    pub order: ByteOrder,
    pub timeout_ms: i64,
    pub retries: u32,
    pub max_block: u16,
    pub max_gap: u16,
}

impl Connection {
    #[must_use]
    pub fn literal(host: &str) -> Connection {
        Connection {
            host: host.to_string(),
            port: DEFAULT_PORT,
            unit: DEFAULT_UNIT,
            order: DEFAULT_ORDER,
            timeout_ms: DEFAULT_TIMEOUT_MS,
            retries: DEFAULT_RETRIES,
            max_block: DEFAULT_MAX_BLOCK,
            max_gap: DEFAULT_MAX_GAP,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipient {
    pub channel: String,
    pub address: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub after_ms: i64,
    pub notify: Vec<String>,
}

pub const DEFAULT_ALIVE_EVERY_MS: i64 = 24 * 3_600_000;
pub const DEFAULT_PING_EVERY_MS: i64 = 5 * 60_000;
pub const POLICY_NAMES: [&str; 4] = ["critical", "high", "medium", "low"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Liveness {
    pub every_ms: i64,
    pub notify: Vec<String>,
    pub ping_every_ms: i64,
}

impl Default for Liveness {
    fn default() -> Liveness {
        Liveness { every_ms: DEFAULT_ALIVE_EVERY_MS, notify: Vec::new(), ping_every_ms: DEFAULT_PING_EVERY_MS }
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
        POLICY_NAMES.iter().position(|p| *p == policy).and_then(|i| u8::try_from(i + 1).ok())
    }
}

#[derive(Debug, Clone, Default)]
pub struct Project {
    pub tags: BTreeMap<String, Tag>,
    pub derived_order: Vec<String>,
    pub connections: BTreeMap<String, Connection>,
    pub historian: Retention,
    pub notifications: Option<Notifications>,
    pub declared: Declarations,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Position {
    pub file: String,
    pub line: usize,
    pub col: usize,
}

pub type Fields = Vec<(String, Value)>;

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
    match (target.iter_mut().find(|(k, _)| k == key), placement) {
        (None, Placement::Default) => target.push((key.to_string(), value)),
        (Some((_, existing)), Placement::Override) => *existing = value,
        (Some(_), Placement::Default) => return Err(Misplaced::AlreadyWritten(field.clone())),
        (None, Placement::Override) => return Err(Misplaced::NotWritten(field.clone())),
    }
    Ok(())
}

fn map_in<'a>(fields: &'a mut Fields, key: &str) -> Option<&'a mut Fields> {
    match fields.iter_mut().find(|(k, _)| k == key) {
        Some((_, Value::Map(inner))) => Some(inner),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Declarations {
    pub tags: BTreeMap<String, Declaration>,
    pub commands: BTreeMap<String, Declaration>,
    pub connections: BTreeMap<String, Declaration>,
}

impl Project {
    #[must_use]
    pub fn in_force(&self, heartbeat_ms: i64) -> InForce {
        let default_ms = in_force_for(heartbeat_ms, 0);
        let tags = self
            .tags
            .iter()
            .map(|(path, tag)| (path.clone(), tag.scan_rate_ms.map_or(default_ms, |scan_rate_ms| in_force_for(heartbeat_ms, scan_rate_ms))))
            .collect();
        InForce { default_ms, tags }
    }

    #[must_use]
    pub fn areas(&self) -> Vec<String> {
        let areas: BTreeSet<&str> = self.tags.keys().map(|path| area(path)).collect();
        areas.into_iter().map(str::to_string).collect()
    }

    #[must_use]
    pub fn derived_evaluated_by(&self, areas: &[String]) -> BTreeSet<String> {
        let owned = |path: &str| areas.iter().any(|a| a == area(path));
        let mut known: BTreeSet<&str> =
            self.tags.iter().filter(|(path, tag)| tag.source.is_some() && owned(path)).map(|(path, _)| path.as_str()).collect();
        let mut evaluated = BTreeSet::new();
        for path in &self.derived_order {
            let Some(expr) = self.tags.get(path).and_then(|t| t.derived.as_ref()) else { continue };
            if owned(path) && expr.refs().iter().all(|r| known.contains(r)) {
                known.insert(path);
                evaluated.insert(path.clone());
            }
        }
        evaluated
    }

    #[must_use]
    pub fn server_derived(&self, ownership: &[(String, Vec<String>)]) -> Vec<String> {
        let by_edges: BTreeSet<String> = ownership.iter().flat_map(|(_, areas)| self.derived_evaluated_by(areas)).collect();
        self.derived_order.iter().filter(|path| !by_edges.contains(*path)).cloned().collect()
    }
}

pub const NOTIFICATIONS_FILE: &str = "config/notifications.yaml";
pub const NOTIFY_TAG_PREFIX: &str = "_iron.server.notify";
pub const NOTIFY_CHANNEL_TAGS: [&str; 4] = ["failing", "queued", "dropped", "undeliverable"];
pub const DELIVERY_ALARM: &str = "delivery";
pub const PING_URL_VARIABLE: &str = "IRON_PING_URL";

#[must_use]
pub fn channel_variable(channel: &str) -> Option<&'static str> {
    (channel == "telegram").then_some(crate::validate::TELEGRAM_TOKEN_VARIABLE)
}

#[must_use]
pub fn delivery_alarm_tag(channel: &str) -> String {
    format!("{NOTIFY_TAG_PREFIX}.{channel}.failing")
}

#[must_use]
pub fn notify_health_tags(n: &Notifications) -> Vec<String> {
    let channels: BTreeSet<&str> = n.recipients.values().map(|r| r.channel.as_str()).collect();
    let mut tags: Vec<String> =
        channels.iter().flat_map(|c| NOTIFY_CHANNEL_TAGS.iter().map(move |t| format!("{NOTIFY_TAG_PREFIX}.{c}.{t}"))).collect();
    tags.push(format!("{NOTIFY_TAG_PREFIX}.ping.failing"));
    tags
}

#[must_use]
pub fn policy_name(priority: u8) -> Option<&'static str> {
    POLICY_NAMES.get(usize::from(priority).checked_sub(1)?).copied()
}
