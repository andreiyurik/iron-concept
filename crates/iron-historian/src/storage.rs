use iron_domain::history::{Bucket, Item, Width};
use iron_domain::transport::{AlarmEvent, DataMessage};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    NewerSchema { found: i64, known: i64 },
    NotDurable { setting: &'static str, found: String },
    Database(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NewerSchema { found, known } => write!(
                f,
                "the historian database has schema version {found}, newer than version {known} that this binary knows; upgrade the binary"
            ),
            Error::NotDurable { setting, found } => {
                write!(f, "the historian database refused a durability setting: {setting} is {found}")
            }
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Maintained {
    pub buckets_computed: usize,
    pub samples_deleted: usize,
    pub gaps_deleted: usize,
    pub buckets_deleted: usize,
    pub alarm_events_deleted: usize,
}

pub trait Storage {
    fn write(&mut self, batch: &[DataMessage]) -> Result<Written, Error>;
    fn raw(&self, tag: &str, from: i64, to: i64) -> Result<Vec<Item>, Error>;
    fn rollups(&self, tag: &str, width: Width, from: i64, to: i64) -> Result<Vec<Bucket>, Error>;
    fn alarm_events(&self, from: i64, to: i64) -> Result<Vec<AlarmEvent>, Error>;
    fn maintain(&mut self, now: i64) -> Result<Maintained, Error>;
}
