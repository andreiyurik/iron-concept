use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Duration;

use iron_domain::transport::DEFAULT_HEARTBEAT_INTERVAL_MS;

pub use iron_domain::publish::DEFAULT_PUBLISH_HEARTBEAT_MS;
pub const SYSTEM_PERIOD_MS: i64 = 1_000;
pub const DEFAULT_BUFFER_CAPACITY: usize = 100_000;
pub const DEFAULT_BUFFER_SYNC_MS: i64 = 1_000;
pub const SYNC_PERIODS_UNTIL_BEHIND: i64 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdgeConfig {
    pub edge: String,
    pub areas: Vec<String>,
    pub config_hash: String,
    pub publish_heartbeat_ms: i64,
    pub session_heartbeat_ms: i64,
    pub buffer_capacity: usize,
    pub buffer_path: Option<PathBuf>,
    pub buffer_sync_ms: i64,
    pub clock_suspect: bool,
    pub reconnect_initial: Duration,
    pub reconnect_cap: Duration,
    pub event_capacity: usize,
    pub standing_alarms: BTreeSet<(String, String)>,
}

impl EdgeConfig {
    #[must_use]
    pub fn new(edge: &str, areas: Vec<String>, config_hash: &str) -> EdgeConfig {
        EdgeConfig {
            edge: edge.to_string(),
            areas,
            config_hash: config_hash.to_string(),
            publish_heartbeat_ms: DEFAULT_PUBLISH_HEARTBEAT_MS,
            session_heartbeat_ms: DEFAULT_HEARTBEAT_INTERVAL_MS,
            buffer_capacity: DEFAULT_BUFFER_CAPACITY,
            buffer_path: None,
            buffer_sync_ms: DEFAULT_BUFFER_SYNC_MS,
            clock_suspect: false,
            reconnect_initial: iron_drivers::backoff::INITIAL,
            reconnect_cap: iron_drivers::backoff::CAP,
            event_capacity: 1024,
            standing_alarms: BTreeSet::new(),
        }
    }
}
