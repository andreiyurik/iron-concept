use iron_auth::Store;
use iron_domain::time::Timestamp;
use iron_transport::{Clock, SystemClock};

use crate::Error;

pub const USAGE: &str = "iron token add NAME | revoke NAME | list  [--data-dir DIR]";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Add { name: String },
    Revoke { name: String },
    List,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    pub answer: String,
    pub note: Option<String>,
}

pub fn parse(words: &[String]) -> Result<Change, Error> {
    match words.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["add", name] => Ok(Change::Add { name: (*name).to_string() }),
        ["revoke", name] => Ok(Change::Revoke { name: (*name).to_string() }),
        ["list"] => Ok(Change::List),
        _ => Err(Error::Refused(format!("usage: {USAGE}"))),
    }
}

fn shown(ts: Timestamp) -> String {
    jiff::Timestamp::from_second(ts.epoch_ms() / 1_000).map_or_else(|_| ts.epoch_ms().to_string(), |t| t.to_string())
}

pub fn apply(store: &mut Store, change: &Change) -> Result<Done, Error> {
    let failed = |e: iron_auth::Error| Error::Refused(e.to_string());
    let now = SystemClock.now();
    let done = |answer: String| Done { answer, note: None };
    match change {
        Change::Add { name } => {
            let token = store.add_read_token(name, now).map_err(failed)?;
            let note = format!(
                "this is the only time the token of {name} is shown; it reads this site as a viewer and can do nothing else\n\
                 keep it in a file only its reader can open, and end it with `iron token revoke {name}`"
            );
            Ok(Done { answer: token.reveal(), note: Some(note) })
        }
        Change::Revoke { name } => {
            store.revoke_read_token(name, now).map_err(failed)?;
            Ok(done(format!("revoked {name}, from the next request on")))
        }
        Change::List => {
            let issued = store.read_tokens().map_err(failed)?;
            if issued.is_empty() {
                return Ok(done("no tokens; `iron token add NAME` makes one".to_string()));
            }
            let line = |t: &iron_auth::read_token::Issued| {
                let used =
                    t.last_used.as_ref().map_or("never used".to_string(), |(at, from)| format!("last used {} from {from}", shown(*at)));
                let state = t.revoked.map_or("valid".to_string(), |at| format!("revoked {}", shown(at)));
                format!("{}\t{state}\tcreated {}\t{used}", t.name, shown(t.created))
            };
            Ok(done(issued.iter().map(line).collect::<Vec<_>>().join("\n")))
        }
    }
}
