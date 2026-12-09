#![allow(dead_code)]

use iron_config::yaml::Node;
use iron_core::{Files, Report, Severity};
use std::collections::BTreeSet;

pub type Refusals = BTreeSet<(String, String)>;

pub fn files(n: Option<&Node>) -> Files {
    n.and_then(Node::entries).unwrap_or_default().iter().map(|e| (e.key.clone(), e.value.as_str().unwrap().to_string())).collect()
}

pub fn refusals(report: &Report) -> Refusals {
    report
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| (d.location.path.clone(), d.requirement.unwrap_or("-").to_string()))
        .collect()
}

pub fn expected_refusals(want: &Node) -> Refusals {
    want.items()
        .unwrap()
        .iter()
        .map(|d| {
            let field = |k: &str| d.get(k).and_then(Node::as_str).unwrap_or("-").to_string();
            (field("path"), field("requirement"))
        })
        .collect()
}
