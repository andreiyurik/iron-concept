pub mod password;
pub mod read_token;

use std::fmt;
use std::net::IpAddr;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use iron_domain::auth::{records_activity, throttled_for, Actor, Role, Session, LIFETIME, LOCAL_IDENTITY};
use iron_domain::time::{Millis, Timestamp};
use iron_sqlite::{Migration, Profile};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use sha2::{Digest, Sha256};

pub use password::Weakness;
pub use read_token::{ReadToken, Reading};

pub const AUTH_FILE: &str = "auth.db";
pub const MAX_NAME_CHARS: usize = 32;
pub const MAX_THROTTLED_PAIRS: i64 = 10_000;
const TOKEN_BYTES: usize = 16;

pub const MIGRATIONS: &[Migration] = &[Migration { version: 1, sql: V1 }, Migration { version: 2, sql: V2 }];

const V1: &str = "
CREATE TABLE users (name TEXT PRIMARY KEY, role TEXT NOT NULL, password_hash TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE sessions (
  token_hash BLOB PRIMARY KEY, user TEXT NOT NULL, login_at INTEGER NOT NULL, activity_at INTEGER NOT NULL
) WITHOUT ROWID;
CREATE INDEX sessions_user ON sessions (user);
CREATE TABLE login_failures (
  name TEXT NOT NULL, source TEXT NOT NULL, failures INTEGER NOT NULL, last_failure INTEGER NOT NULL,
  PRIMARY KEY (name, source)
) WITHOUT ROWID;
CREATE INDEX login_failures_last ON login_failures (last_failure);
";

const V2: &str = "
CREATE TABLE read_tokens (
  name TEXT PRIMARY KEY, token_hash BLOB NOT NULL UNIQUE, created_at INTEGER NOT NULL,
  used_at INTEGER, used_from TEXT, revoked_at INTEGER
) WITHOUT ROWID;
";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Store(String),
    Name(String),
    Password(Weakness),
    Exists(String),
    Unknown(String),
    TokenExists(String),
    UnknownToken(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Store(e) => write!(f, "auth.db: {e}"),
            Error::Name(name) => {
                write!(f, "'{name}' is not a name: write 1 to {MAX_NAME_CHARS} of a-z, 0-9, '_', '-', '.', and not '{LOCAL_IDENTITY}'")
            }
            Error::Password(weakness) => weakness.fmt(f),
            Error::Exists(name) => write!(f, "user '{name}' exists already; change it with `iron user passwd` or `iron user role`"),
            Error::TokenExists(name) => {
                write!(f, "a token was named '{name}' already; a name is never used twice, so that the list says who read: choose another")
            }
            Error::UnknownToken(name) => write!(f, "no valid token '{name}'; `iron token list` shows the tokens"),
            Error::Unknown(name) => write!(f, "no user '{name}'; `iron user list` shows the users"),
        }
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Error {
        Error::Store(e.to_string())
    }
}

