use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::time::Duration;

use iron_core::model::{Connection, Project, Source};
use iron_domain::alarm::AlarmDef;
use iron_domain::expr::Expr;
use iron_domain::poll::Limits;
use iron_domain::scaling::Scaling;
use iron_domain::sim::seed;
use iron_domain::source::host_segment;
use iron_domain::transport::area;
use iron_domain::{is_path_segment, TagType};
use iron_drivers::modbus::{ConnectionConfig, PointConfig};
use iron_drivers::sim::SimPoint;

use crate::config::EdgeConfig;

#[derive(Debug, Clone)]
pub struct TagSpec {
    pub path: String,
    pub ty: TagType,
    pub scaling: Option<Scaling>,
    pub range: Option<(f64, f64)>,
    pub deadband: f64,
    pub alarms: Vec<(String, AlarmDef)>,
    pub derived: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModbusPlan {
    pub host: String,
    pub port: u16,
    pub config: ConnectionConfig,
    pub points: Vec<PointConfig>,
    pub tags: Vec<usize>,
}

#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub edge: String,
    pub tags: Vec<TagSpec>,
    pub index: HashMap<String, usize>,
    pub modbus: Vec<ModbusPlan>,
    pub sim: Vec<SimPoint>,
    pub sim_tags: Vec<usize>,
    pub derived: Vec<usize>,
    pub server_derived: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    EdgeId { edge: String },
    UnsupportedSource { tag: String, source: String },
    ZeroScanRate { tag: String },
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlanError::EdgeId { edge } => write!(
                f,
                "edge id '{edge}' is not a path segment; use a lowercase letter followed by lowercase letters, digits, or '_', such as edge_01"
            ),
            PlanError::UnsupportedSource { tag, source } => {
                write!(f, "{tag}: no driver for source '{source}' yet; the edge acquires modbus:// and sim:// sources")
            }
            PlanError::ZeroScanRate { tag } => write!(f, "{tag}: scan_rate must be at least 1ms"),
        }
    }
}

impl std::error::Error for PlanError {}

fn spec(path: &str, tag: &iron_core::model::Tag) -> TagSpec {
    TagSpec {
        path: path.to_string(),
        ty: tag.ty,
        scaling: tag.scaling,
        range: tag.range,
        deadband: tag.deadband,
        alarms: tag.alarms.clone(),
        derived: tag.derived.clone(),
    }
}

fn connection_config(alias: &str, c: &Connection) -> ConnectionConfig {
    ConnectionConfig {
        alias: alias.to_string(),
        unit: c.unit,
        order: c.order,
        timeout: Duration::from_millis(u64::try_from(c.timeout_ms).unwrap_or(0)),
        retries: c.retries,
        limits: Limits { max_block: c.max_block, max_gap: c.max_gap },
    }
}

impl Plan {
    pub fn new(project: &Project, config: &EdgeConfig) -> Result<Plan, Vec<PlanError>> {
        let mut errors = Vec::new();
        if !is_path_segment(&config.edge) {
            errors.push(PlanError::EdgeId { edge: config.edge.clone() });
        }
        let owned = |path: &str| config.areas.iter().any(|a| a == area(path));
        let mut plan = Plan { edge: config.edge.clone(), ..Plan::default() };
        let mut modbus: BTreeMap<String, ModbusPlan> = BTreeMap::new();
        for (path, tag) in project.tags.iter().filter(|(p, _)| owned(p)) {
            let Some(source) = &tag.source else { continue };
            let scan_rate = Duration::from_millis(u64::try_from(tag.scan_rate_ms).unwrap_or(0));
            if scan_rate.is_zero() {
                errors.push(PlanError::ZeroScanRate { tag: path.clone() });
                continue;
            }
            let index = plan.tags.len();
            match source {
                Source::Modbus(m) => {
                    let (alias, connection) = match project.connections.get(&m.host) {
                        Some(c) => (m.host.clone(), c.clone()),
                        None => (host_segment(&m.host), Connection::literal(&m.host)),
                    };
                    let entry = modbus.entry(alias.clone()).or_insert_with(|| ModbusPlan {
                        host: connection.host.clone(),
                        port: connection.port,
                        config: connection_config(&alias, &connection),
                        points: Vec::new(),
                        tags: Vec::new(),
                    });
                    entry.points.push(PointConfig {
                        table: m.table,
                        address: m.address,
                        bit: m.bit,
                        ty: tag.ty,
                        order: m.order,
                        scan_rate,
                    });
                    entry.tags.push(index);
                }
                Source::Sim(generator) => {
                    plan.sim.push(SimPoint { generator: generator.clone(), ty: tag.ty, scan_rate, seed: seed(path) });
                    plan.sim_tags.push(index);
                }
                Source::Unsupported(uri) => {
                    errors.push(PlanError::UnsupportedSource { tag: path.clone(), source: uri.clone() });
                    continue;
                }
            }
            plan.index.insert(path.clone(), index);
            plan.tags.push(spec(path, tag));
        }
        plan.modbus = modbus.into_values().collect();
        for path in &project.derived_order {
            let Some(tag) = project.tags.get(path) else { continue };
            let Some(expr) = &tag.derived else { continue };
            let local = owned(path) && expr.refs().iter().all(|r| plan.index.contains_key(*r));
            if !local {
                plan.server_derived.push(path.clone());
                continue;
            }
            let index = plan.tags.len();
            plan.index.insert(path.clone(), index);
            plan.tags.push(spec(path, tag));
            plan.derived.push(index);
        }
        if errors.is_empty() {
            Ok(plan)
        } else {
            Err(errors)
        }
    }

    #[must_use]
    pub fn inputs(&self, derived: usize) -> Vec<usize> {
        self.tags[derived].derived.as_ref().map_or_else(Vec::new, |e| e.refs().iter().filter_map(|r| self.index.get(*r).copied()).collect())
    }
}
