use iron_domain::auth::{records_activity, Actor, Role};
use iron_domain::time::{Millis, Timestamp};
use rusqlite::{params, OptionalExtension};

use crate::{check_name, Auth, Error, Store, Token};

pub const PREFIX: &str = "iron_read_";
pub const IDENTITY_PREFIX: &str = "token:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadToken(Token);

impl ReadToken {
    #[must_use]
    pub fn claimed(authorization: &[u8]) -> Option<&[u8]> {
        let (scheme, rest) = authorization.split_at_checked("Bearer ".len())?;
        let token = rest.trim_ascii();
        (scheme.eq_ignore_ascii_case(b"Bearer ") && token.starts_with(PREFIX.as_bytes())).then_some(token)
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<ReadToken> {
        text.strip_prefix(PREFIX).and_then(Token::parse).map(ReadToken)
    }

    #[must_use]
    pub fn reveal(&self) -> String {
        format!("{PREFIX}{}", self.0.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issued {
    pub name: String,
    pub created: Timestamp,
    pub last_used: Option<(Timestamp, String)>,
    pub revoked: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reading {
    Admitted(Actor),
    Unknown,
    Throttled(Millis),
}

impl Store {
    pub fn add_read_token(&mut self, name: &str, now: Timestamp) -> Result<ReadToken, Error> {
        check_name(name)?;
        let token = ReadToken(Token::generate()?);
        let added = self.conn.execute(
            "INSERT INTO read_tokens (name, token_hash, created_at) VALUES (?1, ?2, ?3) ON CONFLICT (name) DO NOTHING",
            params![name, token.0.digest(), now.epoch_ms()],
        )?;
        if added == 0 {
            return Err(Error::TokenExists(name.to_string()));
        }
        Ok(token)
    }

    pub fn revoke_read_token(&mut self, name: &str, now: Timestamp) -> Result<(), Error> {
        let revoked = self
            .conn
            .execute("UPDATE read_tokens SET revoked_at = ?2 WHERE name = ?1 AND revoked_at IS NULL", params![name, now.epoch_ms()])?;
        if revoked == 0 {
            return Err(Error::UnknownToken(name.to_string()));
        }
        Ok(())
    }

    pub fn read_tokens(&self) -> Result<Vec<Issued>, Error> {
        let mut statement =
            self.conn.prepare("SELECT name, created_at, used_at, used_from, revoked_at FROM read_tokens ORDER BY created_at, name")?;
        let rows = statement.query_map([], |r| {
            let used: Option<i64> = r.get(2)?;
            let from: Option<String> = r.get(3)?;
            Ok(Issued {
                name: r.get(0)?,
                created: Timestamp::from_epoch_ms(r.get(1)?),
                last_used: used.map(Timestamp::from_epoch_ms).zip(from),
                revoked: r.get::<_, Option<i64>>(4)?.map(Timestamp::from_epoch_ms),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    fn read_with(&mut self, token: Option<&ReadToken>, source: &str, now: Timestamp) -> Result<Reading, Error> {
        if let Some(digest) = token.map(|t| t.0.digest()) {
            let found: Option<(String, Option<i64>)> = self
                .conn
                .query_row("SELECT name, used_at FROM read_tokens WHERE token_hash = ?1 AND revoked_at IS NULL", [&digest], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .optional()?;
            if let Some((name, used)) = found {
                if used.is_none_or(|used| records_activity(Timestamp::from_epoch_ms(used), now)) {
                    self.conn.execute(
                        "UPDATE read_tokens SET used_at = ?2, used_from = ?3 WHERE name = ?1",
                        params![name, now.epoch_ms(), source],
                    )?;
                }
                return Ok(Reading::Admitted(Actor { identity: format!("{IDENTITY_PREFIX}{name}"), role: Role::Viewer }));
            }
        }
        if let Some(wait) = self.throttled(IDENTITY_PREFIX, source, now)? {
            return Ok(Reading::Throttled(wait));
        }
        self.fail(IDENTITY_PREFIX, source, now)?;
        Ok(Reading::Unknown)
    }
}

impl Auth {
    pub fn read_with(&self, token: Option<&ReadToken>, source: &str, now: Timestamp) -> Result<Reading, Error> {
        self.with(|s| s.read_with(token, source, now))
    }
}
