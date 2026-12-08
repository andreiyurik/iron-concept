use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use iron_domain::{TagType, Value};

#[derive(Debug, Default)]
pub struct Health {
    online: AtomicBool,
    overruns: AtomicU32,
    restarts: AtomicU32,
}

impl Health {
    #[must_use]
    pub fn online(&self) -> bool {
        self.online.load(Ordering::SeqCst)
    }

    #[must_use]
    pub fn overruns(&self) -> u32 {
        self.overruns.load(Ordering::SeqCst)
    }

    #[must_use]
    pub fn restarts(&self) -> u32 {
        self.restarts.load(Ordering::SeqCst)
    }

    pub(crate) fn answered(&self) {
        self.online.store(true, Ordering::SeqCst);
    }

    pub(crate) fn went_down(&self) -> bool {
        self.online.swap(false, Ordering::SeqCst)
    }

    pub(crate) fn overran(&self, skipped: u32) {
        let _ = self.overruns.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| Some(n.saturating_add(skipped)));
    }

    pub(crate) fn restarted(&self) {
        let _ = self.restarts.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| Some(n.saturating_add(1)));
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SystemTag {
    pub path: String,
    pub ty: TagType,
    pub value: Value,
}

#[must_use]
pub fn system_tags(edge: &str, alias: &str, health: &Health) -> [SystemTag; 2] {
    let path = |leaf: &str| format!("_iron.{edge}.connections.{alias}.{leaf}");
    [
        SystemTag { path: path("online"), ty: TagType::Bool, value: Value::Bool(health.online()) },
        SystemTag { path: path("overruns"), ty: TagType::Uint32, value: Value::Number(f64::from(health.overruns())) },
    ]
}