impl From<iron_sqlite::Error> for Error {
    fn from(e: iron_sqlite::Error) -> Error {
        Error::Store(e.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub name: String,
    pub role: Role,
}

#[must_use]
pub fn first_user_hint(data_dir: Option<&str>) -> String {
    let at = data_dir.map(|dir| format!(" --data-dir {dir}")).unwrap_or_default();
    format!("create the first user on the server's host with `iron user add NAME --role admin{at}`")
}

pub fn check_name(name: &str) -> Result<(), Error> {
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '.');
    let valid = (1..=MAX_NAME_CHARS).contains(&name.len()) && name.chars().all(allowed) && name != LOCAL_IDENTITY;
    if valid {
        Ok(())
    } else {
        Err(Error::Name(name.to_string()))
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);

impl Token {
    fn generate() -> Result<Token, Error> {
        let mut bytes = [0_u8; TOKEN_BYTES];
        getrandom::fill(&mut bytes).map_err(|e| Error::Store(format!("the operating system's random source failed: {e}")))?;
        Ok(Token(bytes.iter().map(|b| format!("{b:02x}")).collect()))
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Token> {
        let well_formed = text.len() == TOKEN_BYTES * 2 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        well_formed.then(|| Token(text.to_string()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn digest(&self) -> Vec<u8> {
        Sha256::digest(self.0.as_bytes()).to_vec()
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(..)")
    }
}

#[must_use]
pub fn source_key(address: IpAddr) -> String {
    match address.to_canonical() {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => {
            let s = v6.segments();
            format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attempt {
    pub user: String,
    pub password: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login {
    pub token: Token,
    pub actor: Actor,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    NoUsers,
    Failed,
    Throttled(Millis),
    Store(String),
}

impl From<Error> for Refused {
    fn from(e: Error) -> Refused {
        Refused::Store(e.to_string())
    }
}

impl From<rusqlite::Error> for Refused {
    fn from(e: rusqlite::Error) -> Refused {
        Refused::Store(e.to_string())
    }
}

pub struct Store {
    conn: Connection,
}

fn of_a_known_user(name: &str, known: bool) -> Result<(), Error> {
    if known {
        Ok(())
    } else {
        Err(Error::Unknown(name.to_string()))
    }
}

impl Store {
    pub fn open(path: &Path) -> Result<Store, Error> {
        Ok(Store { conn: iron_sqlite::open(path, Profile::RECORD, MIGRATIONS)? })
    }

    pub fn open_in_memory() -> Result<Store, Error> {
        Ok(Store { conn: iron_sqlite::open_in_memory(MIGRATIONS)? })
    }

    pub fn users(&self) -> Result<Vec<User>, Error> {
        let mut statement = self.conn.prepare("SELECT name, role FROM users ORDER BY name")?;
        let rows = statement.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut users = Vec::new();
        for row in rows {
            let (name, role) = row?;
            let role = Role::parse(&role).ok_or_else(|| Error::Store(format!("user '{name}' has the unknown role '{role}'")))?;
            users.push(User { name, role });
        }
        Ok(users)
    }

    pub fn has_users(&self) -> Result<bool, Error> {
        Ok(self.conn.query_row("SELECT EXISTS (SELECT 1 FROM users)", [], |r| r.get(0))?)
    }

    fn exists(&self, name: &str) -> Result<bool, Error> {
        Ok(self.conn.query_row("SELECT EXISTS (SELECT 1 FROM users WHERE name = ?1)", [name], |r| r.get(0))?)
    }

    pub fn add(&mut self, name: &str, role: Role, password: &str) -> Result<(), Error> {
        check_name(name)?;
        if self.exists(name)? {
            return Err(Error::Exists(name.to_string()));
        }
        password::check(name, password).map_err(Error::Password)?;
        let hash = password::hash(password).map_err(Error::Store)?;
        self.conn.execute("INSERT INTO users (name, role, password_hash) VALUES (?1, ?2, ?3)", params![name, role.name(), hash])?;
        Ok(())
    }

    pub fn set_password(&mut self, name: &str, password: &str) -> Result<(), Error> {
        of_a_known_user(name, self.exists(name)?)?;
        password::check(name, password).map_err(Error::Password)?;
        let hash = password::hash(password).map_err(Error::Store)?;
        self.replace_hash(name, &hash)
    }

    fn replace_hash(&mut self, name: &str, hash: &str) -> Result<(), Error> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = tx.execute("UPDATE users SET password_hash = ?2 WHERE name = ?1", params![name, hash])?;
        of_a_known_user(name, changed > 0)?;
        tx.execute("DELETE FROM sessions WHERE user = ?1", [name])?;
        Ok(tx.commit()?)
    }

    pub fn set_role(&mut self, name: &str, role: Role) -> Result<(), Error> {
        let changed = self.conn.execute("UPDATE users SET role = ?2 WHERE name = ?1", params![name, role.name()])?;
        of_a_known_user(name, changed > 0)
    }

    pub fn remove(&mut self, name: &str) -> Result<(), Error> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM sessions WHERE user = ?1", [name])?;
        let removed = tx.execute("DELETE FROM users WHERE name = ?1", [name])?;
        of_a_known_user(name, removed > 0)?;
        Ok(tx.commit()?)
    }

    fn stored_hash(&self, name: &str) -> Result<Option<String>, Error> {
        Ok(self.conn.query_row("SELECT password_hash FROM users WHERE name = ?1", [name], |r| r.get(0)).optional()?)
    }

    fn throttled(&self, name: &str, source: &str, now: Timestamp) -> Result<Option<Millis>, Error> {
        let pair: Option<(u32, i64)> = self
            .conn
            .query_row("SELECT failures, last_failure FROM login_failures WHERE name = ?1 AND source = ?2", params![name, source], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?;
        Ok(pair.and_then(|(failures, last)| throttled_for(failures, Timestamp::from_epoch_ms(last), now)))
    }

    fn fail(&mut self, name: &str, source: &str, now: Timestamp) -> Result<(), Error> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO login_failures (name, source, failures, last_failure) VALUES (?1, ?2, 1, ?3)
             ON CONFLICT (name, source) DO UPDATE SET failures = failures + 1, last_failure = excluded.last_failure",
            params![name, source, now.epoch_ms()],
        )?;
        tx.execute(
            "DELETE FROM login_failures WHERE (name, source) IN
             (SELECT name, source FROM login_failures ORDER BY last_failure DESC LIMIT -1 OFFSET ?1)",
            [MAX_THROTTLED_PAIRS],
        )?;
        Ok(tx.commit()?)
    }

    fn start_session(&mut self, attempt: &Attempt, verified_hash: &str, now: Timestamp) -> Result<Option<Login>, Error> {
        let token = Token::generate()?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let role: Option<String> = tx
            .query_row("SELECT role FROM users WHERE name = ?1 AND password_hash = ?2", [&attempt.user, verified_hash], |r| r.get(0))
            .optional()?;
        let Some(role) = role.as_deref().and_then(Role::parse) else { return Ok(None) };
        tx.execute("DELETE FROM login_failures WHERE name = ?1 AND source = ?2", params![attempt.user, attempt.source])?;
        tx.execute("DELETE FROM sessions WHERE login_at <= ?1", [now.saturating_sub(LIFETIME).epoch_ms()])?;
        tx.execute(
            "INSERT INTO sessions (token_hash, user, login_at, activity_at) VALUES (?1, ?2, ?3, ?3)",
            params![token.digest(), attempt.user, now.epoch_ms()],
        )?;
        tx.commit()?;
        Ok(Some(Login { token, actor: Actor { identity: attempt.user.clone(), role } }))
    }

    fn live(&mut self, token: &Token, now: Timestamp) -> Result<Option<(Actor, Timestamp)>, Error> {
        let digest = token.digest();
        let found: Option<(String, String, i64, i64)> = self
            .conn
            .query_row(
                "SELECT s.user, u.role, s.login_at, s.activity_at FROM sessions s JOIN users u ON u.name = s.user WHERE s.token_hash = ?1",
                [&digest],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((identity, role, login, activity)) = found else { return Ok(None) };
        let Some(role) = Role::parse(&role) else { return Ok(None) };
        let recorded = Timestamp::from_epoch_ms(activity);
        let activity = recorded.min(now);
        if Session::at(role, Timestamp::from_epoch_ms(login), activity, now) != Session::Valid {
            self.conn.execute("DELETE FROM sessions WHERE token_hash = ?1", [&digest])?;
            return Ok(None);
        }
        if activity != recorded {
            self.record_activity(&digest, activity)?;
        }
        Ok(Some((Actor { identity, role }, activity)))
    }

    fn record_activity(&self, token_digest: &[u8], at: Timestamp) -> Result<(), Error> {
        self.conn.execute("UPDATE sessions SET activity_at = ?2 WHERE token_hash = ?1", params![token_digest, at.epoch_ms()])?;
        Ok(())
    }

    pub fn valid(&mut self, token: &Token, now: Timestamp) -> Result<Option<Actor>, Error> {
        Ok(self.live(token, now)?.map(|(actor, _)| actor))
    }

    pub fn session(&mut self, token: &Token, now: Timestamp) -> Result<Option<Actor>, Error> {
        let Some((actor, activity)) = self.live(token, now)? else { return Ok(None) };
        if records_activity(activity, now) {
            self.record_activity(&token.digest(), now)?;
        }
        Ok(Some(actor))
    }

    pub fn end_every_session(&mut self) -> Result<(), Error> {
        self.conn.execute("DELETE FROM sessions", [])?;
        Ok(())
    }

    pub fn logout(&mut self, token: &Token) -> Result<(), Error> {
        self.conn.execute("DELETE FROM sessions WHERE token_hash = ?1", [token.digest()])?;
        Ok(())
    }
}

pub struct Auth {
    store: Mutex<Store>,
}

impl Auth {
    #[must_use]
    pub fn new(store: Store) -> Auth {
        Auth { store: Mutex::new(store) }
    }

    fn with<T>(&self, f: impl FnOnce(&mut Store) -> T) -> T {
        f(&mut self.store.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn has_users(&self) -> Result<bool, Error> {
        self.with(|s| s.has_users())
    }

    pub fn login(&self, attempt: &Attempt, now: Timestamp) -> Result<Login, Refused> {
        let verified_hash = self.verified_hash(attempt, now)?;
        self.with(|s| s.start_session(attempt, &verified_hash, now))?.ok_or(Refused::Failed)
    }

    fn verified_hash(&self, attempt: &Attempt, now: Timestamp) -> Result<String, Refused> {
        let stored = self.with(|s| -> Result<Option<String>, Refused> {
            if !s.has_users()? {
                return Err(Refused::NoUsers);
            }
            if let Some(wait) = s.throttled(&attempt.user, &attempt.source, now)? {
                return Err(Refused::Throttled(wait));
            }
            s.fail(&attempt.user, &attempt.source, now)?;
            Ok(s.stored_hash(&attempt.user)?)
        })?;
        let verified = password::verify(&attempt.password, stored.as_deref());
        stored.filter(|_| verified).ok_or(Refused::Failed)
    }

    pub fn session(&self, token: &Token, now: Timestamp) -> Result<Option<Actor>, Error> {
        self.with(|s| s.session(token, now))
    }

    pub fn valid(&self, token: &Token, now: Timestamp) -> Result<Option<Actor>, Error> {
        self.with(|s| s.valid(token, now))
    }

    pub fn logout(&self, token: &Token) -> Result<(), Error> {
        self.with(|s| s.logout(token))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = "tractor-silo-47";
    const NEW: &str = "a-new-long-phrase";
    const NOW: Timestamp = Timestamp::from_epoch_ms(1_700_000_000_000);

    fn login_overtaken_by(change: impl FnOnce(&mut Store)) -> Result<Option<Login>, Error> {
        let mut store = Store::open_in_memory()?;
        store.add("anna", Role::Admin, OLD)?;
        let auth = Auth::new(store);
        let attempt = Attempt { user: "anna".into(), password: OLD.into(), source: "192.0.2.7".into() };
        let verified_hash = auth.verified_hash(&attempt, NOW).unwrap();
        auth.with(change);
        auth.with(|s| s.start_session(&attempt, &verified_hash, NOW))
    }

    #[test]
    fn req_sec_013_a_login_overtaken_by_a_change_of_its_user_opens_no_session_the_change_would_have_ended() {
        assert_eq!(login_overtaken_by(|s| s.set_password("anna", NEW).unwrap()), Ok(None));
        assert_eq!(login_overtaken_by(|s| s.remove("anna").unwrap()), Ok(None));
        let another_anna = |s: &mut Store| s.remove("anna").and_then(|()| s.add("anna", Role::Viewer, OLD)).unwrap();
        assert_eq!(login_overtaken_by(another_anna), Ok(None));
        let demoted = login_overtaken_by(|s| s.set_role("anna", Role::Viewer).unwrap()).unwrap().unwrap();
        assert_eq!(demoted.actor.role, Role::Viewer);
    }

    #[test]
    fn req_sec_011_of_two_overlapping_logins_the_later_to_finish_ends_no_session_of_the_other() {
        let mut store = Store::open_in_memory().unwrap();
        store.add("anna", Role::Operator, OLD).unwrap();
        store.add("bo", Role::Operator, OLD).unwrap();
        let auth = Auth::new(store);
        let attempt = |user: &str| Attempt { user: user.into(), password: OLD.into(), source: "192.0.2.7".into() };
        let later = NOW.saturating_add(Millis::from_ms(1));
        let verified_hash = auth.verified_hash(&attempt("anna"), NOW).unwrap();
        let bo = auth.login(&attempt("bo"), later).unwrap();
        let anna = auth.with(|s| s.start_session(&attempt("anna"), &verified_hash, NOW)).unwrap().unwrap();
        for login in [anna, bo] {
            assert_eq!(auth.session(&login.token, later).unwrap(), Some(login.actor));
        }
    }

    #[test]
    fn req_sec_008_a_change_of_a_user_who_is_gone_by_then_is_refused_and_not_told_as_done() {
        let mut store = Store::open_in_memory().unwrap();
        let gone = Err(Error::Unknown("anna".into()));
        assert_eq!(store.replace_hash("anna", "$argon2id$"), gone);
        assert_eq!(store.set_role("anna", Role::Viewer), gone);
        assert_eq!(store.remove("anna"), gone);
    }
}
