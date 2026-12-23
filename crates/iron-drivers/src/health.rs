use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use iron_domain::path::{Alias, EdgeId, Leaf, TagPath};
use iron_domain::{TagType, Value};

const CONNECTIONS: Leaf = Leaf::new("connections");
const ONLINE: Leaf = Leaf::new("online");
const OVERRUNS: Leaf = Leaf::new("overruns");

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
    pub path: TagPath,
    pub ty: TagType,
    pub value: Value,
}

fn connection_tag(edge: &EdgeId, alias: &Alias) -> TagPath {
    TagPath::system(edge).leaf(CONNECTIONS).segment(alias)
}

#[must_use]
pub fn online_tag(edge: &EdgeId, alias: &Alias) -> TagPath {
    connection_tag(edge, alias).leaf(ONLINE)
}

#[must_use]
pub fn system_tags(edge: &EdgeId, alias: &Alias, health: &Health) -> [SystemTag; 2] {
    let connection = connection_tag(edge, alias);
    [
        SystemTag { path: connection.leaf(ONLINE), ty: TagType::Bool, value: Value::Bool(health.online()) },
        SystemTag { path: connection.leaf(OVERRUNS), ty: TagType::Uint32, value: Value::Number(f64::from(health.overruns())) },
    ]
}
