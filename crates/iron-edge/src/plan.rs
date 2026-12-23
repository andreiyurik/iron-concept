use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::time::Duration;

use iron_config::model::{Connection, Project, Source};
use iron_config::protocol::Protocol;
use iron_domain::alarm::NamedAlarm;
use iron_domain::expr::Expr;
use iron_domain::path::{Alias, EdgeId, TagPath};
use iron_domain::scaling::Scaling;
use iron_domain::sim::seed;
use iron_domain::TagType;
use iron_drivers::sim::SimPoint;
use iron_drivers::{Driver, Point, Site};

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
    pub invented: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConnectionPlan {
    pub alias: Alias,
    pub connection: Connection,
    pub points: Vec<Point>,
    pub tags: Vec<usize>,
}

impl ConnectionPlan {
    #[must_use]
    pub fn open(&self, site: &Site) -> Box<dyn Driver> {
        iron_drivers::open(&self.alias, &self.connection, &self.points, site)
    }
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub edge: EdgeId,
    pub tags: Vec<TagSpec>,
    pub index: HashMap<TagPath, usize>,
    pub connections: Vec<ConnectionPlan>,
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
                write!(f, "{tag}: no driver for source '{source}' yet; the edge acquires {}, sim:// sources", Protocol::schemes())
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
        invented: false,
    }
}

impl Plan {
    pub fn new(project: &Project, config: &EdgeConfig) -> Result<Plan, Vec<PlanError>> {
        let mut errors = Vec::new();
        let mut plan = Plan {
            edge: config.edge.clone(),
            tags: Vec::new(),
            index: HashMap::new(),
            connections: Vec::new(),
            sim: Vec::new(),
            sim_tags: Vec::new(),
            derived: Vec::new(),
            server_derived: Vec::new(),
        };
        let mut connections: BTreeMap<Alias, ConnectionPlan> = BTreeMap::new();
        for (path, tag) in project.tags.iter().filter(|(p, _)| p.in_any(&config.areas)) {
            let (Some(source), Some(scan_rate)) = (&tag.source, tag.scan_rate) else { continue };
            let scan_rate: Duration = scan_rate.to_duration();
            if scan_rate.is_zero() {
                errors.push(PlanError::ZeroScanRate { tag: path.clone() });
                continue;
            }
            let index = plan.tags.len();
            match source {
                Source::Device(address) => {
                    let (alias, connection) = project.connection_of(address);
                    let entry = connections.entry(alias.clone()).or_insert_with(|| ConnectionPlan {
                        alias,
                        connection,
                        points: Vec::new(),
                        tags: Vec::new(),
                    });
                    entry.points.push(Point { address: address.clone(), ty: tag.ty, scan_rate });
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
        plan.connections = connections.into_values().collect();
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
    pub fn acquired_behind(&self, tag: usize) -> Vec<usize> {
        let (mut waiting, mut acquired) = (vec![tag], BTreeSet::new());
        while let Some(tag) = waiting.pop() {
            if self.tags[tag].derived.is_some() {
                waiting.extend(self.inputs(tag));
            } else {
                acquired.insert(tag);
            }
        }
        acquired.into_iter().collect()
    }

    #[must_use]
    pub fn inputs(&self, derived: usize) -> Vec<usize> {
        self.tags[derived].derived.as_ref().map_or_else(Vec::new, |e| e.refs().iter().filter_map(|r| self.index.get(*r).copied()).collect())
    }
}
