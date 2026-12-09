use std::fmt;
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, ErrorCode, TransactionBehavior};

pub const DEFAULT_BUSY_TIMEOUT: Duration = Duration::from_secs(5);
pub const OWNER_ONLY_FILE: u32 = 0o600;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Locking {
    Shared,
    Exclusive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Integrity {
    EveryPage,
    HeaderAndSchema,
    CheckedThisRun,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Profile {
    pub name: &'static str,
    pub locking: Locking,
    pub busy_timeout: Duration,
    pub integrity: Integrity,
}

impl Profile {
    pub const RECORD: Profile =
        Profile { name: "record", locking: Locking::Shared, busy_timeout: DEFAULT_BUSY_TIMEOUT, integrity: Integrity::EveryPage };
    pub const BUFFER: Profile =
        Profile { name: "buffer", locking: Locking::Exclusive, busy_timeout: DEFAULT_BUSY_TIMEOUT, integrity: Integrity::EveryPage };

    #[must_use]
    pub const fn with_busy_timeout(self, busy_timeout: Duration) -> Profile {
        Profile { busy_timeout, ..self }
    }

    #[must_use]
    pub const fn with_integrity(self, integrity: Integrity) -> Profile {
        Profile { integrity, ..self }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Migration {
    pub version: i64,
    pub sql: &'static str,
}

#[must_use]
pub const fn latest(migrations: &[Migration]) -> i64 {
    if migrations.is_empty() {
        0
    } else {
        migrations[migrations.len() - 1].version
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Create(String),
    Busy(String),
    Damaged(String),
    NotDurable { setting: &'static str, found: String },
    Newer { found: i64, known: i64 },
    Migration { version: i64, error: String },
    Misnumbered { position: usize, version: i64 },
    Database(String),
}

impl Error {
    #[must_use]
    pub fn unreadable(&self) -> bool {
        matches!(self, Error::Damaged(_) | Error::Newer { .. })
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Create(e) => write!(f, "cannot create the file: {e}"),
            Error::Busy(e) => write!(f, "the database is busy: {e}"),
            Error::Damaged(e) => write!(
                f,
                "the database is damaged ({e}); hint: stop IRON, move the file aside, and restore the copy taken by the last backup or deploy"
            ),
            Error::NotDurable { setting, found } => write!(f, "SQLite {setting} is {found}, not durable"),
            Error::Newer { found, known } => write!(
                f,
                "schema version {found} is newer than version {known} that this binary knows, so a newer IRON has migrated it; \
                 hint: run that newer IRON again, or roll back the binary together with the copy of the database taken before the upgrade \
                 (docs/specs/deployment.md#upgrades-and-rollback)"
            ),
            Error::Migration { version, error } => write!(f, "migration {version} failed and was rolled back: {error}"),
            Error::Misnumbered { position, version } => {
                write!(f, "migration {position} of this binary is numbered {version}; migrations are numbered 1, 2, 3, … in order")
            }
            Error::Database(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Error {
        match e.sqlite_error_code() {
            Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => Error::Damaged(e.to_string()),
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => Error::Busy(e.to_string()),
            _ => Error::Database(e.to_string()),
        }
    }
}

pub fn open(path: &Path, profile: Profile, migrations: &[Migration]) -> Result<Connection, Error> {
    numbered(migrations)?;
    let created = create_owner_only(path)?;
    let mut conn = Connection::open(path)?;
    conn.busy_timeout(profile.busy_timeout)?;
    if profile.locking == Locking::Exclusive {
        let locking: String = conn.pragma_update_and_check(None, "locking_mode", "EXCLUSIVE", |r| r.get(0))?;
        if !locking.eq_ignore_ascii_case("exclusive") {
            return Err(Error::NotDurable { setting: "locking_mode", found: locking });
        }
    }
    refuse_newer(&conn, migrations)?;
    let mode: String = conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(Error::NotDurable { setting: "journal_mode", found: mode });
    }
    conn.pragma_update(None, "synchronous", "FULL")?;
    let synchronous: i64 = conn.pragma_query_value(None, "synchronous", |r| r.get(0))?;
    if synchronous != 2 {
        return Err(Error::NotDurable { setting: "synchronous", found: synchronous.to_string() });
    }
    check_integrity(&conn, profile.integrity)?;
    let found = migrate(&mut conn, migrations)?;
    let known = latest(migrations);
    let path_text = path.display().to_string();
    let shown = iron_domain::report::quoted(&path_text);
    if created {
        log::info!("store created path={shown} profile={} schema={known}", profile.name);
    } else if found != known {
        log::info!("store migrated path={shown} profile={} from={found} to={known}", profile.name);
    } else {
        log::debug!("store opened path={shown} profile={} schema={known}", profile.name);
    }
    Ok(conn)
}

pub fn open_in_memory(migrations: &[Migration]) -> Result<Connection, Error> {
    numbered(migrations)?;
    let mut conn = Connection::open_in_memory()?;
    migrate(&mut conn, migrations)?;
    Ok(conn)
}

pub fn schema_version(conn: &Connection) -> Result<i64, Error> {
    Ok(conn.pragma_query_value(None, "user_version", |r| r.get(0))?)
}

fn numbered(migrations: &[Migration]) -> Result<(), Error> {
    for (index, migration) in migrations.iter().enumerate() {
        let position = index + 1;
        if i64::try_from(position).ok() != Some(migration.version) {
            return Err(Error::Misnumbered { position, version: migration.version });
        }
    }
    Ok(())
}

fn refuse_newer(conn: &Connection, migrations: &[Migration]) -> Result<i64, Error> {
    let found = schema_version(conn)?;
    let known = latest(migrations);
    if found > known {
        return Err(Error::Newer { found, known });
    }
    Ok(found)
}

fn check_integrity(conn: &Connection, integrity: Integrity) -> Result<(), Error> {
    match integrity {
        Integrity::EveryPage => check_every_page(conn),
        Integrity::HeaderAndSchema => check_header_and_schema(conn),
        Integrity::CheckedThisRun => Ok(()),
    }
}

fn check_header_and_schema(conn: &Connection) -> Result<(), Error> {
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0))?;
    Ok(())
}

fn check_every_page(conn: &Connection) -> Result<(), Error> {
    let mut problems = Vec::new();
    conn.pragma_query(None, "quick_check", |r| {
        let line: String = r.get(0)?;
        problems.push(line);
        Ok(())
    })?;
    if problems != ["ok"] {
        return Err(Error::Damaged(problems.join("; ")));
    }
    Ok(())
}

fn migrate(conn: &mut Connection, migrations: &[Migration]) -> Result<i64, Error> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let found = refuse_newer(&tx, migrations)?;
    for migration in migrations.iter().filter(|m| m.version > found) {
        tx.execute_batch(migration.sql).map_err(|e| Error::Migration { version: migration.version, error: e.to_string() })?;
    }
    let known = latest(migrations);
    if found != known {
        tx.pragma_update(None, "user_version", known)?;
    }
    tx.commit()?;
    Ok(found)
}

fn create_owner_only(path: &Path) -> Result<bool, Error> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(OWNER_ONLY_FILE);
    }
    match options.open(path) {
        Ok(file) => restrict(&file).map(|()| true).map_err(|e| Error::Create(format!("{}: {e}", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(Error::Create(format!("{}: {e}", path.display()))),
    }
}

#[cfg(unix)]
fn restrict(file: &std::fs::File) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    file.set_permissions(std::fs::Permissions::from_mode(OWNER_ONLY_FILE))
}

#[cfg(not(unix))]
fn restrict(_: &std::fs::File) -> std::io::Result<()> {
    Ok(())
}
