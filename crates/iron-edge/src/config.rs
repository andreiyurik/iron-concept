use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use iron_domain::alarm::{AlarmKey, Detector};
use iron_domain::path::{AreaName, EdgeId};
use iron_domain::time::Millis;
use iron_domain::transport::DEFAULT_HEARTBEAT_INTERVAL;

pub use iron_domain::publish::DEFAULT_PUBLISH_HEARTBEAT;
pub const SYSTEM_PERIOD: Millis = Millis::from_secs(1);
pub const DEFAULT_BUFFER_CAPACITY: usize = 100_000;
pub const DEFAULT_BUFFER_SYNC: Millis = Millis::from_secs(1);
pub const SYNC_PERIODS_UNTIL_BEHIND: i64 = 3;
pub const LONGEST_ARRIVAL: Millis = Millis::from_secs(1);
pub const ARRIVAL_AFTER_STOP: std::time::Duration = std::time::Duration::from_millis(100);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdgeConfig {
    pub edge: EdgeId,
    pub areas: Vec<AreaName>,
    pub config_hash: String,
    pub publish_heartbeat: Millis,
    pub session_heartbeat: Millis,
    pub buffer_capacity: usize,
    pub buffer_path: Option<PathBuf>,
    pub buffer_sync: Millis,
    pub reconnect_initial: Duration,
    pub reconnect_cap: Duration,
    pub event_capacity: usize,
    pub journaled_alarms: BTreeMap<AlarmKey, Detector>,
}

impl EdgeConfig {
    #[must_use]
    pub fn new(edge: &EdgeId, areas: Vec<AreaName>, config_hash: &str) -> EdgeConfig {
        EdgeConfig {
            edge: edge.clone(),
            areas,
            config_hash: config_hash.to_string(),
            publish_heartbeat: DEFAULT_PUBLISH_HEARTBEAT,
            session_heartbeat: DEFAULT_HEARTBEAT_INTERVAL,
            buffer_capacity: DEFAULT_BUFFER_CAPACITY,
            buffer_path: None,
            buffer_sync: DEFAULT_BUFFER_SYNC,
            reconnect_initial: iron_drivers::backoff::INITIAL,
            reconnect_cap: iron_drivers::backoff::CAP,
            event_capacity: 1024,
            journaled_alarms: BTreeMap::new(),
        }
    }
}
