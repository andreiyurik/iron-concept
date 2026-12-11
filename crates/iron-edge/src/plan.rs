use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::time::Duration;

use iron_config::model::{Connection, Project, Source};
use iron_domain::alarm::NamedAlarm;
use iron_domain::expr::Expr;
use iron_domain::path::{Alias, EdgeId, TagPath};
use iron_domain::poll::Limits;
use iron_domain::scaling::Scaling;
use iron_domain::sim::seed;
use iron_domain::TagType;
use iron_drivers::modbus::{ConnectionConfig, PointConfig};
use iron_drivers::sim::SimPoint;

use crate::config::EdgeConfig;

#[derive(Debug, Clone)]
pub struct TagSpec {
    pub path: TagPath,
    pub ty: TagType,
    pub scaling: Option<Scaling>,
    pub range: Option<(f64, f64)>,
    pub deadband: f64,
    pub alarms: Vec<NamedAlarm>,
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

#[derive(Debug, Clone)]
pub struct Plan {
    pub edge: EdgeId,
    pub tags: Vec<TagSpec>,
    pub index: HashMap<TagPath, usize>,
    pub modbus: Vec<ModbusPlan>,
    pub sim: Vec<SimPoint>,
    pub sim_tags: Vec<usize>,
    pub derived: Vec<usize>,
    pub server_derived: Vec<TagPath>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    UnsupportedSource { tag: TagPath, source: String },
    ZeroScanRate { tag: TagPath },
    ProcessCycle { tag: TagPath },
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlanError::UnsupportedSource { tag, source } => {
                write!(f, "{tag}: no driver for source '{source}' yet; the edge acquires modbus:// and sim:// sources")
            }
            PlanError::ZeroScanRate { tag } => write!(f, "{tag}: scan_rate must be at least 1ms"),
            PlanError::ProcessCycle { tag } => write!(f, "{tag}: process generators read each other in a cycle"),
        }
    }
}

impl std::error::Error for PlanError {}

fn spec(path: &TagPath, tag: &iron_config::model::Tag) -> TagSpec {
    TagSpec {
        path: path.clone(),
        ty: tag.ty,
        scaling: tag.scaling,
        range: tag.range,
        deadband: tag.deadband,
        alarms: tag.alarms.clone(),
        derived: tag.derived.clone(),
    }
}

fn connection_config(alias: &Alias, c: &Connection) -> ConnectionConfig {
    ConnectionConfig {
        alias: alias.clone(),
        unit: c.unit,
        order: c.order,
        timeout: c.timeout.to_duration(),
        retries: c.retries,
        limits: Limits { max_block: c.max_block, max_gap: c.max_gap },
    }
}

impl Plan {
    pub fn new(project: &Project, config: &EdgeConfig) -> Result<Plan, Vec<PlanError>> {
        let mut errors = Vec::new();
        let mut plan = Plan {
            edge: config.edge.clone(),
            tags: Vec::new(),
            index: HashMap::new(),
            modbus: Vec::new(),
            sim: Vec::new(),
            sim_tags: Vec::new(),
            derived: Vec::new(),
            server_derived: Vec::new(),
        };
        let mut modbus: BTreeMap<Alias, ModbusPlan> = BTreeMap::new();
        for (path, tag) in project.tags.iter().filter(|(p, _)| p.in_any(&config.areas)) {
            let (Some(source), Some(scan_rate)) = (&tag.source, tag.scan_rate) else { continue };
            let scan_rate: Duration = scan_rate.to_duration();
            if scan_rate.is_zero() {
                errors.push(PlanError::ZeroScanRate { tag: path.clone() });
                continue;
            }
            let index = plan.tags.len();
            match source {
                Source::Modbus(m) => {
                    let (alias, connection) = match project.connections.get_key_value(m.host.as_str()) {
                        Some((alias, c)) => (alias.clone(), c.clone()),
                        None => (Alias::of_host(&m.host), Connection::literal(&m.host)),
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
                    plan.sim.push(SimPoint {
                        generator: generator.clone(),
                        ty: tag.ty,
                        scan_rate,
                        seed: seed(path.as_str()),
                        path: path.to_string(),
                        rank: 0,
                    });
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
        if let Err(cyclic) = iron_drivers::sim::rank(&mut plan.sim) {
            errors.extend(cyclic.into_iter().map(|point| PlanError::ProcessCycle { tag: plan.tags[plan.sim_tags[point]].path.clone() }));
        }
        let local = project.derived_evaluated_by(&config.areas);
        for path in &project.derived_order {
            let Some(tag) = project.tags.get(path) else { continue };
            if !local.contains(path) {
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
