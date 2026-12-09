use iron_domain::alarm::AlarmDef;
use iron_domain::decode::ByteOrder;
use iron_domain::expr::Expr;
use iron_domain::history::{in_force_for, InForce, Retention};
use iron_domain::scaling::Scaling;
use iron_domain::sim::Generator;
use iron_domain::source::ModbusSource;
use iron_domain::transport::area;
use iron_domain::TagType;
use std::collections::{BTreeMap, BTreeSet};

pub const DEFAULT_SCAN_RATE_MS: i64 = 1_000;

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
    pub source: Option<Source>,
    pub simulate: Option<Generator>,
    pub derived: Option<Expr>,
    pub scan_rate_ms: i64,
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
            port: 502,
            unit: 1,
            order: ByteOrder::Abcd,
            timeout_ms: 1_000,
            retries: 1,
            max_block: iron_domain::poll::MAX_REGISTERS,
            max_gap: 0,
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
}

impl Project {
    #[must_use]
    pub fn in_force(&self, heartbeat_ms: i64) -> InForce {
        InForce {
            default_ms: in_force_for(heartbeat_ms, 0),
            tags: self.tags.iter().map(|(path, tag)| (path.clone(), in_force_for(heartbeat_ms, tag.scan_rate_ms))).collect(),
        }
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
