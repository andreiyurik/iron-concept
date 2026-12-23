use std::fmt;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use iron_command::Journal;
use iron_config::diag::plural;
use iron_domain::time::Timestamp;
use iron_notify::text::{duration, utc};
use iron_sqlite::{owner_only_file, Profile};

use super::archive::{self, Manifest};
use super::places::{content, owner_of, parent_of, Content, Place, SERVICE_PROJECT};
use super::{
    make_private_directory, now, plain, reason, rename_to_a_free_name, room_for, short, size, suffixed, swap, sync_directory, Failure,
    While, DISK_FULL, KNOWN,
};
use crate::commands::COMMAND_JOURNAL_FILE;
use crate::site_lock::{Held, LastRun, SiteLock, SITE_LOCK_FILE};
use crate::{variable, Error, BUFFER_FILE, BUFFER_PATH_VARIABLE, JOURNAL_FILE, NOTIFY_FILE};

const BEING_RESTORED: &str = ".restoring";
const KEPT_ASIDE: &str = ".before-restore-";
const ROOM_TO_PREPARE: u64 = 1 << 20;
const HALF_DONE: &str = "RESTORE-NOT-FINISHED";

#[derive(Debug, Clone, PartialEq, Eq)]
enum Configuration {
    Same,
    Differs { saved: String, here: String },
    NotCompared { saved: Option<String>, why: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restored {
    pub site: Option<String>,
    pub dir: PathBuf,
    pub taken_at: Timestamp,
    pub kept_aside: Option<PathBuf>,
    pub unacknowledged: usize,
    pub in_manual: Vec<String>,
    pub unfinished_commands: usize,
    pub unsent_messages: u64,
    age: String,
    configuration: Configuration,
    start_command: String,
}

impl fmt::Display for Restored {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let site = self.site.as_deref().unwrap_or("the site");
        writeln!(f, "✅ {site} is back in {}, as it was at {} ({})", plain(&self.dir), utc(self.taken_at), self.age)?;
        match &self.kept_aside {
            Some(old) => writeln!(f, "   the data that was here before is kept in {}", plain(old))?,
            None => writeln!(f, "   there was no data here before")?,
        }
        writeln!(f, "   what happened after the backup is not in it: the history shows a gap from then until the start")?;
        match self.unacknowledged {
            0 => {}
            1 => writeln!(f, "   1 alarm was waiting for an acknowledgement then and is shown again, even if someone dealt with it since")?,
            n => writeln!(
                f,
                "   {n} alarms were waiting for an acknowledgement then and are shown again, even if someone dealt with them since"
            )?,
        }
        if self.unsent_messages > 0 {
            writeln!(
                f,
                "   {} waiting then will not be sent",
                plural(usize::try_from(self.unsent_messages).unwrap_or(usize::MAX), "phone message")
            )?;
        }
        if self.unfinished_commands > 0 {
            let commands = plural(self.unfinished_commands, "command");
            writeln!(f, "   {commands} had no result yet: the journal will say `outcome unknown`, and nothing is sent again")?;
        }
        writeln!(f, "   users, passwords and tokens are those of the backup; everyone has to log in again")?;
        writeln!(f, "⚠️  check before you start: rules in manual at the backup: {}", self.manual())?;
        writeln!(f, "   a rule switched to manual or back after the backup is not remembered")?;
        match &self.configuration {
            Configuration::Same => writeln!(f, "   the configuration here is the one the backup was taken under")?,
            Configuration::Differs { saved, here } => writeln!(
                f,
                "⚠️  the configuration here is {}, the backup was taken under {}. The backup does not hold it: check out the matching commit in Git, or start if the change is meant",
                short(here),
                short(saved)
            )?,
            Configuration::NotCompared { saved, why } => writeln!(
                f,
                "⚠️  the backup does not hold the configuration{}; it was not compared: {why}",
                saved.as_deref().map(|hash| format!(" (it was {})", short(hash))).unwrap_or_default()
            )?,
        }
        write!(f, "next: {}", self.start_command)
    }
}

impl Restored {
    fn manual(&self) -> String {
        if self.in_manual.is_empty() {
            "none".to_string()
        } else {
            self.in_manual.join(", ")
        }
    }
}

fn version(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.split(['-', '+']).next()?.split('.').map(|part| part.parse::<u64>().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

fn refuse_newer(manifest: &Manifest) -> Result<(), Failure> {
    let mine = env!("CARGO_PKG_VERSION");
    let newer = version(&manifest.iron).is_none_or(|theirs| version(mine).is_some_and(|mine| theirs > mine));
    if newer || manifest.format > archive::SNAPSHOT_FORMAT || manifest.config_format > archive::CONFIG_FORMAT {
        return Err(Failure::new(format!(
            "this backup was made by iron {}, and this is iron {mine}, which is older and may not understand it. Install iron {} or newer, then restore. Nothing was changed",
            manifest.iron, manifest.iron
        )));
    }
    Ok(())
}

fn unusable(file: &Path, e: &io::Error) -> Failure {
    if archive::is_damage(e) {
        return Failure::new(format!("{} is damaged or is not a backup ({e}). Nothing was changed; use another backup", plain(file)));
    }
    Failure::new(format!("cannot read {}: {}. Nothing was changed", plain(file), reason(e)))
}

fn hold(place: &Place, content: Content) -> Result<Option<SiteLock>, Failure> {
    if content != Content::ASite {
        return Ok(None);
    }
    let shown = plain(&place.dir);
    match SiteLock::take(&place.dir) {
        Ok(lock) => {
            if let Some((uid, gid)) = owner_of(&place.dir).filter(|_| super::places::am_root()) {
                let _ = std::os::unix::fs::chown(place.dir.join(SITE_LOCK_FILE), Some(uid), Some(gid));
            }
            Ok(Some(lock))
        }
        Err(Held::ByAnother) => {
            Err(Failure::new(format!("a site is running on {shown}. Stop it first: {}. Nothing was changed", place.how_to_stop())))
        }
        Err(Held::Unknown(why)) => {
            Err(Failure::new(format!("cannot tell whether a site is running on {shown}: {why}. Nothing was changed")))
        }
    }
}

fn refuse_a_buffer_elsewhere(place: &Place) -> Result<(), Failure> {
    let recorded = LastRun::read(&place.dir).map(|run| run.buffer);
    let elsewhere = variable(BUFFER_PATH_VARIABLE)
        .map(PathBuf::from)
        .into_iter()
        .chain(recorded)
        .map(|path| place.dir.join(path))
        .find(|path| path.parent().and_then(|parent| parent.canonicalize().ok()).is_some_and(|parent| parent != place.dir));
    match elsewhere {
        Some(path) if path.exists() => Err(Failure::new(format!(
            "this site keeps its buffer in {}, outside the data directory ({BUFFER_PATH_VARIABLE}), and an old buffer does not fit a restored history. \
             Move that file away, then restore again. Nothing was changed",
            plain(&path)
        ))),
        _ => Ok(()),
    }
}

struct Staging {
    dir: PathBuf,
    keep: bool,
}

impl Staging {
    fn open(place: &Place, tell: &mut dyn FnMut(&str)) -> Result<Staging, Failure> {
        let dir = suffixed(&place.dir, BEING_RESTORED);
        if fs::symlink_metadata(&dir).is_ok() {
            if fs::symlink_metadata(dir.join(HALF_DONE)).is_ok() {
                fs::remove_dir_all(&dir).while_(|| format!("cannot remove the unfinished restore {}", plain(&dir)))?;
            } else {
                let kept = set_aside(&dir, place)?;
                tell(&format!("an earlier restore was interrupted; the data it replaced is kept in {}", plain(&kept)));
            }
        }
        make_private_directory(&dir).while_(|| format!("cannot write in {}", plain(parent_of(&place.dir))))?;
        let staging = Staging { dir, keep: false };
        File::create(staging.dir.join(HALF_DONE))
            .and_then(|marker| marker.sync_all())
            .and_then(|()| sync_directory(&staging.dir))
            .while_(|| staging.writing())?;
        Ok(staging)
    }

    fn writing(&self) -> String {
        format!("cannot write the restored data into {}, so nothing was changed", plain(parent_of(&self.dir)))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::write(self.dir.join(HALF_DONE), "");
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

fn set_aside(old: &Path, place: &Place) -> Result<PathBuf, Failure> {
    let stamp: String = utc(now()).chars().filter(char::is_ascii_digit).collect();
    let mut attempt = 0;
    loop {
        let again = if attempt == 0 { String::new() } else { format!("-{attempt}") };
        let kept = suffixed(&place.dir, &format!("{KEPT_ASIDE}{stamp}{again}"));
        match rename_to_a_free_name(old, &kept) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && attempt < 100 => attempt += 1,
            renamed => return renamed.map(|()| kept).while_(|| format!("cannot keep the old data of {}", plain(old))),
        }
    }
}

struct Prepared {
    unacknowledged: usize,
    in_manual: Vec<String>,
    unfinished_commands: usize,
    unsent_messages: u64,
}

fn check_and_prepare(dir: &Path, manifest: &Manifest, at: Timestamp) -> Result<Prepared, Failure> {
    for store in KNOWN.iter().filter(|store| store.always_there || manifest.files.contains_key(store.file)) {
        let path = dir.join(store.file);
        if !path.is_file() {
            return Err(Failure::new(format!("the backup does not hold {} ({}). Nothing was changed", store.holds, store.file)));
        }
        iron_sqlite::open(&path, Profile::RECORD, store.migrations)
            .while_(|| format!("{} in the backup cannot be used, so nothing was changed", store.file))?;
    }
    let broken = |file: &str, e: &dyn fmt::Display| Failure::new(format!("{file} in the backup cannot be used ({e}). Nothing was changed"));
    if manifest.files.contains_key(BUFFER_FILE) {
        let opened = iron_edge::store::Store::open(&dir.join(BUFFER_FILE), at).map_err(|e| broken(BUFFER_FILE, &e))?;
        if opened.quarantined.is_some() {
            return Err(broken(BUFFER_FILE, &"it holds something this iron cannot read"));
        }
    }
    let standing = iron_server::journal::standing(&dir.join(JOURNAL_FILE)).map_err(|e| broken(JOURNAL_FILE, &e))?;
    let taken_at = Timestamp::from_epoch_ms(manifest.taken_at);
    let unsent_messages = iron_notify::store::Store::open(&dir.join(NOTIFY_FILE), iron_sqlite::DEFAULT_BUSY_TIMEOUT)
        .and_then(|mut queue| {
            queue.forget_what_was_waiting(standing.last_entry, &standing.demanding, |n| iron_notify::message::restored(taken_at, n), at)
        })
        .map_err(|e| broken(NOTIFY_FILE, &e))?;
    let auth = dir.join(iron_auth::AUTH_FILE);
    iron_auth::Store::open(&auth).and_then(|mut users| users.end_every_session()).map_err(|e| broken(iron_auth::AUTH_FILE, &e))?;
    let commands = Journal::open(&dir.join(COMMAND_JOURNAL_FILE)).map_err(|e| broken(COMMAND_JOURNAL_FILE, &e))?;
    let unfinished = commands.unfinished().map_err(|e| broken(COMMAND_JOURNAL_FILE, &e))?;
    let manual = commands.in_manual().map_err(|e| broken(COMMAND_JOURNAL_FILE, &e))?;
    Ok(Prepared {
        unacknowledged: standing.demanding.len(),
        in_manual: manual.into_iter().map(|change| change.scope).collect(),
        unfinished_commands: unfinished.len(),
        unsent_messages,
    })
}

fn settle(dir: &Path, owner: Option<(u32, u32)>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            settle(&path, owner)?;
        } else {
            hand_over(&path, owner)?;
            File::open(&path)?.sync_all()?;
        }
    }
    hand_over(dir, owner)?;
    sync_directory(dir)
}

fn hand_over(path: &Path, owner: Option<(u32, u32)>) -> io::Result<()> {
    owner.map_or(Ok(()), |(uid, gid)| std::os::unix::fs::chown(path, Some(uid), Some(gid)))
}

fn compare_configuration(saved: Option<String>, project: Option<&Path>, place: &Place) -> Configuration {
    let usual = Path::new(if place.of_the_service { SERVICE_PROJECT } else { "." });
    let root = project.unwrap_or(usual);
    let not_compared = |why: String| Configuration::NotCompared { saved: saved.clone(), why };
    let Some(hash) = &saved else { return not_compared("the backup does not say which it was".to_string()) };
    let files = match iron_config::load(root) {
        Ok(files) => files,
        Err(_) => return not_compared(format!("no project in {}; name it with --project DIR", plain(root))),
    };
    let checked = iron_config::check(&files);
    if !checked.report.is_valid() {
        return not_compared(format!("the project in {} has errors; run iron validate there", plain(root)));
    }
    let here = iron_config::config_hash(&checked.project);
    if here == *hash {
        Configuration::Same
    } else {
        Configuration::Differs { saved: hash.clone(), here }
    }
}

pub fn restore(file: &Path, data_dir: Option<&Path>, project: Option<&Path>, tell: &mut dyn FnMut(&str)) -> Result<Restored, Error> {
    Ok(restore_into(file, &Place::choose(data_dir)?, project, tell)?)
}

fn restore_into(file: &Path, place: &Place, project: Option<&Path>, tell: &mut dyn FnMut(&str)) -> Result<Restored, Failure> {
    let dir = &place.dir;
    let manifest = archive::manifest(file).map_err(|e| unusable(file, &e))?;
    refuse_newer(&manifest)?;
    let found = content(dir).while_(|| format!("cannot read {}", plain(dir)))?;
    if found == Content::SomethingElse {
        return Err(Failure::new(format!(
            "{} holds other files and no IRON data, so nothing was changed. Name the right folder with --data-dir",
            plain(dir)
        )));
    }
    if place.belongs_to_someone_else() {
        return Err(Failure::new(format!("{} belongs to another user. Put sudo in front of the command. Nothing was changed", plain(dir))));
    }
    let _held_for_the_old = hold(place, found)?;
    refuse_a_buffer_elsewhere(place)?;
    let owner = place.owner();
    let staging = Staging::open(place, tell)?;
    room_for(manifest.bytes() + ROOM_TO_PREPARE, parent_of(dir), true)?;
    tell(&format!("checking and unpacking {}", size(manifest.bytes())));
    unpack(file, &manifest, &staging)?;
    let at = now();
    let prepared = check_and_prepare(&staging.dir, &manifest, at).map_err(|e| blame_a_full_disk(e, &staging))?;
    let _held_for_the_new = claim(&staging, &manifest)?;
    settle(&staging.dir, owner).while_(|| staging.writing())?;
    let kept_aside = put_in_place(staging, place, found)?;
    let taken_at = Timestamp::from_epoch_ms(manifest.taken_at);
    let age = at.saturating_since(taken_at);
    Ok(Restored {
        site: manifest.site.clone(),
        dir: dir.clone(),
        taken_at,
        kept_aside,
        unacknowledged: prepared.unacknowledged,
        in_manual: prepared.in_manual,
        unfinished_commands: prepared.unfinished_commands,
        unsent_messages: prepared.unsent_messages,
        age: if age.is_positive() {
            format!("{} ago", duration(age))
        } else {
            "this computer's clock is behind it: check the time".to_string()
        },
        configuration: compare_configuration(manifest.config_hash, project, place),
        start_command: if place.of_the_service {
            "sudo systemctl start iron".to_string()
        } else {
            format!("iron server --project YOUR-PROJECT --data-dir {}", plain(dir))
        },
    })
}

fn blame_a_full_disk(trouble: Failure, staging: &Staging) -> Failure {
    match room_for(ROOM_TO_PREPARE, &staging.dir, false) {
        Err(_) => Failure::new(format!("{}: {DISK_FULL}. The backup itself is good", staging.writing())),
        Ok(()) => trouble,
    }
}

fn unpack(file: &Path, manifest: &Manifest, staging: &Staging) -> Result<(), Failure> {
    let mut trouble_here = None;
    let read = archive::read_checked(file, manifest, |name| {
        let make = || {
            if !KNOWN.iter().any(|store| store.file == name) && !super::CERTIFICATES.contains(&name) {
                return Err(io::Error::new(io::ErrorKind::InvalidData, format!("it holds {name:?}, which this iron does not know")));
            }
            let path = staging.dir.join(name);
            if let Some((folder, _)) = name.split_once('/') {
                match make_private_directory(&staging.dir.join(folder)) {
                    Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
                    _ => {}
                }
            }
            owner_only_file().create_new(true).open(path)
        };
        make().inspect_err(|e| trouble_here = Some(e.kind()))
    });
    read.map_err(|e| match e.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::FileTooLarge => Failure::new(format!("{}: {}", staging.writing(), reason(&e))),
        kind if trouble_here == Some(kind) && kind != io::ErrorKind::InvalidData => {
            Failure::new(format!("{}: {}", staging.writing(), reason(&e)))
        }
        _ => unusable(file, &e),
    })
}

fn claim(staging: &Staging, manifest: &Manifest) -> Result<Option<SiteLock>, Failure> {
    let mut lock = SiteLock::take(&staging.dir).ok();
    if let (Some(lock), Some(site), Some(config_hash)) = (&mut lock, &manifest.site, &manifest.config_hash) {
        let run = LastRun { site: site.clone(), config_hash: config_hash.clone(), buffer: PathBuf::from(BUFFER_FILE) };
        lock.record(&run).while_(|| staging.writing())?;
    }
    Ok(lock)
}

fn put_in_place(mut staging: Staging, place: &Place, found: Content) -> Result<Option<PathBuf>, Failure> {
    let dir = &place.dir;
    fs::remove_file(staging.dir.join(HALF_DONE)).and_then(|()| sync_directory(&staging.dir)).while_(|| staging.writing())?;
    let moved = if found == Content::ASite { swap(&staging.dir, dir) } else { fs::rename(&staging.dir, dir) };
    if let Err(e) = moved {
        return Err(Failure::new(format!(
            "this disk cannot swap the old data for the new in one step ({e}), so nothing was changed. \
             Move the old folder away yourself and restore again: {}mv {} {}. If it is itself a mounted disk, restore into a folder on that disk",
            place.sudo(),
            plain(dir),
            plain(&suffixed(dir, ".old"))
        )));
    }
    staging.keep = true;
    let done = |e: Failure| Failure::new(format!("the restore is done, but one thing is left: {e}"));
    let synced = || sync_directory(parent_of(dir)).while_(|| format!("cannot confirm that {} is on the disk", plain(dir)));
    synced().map_err(done)?;
    if found != Content::ASite {
        return Ok(None);
    }
    let kept = set_aside(&staging.dir, place).map_err(done)?;
    synced().map_err(done)?;
    Ok(Some(kept))
}
