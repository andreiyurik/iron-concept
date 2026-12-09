use iron_domain::time::{Millis, Timestamp};
use std::sync::atomic::{AtomicI64, AtomicU8, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;

    fn trusted(&self) -> Option<bool> {
        None
    }
}

#[derive(Debug, Default)]
pub struct Trust(AtomicU8);

impl Trust {
    const UNKNOWN: u8 = 0;
    const UNTRUSTED: u8 = 1;
    const TRUSTED: u8 = 2;

    pub fn set(&self, trusted: Option<bool>) {
        let code = match trusted {
            None => Trust::UNKNOWN,
            Some(false) => Trust::UNTRUSTED,
            Some(true) => Trust::TRUSTED,
        };
        self.0.store(code, Ordering::SeqCst);
    }

    #[must_use]
    pub fn get(&self) -> Option<bool> {
        match self.0.load(Ordering::SeqCst) {
            Trust::UNTRUSTED => Some(false),
            Trust::TRUSTED => Some(true),
            _ => None,
        }
    }
}

#[derive(Debug, Default)]
pub struct CheckedClock {
    pub trust: Trust,
}

impl Clock for CheckedClock {
    fn now(&self) -> Timestamp {
        SystemClock.now()
    }

    fn trusted(&self) -> Option<bool> {
        self.trust.get()
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(Timestamp::EPOCH, Timestamp::from_system)
    }
}

#[derive(Debug, Default)]
pub struct ManualClock(AtomicI64);

impl ManualClock {
    #[must_use]
    pub fn new(start: Timestamp) -> ManualClock {
        ManualClock(AtomicI64::new(start.epoch_ms()))
    }

    pub fn set(&self, at: Timestamp) {
        self.0.store(at.epoch_ms(), Ordering::SeqCst);
    }

    pub fn advance(&self, by: Millis) {
        self.0.fetch_add(by.as_ms(), Ordering::SeqCst);
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Timestamp {
        Timestamp::from_epoch_ms(self.0.load(Ordering::SeqCst))
    }
}
