use iron_domain::history::{Bucket, Item, Width};
use iron_domain::path::TagPath;
use iron_domain::time::Timestamp;
use iron_domain::transport::{AlarmEvent, DataMessage, GapMarker};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Open(iron_sqlite::Error),
    Busy(String),
    Full(String),
    Database(String),
}

impl Error {
    #[must_use]
    pub fn retryable(&self) -> bool {
        matches!(self, Error::Busy(_))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Open(e) => write!(f, "the historian database: {e}"),
            Error::Busy(message) => write!(f, "the historian database is busy: {message}"),
            Error::Full(message) => write!(f, "the historian's disk is full: {message}"),
            Error::Database(message) => write!(f, "historian database error: {message}"),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Written {
    pub accepted: usize,
    pub stored: usize,
    pub duplicates: usize,
    pub discarded: usize,
}

impl Written {
    pub fn add(&mut self, other: Written) {
        self.accepted += other.accepted;
        self.stored += other.stored;
        self.duplicates += other.duplicates;
        self.discarded += other.discarded;
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Maintained {
    pub buckets_computed: usize,
    pub rollups_pending: bool,
    pub samples_deleted: usize,
    pub gaps_deleted: usize,
    pub buckets_deleted: usize,
    pub alarm_events_deleted: usize,
}

pub trait Storage {
    fn write(&mut self, batch: &[DataMessage]) -> Result<Written, Error>;
    fn raw(&self, tag: &TagPath, from: Timestamp, to: Timestamp) -> Result<Vec<Item>, Error>;
    fn rollups(&self, tag: &TagPath, width: Width, from: Timestamp, to: Timestamp) -> Result<Vec<Bucket>, Error>;
    fn alarm_events(&self, from: Timestamp, to: Timestamp) -> Result<Vec<AlarmEvent>, Error>;
    fn open_gaps(&self) -> Result<Vec<GapMarker>, Error>;
    fn maintain(&mut self, now: Timestamp) -> Result<Maintained, Error>;
}
