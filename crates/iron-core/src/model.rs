use iron_domain::alarm::AlarmDef;
use iron_domain::expr::Expr;
use iron_domain::TagType;
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct Tag {
    pub ty: TagType,
    pub derived: Option<Expr>,
    pub alarms: Vec<(String, AlarmDef)>,
}

#[derive(Debug, Clone, Default)]
pub struct Project {
    pub tags: BTreeMap<String, Tag>,
    pub derived_order: Vec<String>,
}
