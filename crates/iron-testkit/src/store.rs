use iron_sqlite::{Migration, Profile};
use rusqlite::Connection;
use std::path::Path;

#[must_use]
pub fn schema(path: &Path) -> (i64, Vec<String>) {
    let conn = Connection::open(path).unwrap();
    let version = conn.pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
    let mut stmt = conn.prepare("SELECT sql FROM sqlite_master ORDER BY name").unwrap();
    let sql = stmt.query_map([], |r| r.get::<_, Option<String>>(0)).unwrap().map(|s| s.unwrap().unwrap_or_default()).collect();
    (version, sql)
}

#[must_use]
pub fn upgrade_by_a_later_migration(path: &Path, profile: Profile, migrations: &[Migration], count_kept: &str) -> i64 {
    let later_version = migrations.last().map_or(1, |m| m.version + 1);
    let mut later = migrations.to_vec();
    later.push(Migration { version: later_version, sql: "CREATE TABLE later (x INTEGER);" });
    let conn = iron_sqlite::open(path, profile, &later).unwrap();
    assert_eq!(iron_sqlite::schema_version(&conn).unwrap(), later_version);
    conn.query_row(count_kept, [], |r| r.get(0)).unwrap()
}

pub fn execute(path: &Path, sql: &str) -> usize {
    Connection::open(path).unwrap().execute(sql, []).unwrap()
}

#[must_use]
pub fn single_i64(path: &Path, sql: &str) -> i64 {
    Connection::open(path).unwrap().query_row(sql, [], |r| r.get(0)).unwrap()
}

#[must_use]
pub fn texts(path: &Path, sql: &str) -> Vec<String> {
    let conn = Connection::open(path).unwrap();
    let mut stmt = conn.prepare(sql).unwrap();
    let rows = stmt.query_map([], |r| r.get(0)).unwrap();
    rows.collect::<Result<_, _>>().unwrap()
}
