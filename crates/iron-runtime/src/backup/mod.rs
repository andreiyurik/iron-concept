mod archive;
mod places;
mod restore;
mod save;
mod trust;

use std::fmt;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use iron_auth::AUTH_FILE;
use iron_config::visible::one_line;
use iron_domain::time::Timestamp;
use iron_sqlite::Migration;

pub use restore::{restore, Buffer, Restored};
pub use save::{save, Saved};

use crate::commands::COMMAND_JOURNAL_FILE;
use crate::{Error, BUFFER_FILE, HISTORIAN_FILE, JOURNAL_FILE, NOTIFY_FILE};

struct KnownStore {
    file: &'static str,
    holds: &'static str,
    migrations: &'static [Migration],
    always_there: bool,
}

const KNOWN: [KnownStore; 6] = [
    KnownStore {
        file: BUFFER_FILE,
        holds: "values on their way to the history",
        migrations: iron_edge::store::MIGRATIONS,
        always_there: false,
    },
    KnownStore {
        file: COMMAND_JOURNAL_FILE,
        holds: "the command journal",
        migrations: iron_command::journal::MIGRATIONS,
        always_there: true,
    },
    KnownStore { file: HISTORIAN_FILE, holds: "the history", migrations: iron_historian::MIGRATIONS, always_there: true },
    KnownStore { file: JOURNAL_FILE, holds: "the alarms", migrations: iron_server::MIGRATIONS, always_there: true },
    KnownStore { file: NOTIFY_FILE, holds: "the queue of phone messages", migrations: iron_notify::store::MIGRATIONS, always_there: false },
    KnownStore { file: AUTH_FILE, holds: "users and tokens", migrations: iron_auth::MIGRATIONS, always_there: true },
];

const CERTIFICATE_FOLDERS: [&str; 2] = ["tls", "opcua"];

fn is_a_certificate(name: &str) -> bool {
    name.split_once('/').is_some_and(|(folder, file)| {
        CERTIFICATE_FOLDERS.contains(&folder) && !file.contains(['/', '\n', '\0']) && !matches!(file, "" | "." | "..")
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Failure(String);

impl Failure {
    fn new(message: String) -> Failure {
        Failure(one_line(&message))
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<Failure> for Error {
    fn from(failure: Failure) -> Error {
        Error::Refused(failure.0)
    }
}

trait While<T> {
    fn while_(self, doing: impl FnOnce() -> String) -> Result<T, Failure>;
}

impl<T> While<T> for io::Result<T> {
    fn while_(self, doing: impl FnOnce() -> String) -> Result<T, Failure> {
        self.map_err(|e| Failure::new(format!("{}: {}", doing(), reason(&e))))
    }
}

impl<T> While<T> for Result<T, iron_sqlite::Error> {
    fn while_(self, doing: impl FnOnce() -> String) -> Result<T, Failure> {
        self.map_err(|e| match e {
            iron_sqlite::Error::Full(_) => Failure::new(format!("{}: {DISK_FULL}", doing())),
            e => Failure::new(format!("{}: {e}", doing())),
        })
    }
}

const DISK_FULL: &str = "the disk is full. Free some space, or use another disk, and try again";

fn reason(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::StorageFull => DISK_FULL.to_string(),
        io::ErrorKind::PermissionDenied if trust::started_by_root() => "its owner may not do that".to_string(),
        io::ErrorKind::PermissionDenied => "you may not do that as this user; put sudo in front of the command".to_string(),
        io::ErrorKind::FileTooLarge => {
            "this disk cannot hold a file this large (a FAT32 USB stick stops at 4 GB); use a disk formatted as exFAT or ext4".to_string()
        }
        io::ErrorKind::ReadOnlyFilesystem => "this disk is read-only".to_string(),
        _ => e.to_string(),
    }
}

fn plain(path: &Path) -> String {
    let text = one_line(&path.display().to_string());
    let simple = |c: char| c.is_alphanumeric() || "/._-+:,@%=".contains(c);
    if !text.is_empty() && text.chars().all(simple) {
        text
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

fn size(bytes: u64) -> String {
    let steps = [(1_000_000_000, "GB"), (1_000_000, "MB"), (1_000, "kB")];
    steps
        .iter()
        .find(|(step, _)| bytes >= *step)
        .map_or_else(|| format!("{bytes} bytes"), |(step, unit)| format!("{:.1} {unit}", bytes as f64 / *step as f64))
}

fn now() -> Timestamp {
    Timestamp::from_system(SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default())
}

fn suffixed(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn sync_directory(dir: &Path) -> io::Result<()> {
    match File::open(dir)?.sync_all() {
        Err(e) if matches!(e.kind(), io::ErrorKind::InvalidInput | io::ErrorKind::Unsupported) => Ok(()),
        synced => synced,
    }
}

fn make_private_directory(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().mode(crate::OWNER_ONLY_DIRECTORY).create(dir)
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn rename_with(from: &Path, to: &Path, exchange: bool) -> io::Result<()> {
    use nix::fcntl::{renameat2, RenameFlags, AT_FDCWD};
    let flags = if exchange { RenameFlags::RENAME_EXCHANGE } else { RenameFlags::RENAME_NOREPLACE };
    renameat2(AT_FDCWD, from, AT_FDCWD, to, flags).map_err(io::Error::from)
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn rename_with(_: &Path, _: &Path, _: bool) -> io::Result<()> {
    Err(io::Error::from(io::ErrorKind::InvalidInput))
}

fn swap(one: &Path, other: &Path) -> io::Result<()> {
    rename_with(one, other, true)
}

fn rename_to_a_free_name(from: &Path, to: &Path) -> io::Result<()> {
    match rename_with(from, to, false) {
        Err(e) if e.kind() == io::ErrorKind::InvalidInput => {
            if fs::symlink_metadata(to).is_ok() {
                return Err(io::Error::from(io::ErrorKind::AlreadyExists));
            }
            fs::rename(from, to)
        }
        renamed => renamed,
    }
}

fn room_for(bytes: u64, at: &Path, beside_a_running_history: bool) -> Result<(), Failure> {
    let Some(disk) = crate::disk::data_disk(at) else { return Ok(()) };
    let kept_free = if beside_a_running_history { crate::disk::reserve(disk.total) } else { 0 };
    let bytes = bytes.saturating_add(kept_free);
    match disk.available < bytes {
        true => Err(Failure::new(format!(
            "not enough room in {}: this needs {} free and there is {}. Free some space, or use another disk",
            plain(at),
            size(bytes),
            size(disk.available)
        ))),
        false => Ok(()),
    }
}
