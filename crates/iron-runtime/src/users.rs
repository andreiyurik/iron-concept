use std::io::{BufRead, IsTerminal, Write};
use std::path::Path;

use iron_auth::{Store, AUTH_FILE};
use iron_domain::auth::Role;

use crate::{data_dir, prepare_data_dir, Error};

pub const USAGE: &str =
    "iron user add NAME --role ROLE | passwd NAME | role NAME ROLE | remove NAME | list  [--data-dir DIR] [--password-stdin]";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Add { name: String, role: Role },
    Passwd { name: String },
    Role { name: String, role: Role },
    Remove { name: String },
    List,
}

fn role(text: &str) -> Result<Role, Error> {
    Role::parse(text).ok_or_else(|| Error::Refused(format!("unknown role '{text}'; roles: viewer, operator, engineer, admin")))
}

pub fn parse(words: &[String], role_option: Option<&str>) -> Result<Change, Error> {
    let usage = || Error::Refused(format!("usage: {USAGE}"));
    let name = || words[1].clone();
    match (words.iter().map(String::as_str).collect::<Vec<_>>().as_slice(), role_option) {
        (["add", _], Some(r)) => Ok(Change::Add { name: name(), role: role(r)? }),
        (["add", _], None) => Err(Error::Refused("give the new user's role: --role viewer|operator|engineer|admin".to_string())),
        (["passwd", _], None) => Ok(Change::Passwd { name: name() }),
        (["role", _, r], None) => Ok(Change::Role { name: name(), role: role(r)? }),
        (["remove", _], None) => Ok(Change::Remove { name: name() }),
        (["list"], None) => Ok(Change::List),
        _ => Err(usage()),
    }
}

#[cfg(unix)]
fn without_echo<T>(read: impl FnOnce() -> T) -> Result<T, Error> {
    use nix::sys::termios::{tcgetattr, tcsetattr, LocalFlags, SetArg};
    let stdin = std::io::stdin();
    let saved = tcgetattr(&stdin).map_err(|e| Error::Refused(format!("cannot read the terminal's settings: {e}")))?;
    let mut quiet = saved.clone();
    quiet.local_flags.remove(LocalFlags::ECHO);
    tcsetattr(&stdin, SetArg::TCSANOW, &quiet).map_err(|e| Error::Refused(format!("cannot turn off echo: {e}")))?;
    let read = read();
    let _ = tcsetattr(&stdin, SetArg::TCSANOW, &saved);
    eprintln!();
    Ok(read)
}

#[cfg(not(unix))]
fn without_echo<T>(_: impl FnOnce() -> T) -> Result<T, Error> {
    Err(Error::Refused("this system has no terminal without echo; pass the password with --password-stdin".to_string()))
}

fn line() -> Result<String, Error> {
    let mut text = String::new();
    std::io::stdin().lock().read_line(&mut text).map_err(|e| Error::Refused(format!("cannot read the password: {e}")))?;
    Ok(text.trim_end_matches(['\r', '\n']).to_string())
}

fn prompt(question: &str) -> Result<String, Error> {
    eprint!("{question}");
    let _ = std::io::stderr().flush();
    without_echo(line)?
}

pub fn read_password(from_stdin: bool) -> Result<String, Error> {
    if from_stdin {
        return line();
    }
    if !std::io::stdin().is_terminal() {
        return Err(Error::Refused("no terminal to type the password in; pipe it with --password-stdin".to_string()));
    }
    let first = prompt("new password: ")?;
    if prompt("the same again: ")? != first {
        return Err(Error::Refused("the two passwords differ; nothing changed".to_string()));
    }
    Ok(first)
}

pub fn open(given: Option<&Path>) -> Result<Store, Error> {
    let dir = data_dir(given);
    if let Some(warning) = prepare_data_dir(&dir)? {
        eprintln!("⚠️  {warning}");
    }
    let path = dir.join(AUTH_FILE);
    Store::open(&path).map_err(|e| Error::Refused(format!("{}: {e}", path.display())))
}

pub fn apply(store: &mut Store, change: &Change, password: impl FnOnce() -> Result<String, Error>) -> Result<String, Error> {
    let failed = |e: iron_auth::Error| Error::Refused(e.to_string());
    match change {
        Change::Add { name, role } => {
            iron_auth::check_name(name).map_err(failed)?;
            store.add(name, *role, &password()?).map_err(failed)?;
            Ok(format!("added {name} as {}", role.name()))
        }
        Change::Passwd { name } => {
            store.set_password(name, &password()?).map_err(failed)?;
            Ok(format!("changed the password of {name}; every session of {name} has ended"))
        }
        Change::Role { name, role } => {
            store.set_role(name, *role).map_err(failed)?;
            Ok(format!("{name} is now {}, from the next request on", role.name()))
        }
        Change::Remove { name } => {
            store.remove(name).map_err(failed)?;
            Ok(format!("removed {name}; every session of {name} has ended"))
        }
        Change::List => {
            let users = store.users().map_err(failed)?;
            if users.is_empty() {
                return Ok(format!("no users; {}", iron_auth::first_user_hint(None)));
            }
            Ok(users.iter().map(|u| format!("{}\t{}", u.name, u.role.name())).collect::<Vec<_>>().join("\n"))
        }
    }
}
