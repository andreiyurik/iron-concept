use iron_sqlite::{latest, open, open_in_memory, schema_version, Error, Integrity, Migration, Profile};
use iron_testkit::dir::TempDir;
use rusqlite::Connection;

const V1: Migration = Migration { version: 1, sql: "CREATE TABLE readings (id INTEGER PRIMARY KEY, value REAL NOT NULL);" };
const V2: Migration = Migration { version: 2, sql: "ALTER TABLE readings ADD COLUMN unit TEXT NOT NULL DEFAULT 'degC';" };
const APPEND_ONLY: Migration = Migration {
    version: 2,
    sql: "CREATE TRIGGER readings_no_update BEFORE UPDATE ON readings BEGIN SELECT RAISE(ABORT, 'append-only'); END;
          CREATE TRIGGER readings_no_delete BEFORE DELETE ON readings BEGIN SELECT RAISE(ABORT, 'append-only'); END;",
};
const BROKEN: Migration = Migration { version: 2, sql: "CREATE TABLE half (x INTEGER); CREATE TABLE readings (id INTEGER);" };

fn readings(conn: &Connection) -> Vec<(i64, f64)> {
    let mut stmt = conn.prepare("SELECT id, value FROM readings ORDER BY id").unwrap();
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect()
}

fn tables(conn: &Connection) -> Vec<String> {
    let mut stmt = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name").unwrap();
    stmt.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
}

#[cfg(unix)]
fn mode(path: &std::path::Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[cfg(unix)]
#[test]
fn req_dep_004_006_a_created_store_is_owner_only_and_an_existing_one_keeps_its_mode() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("sqlite-mode");
    let created = dir.join("created.db");
    let conn = open(&created, Profile::RECORD, &[V1]).unwrap();
    conn.execute("INSERT INTO readings (id, value) VALUES (1, 1.0)", []).unwrap();
    assert_eq!(mode(&created), 0o600);
    assert_eq!(mode(&dir.join("created.db-wal")), 0o600, "SQLite gives the WAL the database file's permissions");
    drop(conn);
    let existing = dir.join("existing.db");
    std::fs::write(&existing, b"").unwrap();
    std::fs::set_permissions(&existing, std::fs::Permissions::from_mode(0o640)).unwrap();
    drop(open(&existing, Profile::RECORD, &[V1]).unwrap());
    assert_eq!(mode(&existing), 0o640, "an existing file's permissions are never changed");
}

#[test]
fn req_dep_006_each_profile_is_in_effect_after_open() {
    let dir = TempDir::new("sqlite-profile");
    for (profile, locking) in [(Profile::RECORD, "normal"), (Profile::BUFFER, "exclusive")] {
        let conn = open(&dir.join(&format!("{}.db", profile.name)), profile, &[V1]).unwrap();
        let journal: String = conn.pragma_query_value(None, "journal_mode", |r| r.get(0)).unwrap();
        let synchronous: i64 = conn.pragma_query_value(None, "synchronous", |r| r.get(0)).unwrap();
        let found: String = conn.pragma_query_value(None, "locking_mode", |r| r.get(0)).unwrap();
        assert_eq!((journal.as_str(), synchronous, found.as_str()), ("wal", 2, locking), "{}", profile.name);
    }
}

#[test]
fn req_dep_007_a_store_upgrades_through_the_migrations_it_lacks_and_keeps_its_data() {
    let dir = TempDir::new("sqlite-upgrade");
    let path = dir.join("store.db");
    {
        let conn = open(&path, Profile::RECORD, &[V1]).unwrap();
        conn.execute("INSERT INTO readings (id, value) VALUES (1, 20.5), (2, 21.0)", []).unwrap();
        assert_eq!(schema_version(&conn).unwrap(), 1);
    }
    let conn = open(&path, Profile::RECORD, &[V1, V2]).unwrap();
    assert_eq!(schema_version(&conn).unwrap(), 2);
    assert_eq!(readings(&conn), [(1, 20.5), (2, 21.0)]);
    let unit: String = conn.query_row("SELECT unit FROM readings WHERE id = 1", [], |r| r.get(0)).unwrap();
    assert_eq!(unit, "degC");
    drop(conn);
    let again = open(&path, Profile::RECORD, &[V1, V2]).unwrap();
    assert_eq!(schema_version(&again).unwrap(), 2, "an up-to-date store is opened as it is");
}

#[test]
fn req_dep_007_a_failed_migration_leaves_the_store_at_its_version() {
    let dir = TempDir::new("sqlite-broken");
    let path = dir.join("store.db");
    open(&path, Profile::RECORD, &[V1]).unwrap().execute("INSERT INTO readings (id, value) VALUES (1, 3.0)", []).unwrap();
    let failed = open(&path, Profile::RECORD, &[V1, BROKEN]).err().unwrap();
    assert!(matches!(failed, Error::Migration { version: 2, .. }), "{failed:?}");
    let conn = open(&path, Profile::RECORD, &[V1]).unwrap();
    assert_eq!(schema_version(&conn).unwrap(), 1);
    assert_eq!(tables(&conn), ["readings"], "nothing of the failed migration remains");
    assert_eq!(readings(&conn), [(1, 3.0)]);
}

