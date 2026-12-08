use iron_domain::alarm::AlarmDef;
use iron_domain::decode::ByteOrder;
use iron_domain::expr::Expr;
use iron_domain::history::{in_force_for, InForce, Retention};
use iron_domain::scaling::Scaling;
use iron_domain::sim::Generator;
use iron_domain::source::ModbusSource;
use iron_domain::TagType;
use std::collections::BTreeMap;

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
    pub source: Option<Source>,
    pub derived: Option<Expr>,
    pub scan_rate_ms: i64,
    pub deadband: f64,
    pub range: Option<(f64, f64)>,
    pub scaling: Option<Scaling>,
    pub alarms: Vec<(String, AlarmDef)>,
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

#[derive(Debug, Clone, Default)]
pub struct Project {
    pub tags: BTreeMap<String, Tag>,
    pub derived_order: Vec<String>,
    pub connections: BTreeMap<String, Connection>,
    pub historian: Retention,
}

impl Project {
    #[must_use]
    pub fn in_force(&self, heartbeat_ms: i64) -> InForce {
        InForce {
            default_ms: in_force_for(heartbeat_ms, 0),
            tags: self.tags.iter().map(|(path, tag)| (path.clone(), in_force_for(heartbeat_ms, tag.scan_rate_ms))).collect(),
        }
    }
}
