use std::path::Path;
use std::time::Duration;

use rusqlite::backup::Backup;
use rusqlite::{Connection, OpenFlags};

use crate::{check_every_page, create_owner_only, schema_version, Error, DEFAULT_BUSY_TIMEOUT};

const PAGES_PER_STEP: i32 = 1024;
const REST_FOR_THE_DISK: Duration = Duration::from_millis(2);

pub struct Snapshot {
    conn: Connection,
}

impl Snapshot {
    pub fn pin(path: &Path) -> Result<Snapshot, Error> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        conn.busy_timeout(DEFAULT_BUSY_TIMEOUT)?;
        conn.execute_batch("BEGIN DEFERRED")?;
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0))?;
        Ok(Snapshot { conn })
    }

    pub fn schema_version(&self) -> Result<i64, Error> {
        schema_version(&self.conn)
    }

    pub fn bytes(&self) -> Result<u64, Error> {
        let of = |pragma: &str| self.conn.pragma_query_value(None, pragma, |r| r.get::<_, i64>(0));
        Ok(u64::try_from(of("page_count")?.saturating_mul(of("page_size")?)).unwrap_or(0))
    }

    pub fn copy_checked(&self, to: &Path) -> Result<(), Error> {
        if !create_owner_only(to)? {
            return Err(Error::Create(format!("{}: it exists already", to.display())));
        }
        let mut copy = Connection::open(to)?;
        copy.pragma_update_and_check(None, "journal_mode", "OFF", |_| Ok(()))?;
        copy.pragma_update(None, "synchronous", "OFF")?;
        Backup::new(&self.conn, &mut copy)?.run_to_completion(PAGES_PER_STEP, REST_FOR_THE_DISK, None)?;
        drop(copy);
        check_every_page(&Connection::open(to)?)
    }
}
