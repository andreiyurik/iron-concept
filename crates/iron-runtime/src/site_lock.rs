use std::fs::{File, TryLockError};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use iron_sqlite::owner_only_file;

use crate::Error;

pub const SITE_LOCK_FILE: &str = "site.lock";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastRun {
    pub site: String,
    pub config_hash: String,
    pub buffer: PathBuf,
}

impl LastRun {
    #[must_use]
    pub fn read(dir: &Path) -> Option<LastRun> {
        let mut text = String::new();
        File::open(dir.join(SITE_LOCK_FILE)).ok()?.take(1 << 16).read_to_string(&mut text).ok()?;
        let found: Value = serde_json::from_str(&text).ok()?;
        let field = |name: &str| found[name].as_str().map(str::to_string);
        Some(LastRun { site: field("site")?, config_hash: field("config_hash")?, buffer: PathBuf::from(field("buffer")?) })
    }

    #[must_use]
    pub fn new(site: &str, config_hash: &str, dir: &Path, buffer: &Path) -> LastRun {
        let folder = buffer.parent().map(|parent| if parent.as_os_str().is_empty() { Path::new(".") } else { parent });
        let inside =
            folder.and_then(|folder| folder.canonicalize().ok()).is_some_and(|folder| dir.canonicalize().is_ok_and(|dir| dir == folder));
        let buffer = match buffer.file_name() {
            Some(name) if inside => PathBuf::from(name),
            _ => std::path::absolute(buffer).unwrap_or_else(|_| buffer.to_path_buf()),
        };
        LastRun { site: site.to_string(), config_hash: config_hash.to_string(), buffer }
    }

    fn text(&self) -> String {
        json!({ "site": self.site, "config_hash": self.config_hash, "buffer": self.buffer.to_string_lossy() }).to_string()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Held {
    ByAnother,
    Unknown(String),
}

pub struct SiteLock {
    file: File,
}

impl SiteLock {
    pub fn take(dir: &Path) -> Result<SiteLock, Held> {
        let unknown = |e: &std::io::Error| Held::Unknown(e.to_string());
        let file = owner_only_file().create(true).truncate(false).read(true).open(dir.join(SITE_LOCK_FILE)).map_err(|e| unknown(&e))?;
        match file.try_lock() {
            Ok(()) => Ok(SiteLock { file }),
            Err(TryLockError::WouldBlock) => Err(Held::ByAnother),
            Err(TryLockError::Error(e)) => Err(unknown(&e)),
        }
    }

    pub fn record(&mut self, run: &LastRun) -> std::io::Result<()> {
        self.file.seek(SeekFrom::Start(0))?;
        self.file.set_len(0)?;
        self.file.write_all(run.text().as_bytes())?;
        self.file.sync_all()
    }
}

pub fn occupy(dir: &Path, run: &LastRun) -> Result<Option<SiteLock>, Error> {
    let shown = dir.display();
    match SiteLock::take(dir) {
        Ok(mut lock) => match lock.record(run) {
            Err(e) if e.kind() != ErrorKind::StorageFull => Err(Error::Refused(format!("cannot write {shown}/{SITE_LOCK_FILE}: {e}"))),
            _ => Ok(Some(lock)),
        },
        Err(Held::ByAnother) => Err(Error::Refused(format!(
            "another IRON is using the data directory {shown}: a running site, or a restore in progress. Stop it first, or give this one its own directory with --data-dir"
        ))),
        Err(Held::Unknown(why)) => {
            log::warn!("the data directory cannot be locked, so a second IRON on it would go unnoticed error={}", iron_domain::report::quoted(&why));
            Ok(None)
        }
    }
}
