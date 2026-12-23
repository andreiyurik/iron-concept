use std::path::{Path, PathBuf};

use iron_domain::transport::{DataMessage, GapMarker};
use iron_historian::SqliteHistorian;
use iron_server::{HistorianStore, Store, StoreError};

pub const RESERVE_CAP: u64 = 1 << 30;
pub const RESERVE_SHARE_DIVISOR: u64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Disk {
    pub available: u64,
    pub total: u64,
}

#[must_use]
pub fn reserve(total: u64) -> u64 {
    (total / RESERVE_SHARE_DIVISOR).min(RESERVE_CAP)
}

#[cfg(target_os = "linux")]
#[must_use]
pub fn data_disk(dir: &Path) -> Option<Disk> {
    let stat = nix::sys::statvfs::statvfs(dir).ok()?;
    let fragment = stat.fragment_size() as u64;
    Some(Disk {
        available: (stat.blocks_available() as u64).saturating_mul(fragment),
        total: (stat.blocks() as u64).saturating_mul(fragment),
    })
}

#[cfg(not(target_os = "linux"))]
#[must_use]
pub fn data_disk(_: &Path) -> Option<Disk> {
    None
}

pub struct ReservedHistorian {
    historian: HistorianStore<SqliteHistorian>,
    dir: PathBuf,
    disk: fn(&Path) -> Option<Disk>,
}

impl ReservedHistorian {
    #[must_use]
    pub fn new(historian: SqliteHistorian, dir: &Path, disk: fn(&Path) -> Option<Disk>) -> ReservedHistorian {
        ReservedHistorian { historian: HistorianStore(historian), dir: dir.to_path_buf(), disk }
    }

    fn short_of_room(&self) -> Option<String> {
        let disk = (self.disk)(&self.dir)?;
        let reusable = self.historian.0.reusable_bytes().unwrap_or(0);
        let room = disk.available.saturating_add(reusable);
        let reserve = reserve(disk.total);
        (room < reserve).then(|| format!("room {room} bytes is below the reserve of {reserve} bytes"))
    }
}

impl Store for ReservedHistorian {
    fn write(&mut self, messages: &[DataMessage]) -> Result<(), StoreError> {
        match self.short_of_room() {
            Some(short) => Err(StoreError::Full(short)),
            None => self.historian.write(messages),
        }
    }

    fn open_gaps(&self) -> Result<Vec<GapMarker>, StoreError> {
        self.historian.open_gaps()
    }

    fn store_open_gaps(&mut self, gaps: &[GapMarker]) -> Result<(), StoreError> {
        self.historian.store_open_gaps(gaps)
    }
}
