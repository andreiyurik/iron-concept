use iron_sqlite::{open, Error, Migration, Profile, Snapshot};
use iron_testkit::dir::TempDir;
use rusqlite::Connection;

const V1: Migration = Migration { version: 1, sql: "CREATE TABLE t (id INTEGER PRIMARY KEY, x TEXT NOT NULL);" };

fn count(conn: &Connection) -> i64 {
    conn.query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap()
}

#[test]
fn req_ops_007_a_copy_holds_the_moment_it_was_pinned_and_the_writer_never_waits() {
    for profile in [Profile::RECORD, Profile::BUFFER] {
        let dir = TempDir::new("snapshot pinned");
        let live = open(&dir.join("live.db"), profile.with_busy_timeout(std::time::Duration::ZERO), &[V1]).unwrap();
        let add = |n: usize| {
            for _ in 0..n {
                live.execute("INSERT INTO t (x) VALUES (?1)", ["x".repeat(3000)]).unwrap();
            }
        };
        add(500);
        let pinned = Snapshot::pin(&dir.join("live.db")).unwrap();
        add(500);
        live.execute_batch("PRAGMA wal_checkpoint(PASSIVE)").unwrap();
        live.execute("DELETE FROM t WHERE id < 100", []).unwrap();
        let copy = dir.join("copy.db");
        pinned.copy_checked(&copy).unwrap();
        assert_eq!((pinned.schema_version().unwrap(), count(&live)), (1, 901));
        assert_eq!(count(&open(&copy, Profile::RECORD, &[V1]).unwrap()), 500, "{}", profile.name);
    }
}

#[test]
fn req_ops_007_a_damaged_store_is_never_copied_as_good() {
    let dir = TempDir::new("snapshot-damaged");
    let path = dir.join("live.db");
    let live = open(&path, Profile::RECORD, &[V1]).unwrap();
    for _ in 0..100 {
        live.execute("INSERT INTO t (x) VALUES (?1)", ["x".repeat(3000)]).unwrap();
    }
    drop(live);
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[8192..12288].fill(0xa5);
    std::fs::write(&path, bytes).unwrap();
    let copied = Snapshot::pin(&path).and_then(|pinned| pinned.copy_checked(&dir.join("copy.db")));
    assert!(matches!(copied, Err(Error::Damaged(_))), "{copied:?}");
}