#[test]
fn req_dep_007_migrations_are_numbered_from_one_in_order() {
    let dir = TempDir::new("sqlite-numbering");
    let skipped = open(&dir.join("a.db"), Profile::RECORD, &[V2]).err();
    assert_eq!(skipped, Some(Error::Misnumbered { position: 1, version: 2 }));
    let doubled = open_in_memory(&[V1, V1]).err();
    assert_eq!(doubled, Some(Error::Misnumbered { position: 2, version: 1 }));
    assert_eq!(latest(&[V1, V2]), 2);
    assert_eq!(latest(&[]), 0);
}

#[test]
fn req_dep_007_a_migration_can_make_a_table_append_only_in_memory_too() {
    let mut conn = open_in_memory(&[V1, APPEND_ONLY]).unwrap();
    assert_eq!(schema_version(&conn).unwrap(), 2);
    conn.execute("INSERT INTO readings (id, value) VALUES (1, 1.0)", []).unwrap();
    assert!(conn.execute("UPDATE readings SET value = 2.0", []).is_err());
    assert!(conn.execute("DELETE FROM readings", []).is_err());
    let tx = conn.transaction().unwrap();
    assert_eq!(readings(&tx), [(1, 1.0)]);
}

#[test]
fn req_dep_008_a_newer_store_is_refused_untouched_with_a_rollback_hint() {
    let dir = TempDir::new("sqlite-newer");
    let path = dir.join("store.db");
    drop(open(&path, Profile::RECORD, &[V1, V2]).unwrap());
    let before = std::fs::read(&path).unwrap();
    let refused = open(&path, Profile::RECORD, &[V1]).err().unwrap();
    assert_eq!(refused, Error::Newer { found: 2, known: 1 });
    assert!(refused.unreadable());
    let message = refused.to_string();
    assert!(message.contains("schema version 2 is newer than version 1"), "{message}");
    assert!(message.contains("hint: ") && message.contains("roll back") && message.contains("#upgrades-and-rollback"), "{message}");
    assert_eq!(std::fs::read(&path).unwrap(), before, "nothing is written to a newer store");
    assert!(!dir.join("store.db-wal").exists());

    let in_delete_mode = dir.join("delete.db");
    Connection::open(&in_delete_mode).unwrap().pragma_update(None, "user_version", 5).unwrap();
    assert_eq!(open(&in_delete_mode, Profile::BUFFER, &[V1]).err(), Some(Error::Newer { found: 5, known: 1 }));
    let mode: String = Connection::open(&in_delete_mode).unwrap().pragma_query_value(None, "journal_mode", |r| r.get(0)).unwrap();
    assert_eq!(mode, "delete", "the journal mode of a newer store is left as it was");
}

#[test]
fn req_dep_009_a_damaged_store_is_reported_as_damaged() {
    let dir = TempDir::new("sqlite-damaged");
    let garbage = dir.join("garbage.db");
    std::fs::write(&garbage, vec![0x5a; 8192]).unwrap();
    let refused = open(&garbage, Profile::RECORD, &[V1]).err().unwrap();
    assert!(matches!(refused, Error::Damaged(_)), "{refused:?}");
    assert!(refused.unreadable());
    assert!(refused.to_string().contains("hint: "), "{refused}");

    for level in [Integrity::EveryPage, Integrity::HeaderAndSchema, Integrity::CheckedThisRun] {
        let schema_torn = torn(&dir, &format!("schema-{level:?}.db"), 100..4096);
        let refused = open(&schema_torn, Profile::RECORD.with_integrity(level), &[V1]).err();
        assert!(matches!(refused, Some(Error::Damaged(_))), "{level:?}: {refused:?}");
    }
}

fn torn(dir: &TempDir, name: &str, range: std::ops::Range<usize>) -> std::path::PathBuf {
    let path = dir.join(name);
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("PRAGMA page_size = 4096; CREATE TABLE t (x TEXT); CREATE INDEX t_x ON t (x);").unwrap();
        for i in 0..400 {
            conn.execute("INSERT INTO t (x) VALUES (?1)", [format!("row {i:04} padded to spread across pages")]).unwrap();
        }
    }
    let mut bytes = std::fs::read(&path).unwrap();
    assert!(bytes.len() > 4 * 4096);
    bytes[range].fill(0xa5);
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn req_dep_009_only_the_every_page_level_reads_every_page() {
    let dir = TempDir::new("sqlite-levels");
    let data_torn =
        |level: Integrity| open(&torn(&dir, &format!("data-{level:?}.db"), 4096..8192), Profile::RECORD.with_integrity(level), &[V1]);
    let refused = data_torn(Integrity::EveryPage).err();
    assert!(matches!(refused, Some(Error::Damaged(_))), "{refused:?}");
    assert!(data_torn(Integrity::HeaderAndSchema).is_ok(), "the bounded level reads the header and the schema only");
    assert!(data_torn(Integrity::CheckedThisRun).is_ok(), "a store checked earlier in this run is not checked again");
    assert_eq!(Profile::RECORD.integrity, Integrity::EveryPage);
    assert_eq!(Profile::BUFFER.integrity, Integrity::EveryPage);
}
