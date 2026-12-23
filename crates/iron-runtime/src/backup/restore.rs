use std::fmt;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use iron_command::Journal;
use iron_config::diag::plural;
use iron_domain::history::{Keep, Retention};
use iron_domain::time::Timestamp;
use iron_notify::text::{duration, utc};
use iron_sqlite::{owner_only_file, Profile};

use super::archive::{self, Manifest};
use super::places::{content, parent_of, Content, Place, SERVICE_PROJECT};
use super::trust::{am_root, open_regular, refuse_a_folder_others_can_change, started_by_root, ActingAs, Owner};
use super::{
    is_a_certificate, make_private_directory, now, plain, reason, rename_to_a_free_name, room_for, size, suffixed, swap, sync_directory,
    Failure, While, DISK_FULL, KNOWN,
};
use crate::commands::COMMAND_JOURNAL_FILE;
use crate::dev::ignore_in_git;
use crate::site_lock::{Held, LastRun, SiteLock};
use crate::{short_hash, variable, Error, BUFFER_FILE, BUFFER_PATH_VARIABLE, HISTORIAN_FILE, JOURNAL_FILE, NOTIFY_FILE};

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
pub enum Buffer {
    InPlace,
    MarksNoGap,
    Elsewhere { waiting: usize, at: PathBuf, command: String },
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
    pub buffer: Buffer,
    pub deleted_at_the_start: Vec<(&'static str, Keep)>,
    belongs_to: Option<String>,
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
        if let Some(owner) = &self.belongs_to {
            writeln!(f, "   it belongs to {owner}")?;
        }
        match &self.buffer {
            Buffer::InPlace => {
                writeln!(f, "   what happened after the backup is not in it: the history shows a gap from then until the start")?;
            }
            Buffer::MarksNoGap => writeln!(
                f,
                "⚠️  what happened after the backup is not in it, and the history will not mark that gap: the backup holds no buffer that says where it begins"
            )?,
            Buffer::Elsewhere { waiting, at, command } => {
                let values = plural(*waiting, "waiting message");
                writeln!(f, "⚠️  one step is left: this site keeps its buffer in {}, and {values} are not in place yet", plain(at))?;
                writeln!(f, "   before you start, type: {command}")?;
                writeln!(f, "   without it they are lost, and the history does not mark the gap since the backup")?;
            }
        }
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
        writeln!(
            f,
            "   a rule switched to manual or back after the backup is not remembered; cooldowns count from the last command in the backup"
        )?;
        if !self.deleted_at_the_start.is_empty() {
            let periods: Vec<String> = self.deleted_at_the_start.iter().map(|(key, keep)| format!("{key} {}", keep.text())).collect();
            writeln!(f, "⚠️  the start deletes history older than it is kept: {}", periods.join(", "))?;
            writeln!(f, "   to keep it, first write longer periods under `retention:` in config/historian.yaml")?;
        }
        match &self.configuration {
            Configuration::Same => writeln!(f, "   the configuration here is the one the backup was taken under")?,
            Configuration::Differs { saved, here } => writeln!(
                f,
                "⚠️  the configuration here is {}, the backup was taken under {}. The backup does not hold it: check out the matching commit in Git, or start if the change is meant",
                short_hash(here),
                short_hash(saved)
            )?,
            Configuration::NotCompared { saved, why } => writeln!(
                f,
                "⚠️  the backup does not hold the configuration{}; it was not compared: {why}",
                saved.as_deref().map(|hash| format!(" (it was {})", short_hash(hash))).unwrap_or_default()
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
        Ok(lock) => Ok(Some(lock)),
        Err(Held::ByAnother) => {
            Err(Failure::new(format!("a site is running on {shown}. Stop it first: {}. Nothing was changed", place.how_to_stop())))
        }
        Err(Held::Unsupported(why) | Held::Failed(why)) => {
            Err(Failure::new(format!("cannot tell whether a site is running on {shown}: {why}. Nothing was changed")))
        }
    }
}

fn refuse_a_buffer_elsewhere(place: &Place, manifest: &Manifest) -> Result<(), Failure> {
    let recorded = LastRun::read(&place.dir).map(|run| run.buffer);
    let elsewhere = variable(BUFFER_PATH_VARIABLE)
        .map(PathBuf::from)
        .into_iter()
        .chain(recorded)
        .chain(manifest.buffer_was_at.as_ref().map(PathBuf::from))
        .map(|path| place.dir.join(path))
        .filter(|path| path.parent().and_then(|parent| parent.canonicalize().ok()).is_some_and(|parent| parent != place.dir))
        .flat_map(|path| ["", "-wal", "-shm"].map(|suffix| suffixed(&path, suffix)))
        .find(|path| fs::symlink_metadata(path).is_ok());
    match elsewhere {
        Some(path) => Err(Failure::new(format!(
            "this site keeps its buffer in {}, outside the data directory ({BUFFER_PATH_VARIABLE}), and an old buffer does not fit a restored history. \
             Move that file away, then restore again. Nothing was changed",
            plain(&path)
        ))),
        None => Ok(()),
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
        if place.project_around_it().is_some() {
            ignore_in_git(&staging.dir);
            let _as_owner = ActingAs::owner_of(&place.dir)?;
            ignore_in_git(&place.dir);
        }
        File::create_new(staging.dir.join(HALF_DONE))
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
            let _ = File::create_new(self.dir.join(HALF_DONE));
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
    waiting_in_the_buffer: usize,
    marks_the_gap: bool,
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
    let (mut waiting_in_the_buffer, mut marks_the_gap) = (0, false);
    if manifest.files.contains_key(BUFFER_FILE) {
        let opened = iron_edge::store::Store::open(&dir.join(BUFFER_FILE), at).map_err(|e| broken(BUFFER_FILE, &e))?;
        if opened.quarantined.is_some() {
            return Err(broken(BUFFER_FILE, &"it holds something this iron cannot read"));
        }
        waiting_in_the_buffer = opened.recovered.image.entries.len();
        marks_the_gap = opened.recovered.covered_until.is_some();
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
        waiting_in_the_buffer,
        marks_the_gap,
    })
}

fn settle(dir: &Path, owner: Option<Owner>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            settle(&path, owner)?;
        } else {
            let file = open_regular(&path)?;
            file.sync_all()?;
            owner.map_or(Ok(()), |owner| owner.take(&file))?;
        }
    }
    sync_directory(dir)?;
    owner.map_or(Ok(()), |owner| owner.take(&File::open(dir)?))
}

fn how_to_place_the_buffer(at: &Path, place: &Place, owner: Option<Owner>) -> String {
    let sudo = if started_by_root() { "sudo " } else { "" };
    let folder = parent_of(at);
    let missing_folder = if folder.is_dir() {
        String::new()
    } else {
        let owned = owner.map(|owner| format!("-o {} -g {} ", owner.uid, owner.gid)).unwrap_or_default();
        format!("{sudo}install -d -m 700 {owned}{} && ", plain(folder))
    };
    format!("{missing_folder}{sudo}mv {} {}", plain(&place.dir.join(BUFFER_FILE)), plain(at))
}

fn compare_configuration(saved: Option<String>, project: Option<&Path>, place: &Place) -> (Configuration, Retention) {
    let usual = if place.of_the_service { Path::new(SERVICE_PROJECT) } else { place.project_around_it().unwrap_or(Path::new(".")) };
    let root = project.unwrap_or(usual);
    let not_compared = |why: String| (Configuration::NotCompared { saved: saved.clone(), why }, Retention::default());
    let files = match iron_config::load(root) {
        Ok(files) => files,
        Err(_) => return not_compared(format!("no project in {}; name it with --project DIR", plain(root))),
    };
    let checked = iron_config::check(&files);
    if !checked.report.is_valid() {
        return not_compared(format!("the project in {} has errors; run iron validate there", plain(root)));
    }
    let here = iron_config::config_hash(&checked.project);
    let compared = match saved {
        None => Configuration::NotCompared { saved: None, why: "the backup does not say which it was".to_string() },
        Some(saved) if saved == here => Configuration::Same,
        Some(saved) => Configuration::Differs { saved, here },
    };
    (compared, checked.project.historian)
}

pub fn restore(file: &Path, data_dir: Option<&Path>, project: Option<&Path>, tell: &mut dyn FnMut(&str)) -> Result<Restored, Error> {
    Ok(restore_into(file, &Place::choose(data_dir)?, project, tell)?)
}

fn open_backup(file: &Path) -> Result<File, Failure> {
    let shown = plain(file);
    match fs::metadata(file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound && !parent_of(file).is_dir() => Err(Failure::new(format!(
            "the folder {} does not exist. If it is on a USB stick, plug the stick in and mount it first; `lsblk` shows where it is. Nothing was changed",
            plain(parent_of(file))
        ))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            Err(Failure::new(format!("cannot read {shown}: there is no such file. Nothing was changed")))
        }
        Ok(found) if found.is_dir() => {
            Err(Failure::new(format!("{shown} is a folder. Name the backup file in it, for example {}/farm.tar. Nothing was changed", shown.trim_end_matches('/'))))
        }
        Ok(found) if !found.is_file() => Err(Failure::new(format!("{shown} is not a plain file. Nothing was changed"))),
        _ => File::open(file).map_err(|e| unusable(file, &e)),
    }
}

struct Hands {
    old_owner: Option<Owner>,
    next_owner: Option<Owner>,
    _as_the_folders_owner: Option<ActingAs>,
}

fn choose_hands(place: &Place) -> Result<Hands, Failure> {
    let old_owner = Owner::of(&place.dir);
    let next_owner = place.next_owner().filter(|_| am_root());
    let folder = parent_of(&place.dir);
    let folder_owner = Owner::of(folder).filter(|owner| am_root() && owner.uid != 0);
    if let (Some(folder_owner), Some(next)) = (folder_owner, next_owner) {
        if folder_owner.uid != next.uid {
            return Err(Failure::new(format!(
                "{} is for {}, but the folder around it belongs to {}, who could change the data on its way. Give both to one user, then restore again. Nothing was changed",
                plain(&place.dir),
                next.name(),
                folder_owner.name()
            )));
        }
    }
    let acting = ActingAs::owner(folder_owner)?;
    refuse_a_folder_others_can_change(folder)?;
    Ok(Hands { old_owner, next_owner, _as_the_folders_owner: acting })
}

fn restore_into(file: &Path, place: &Place, project: Option<&Path>, tell: &mut dyn FnMut(&str)) -> Result<Restored, Failure> {
    let dir = &place.dir;
    let archive = open_backup(file)?;
    let manifest = archive::manifest(&archive).map_err(|e| unusable(file, &e))?;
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
    let (configuration, retention) = compare_configuration(manifest.config_hash.clone(), project, place);
    let hands = choose_hands(place)?;
    let _held_for_the_old = {
        let _as_owner = ActingAs::owner(hands.old_owner)?;
        let held = hold(place, found)?;
        refuse_a_buffer_elsewhere(place, &manifest)?;
        held
    };
    let staging = Staging::open(place, tell)?;
    room_for(manifest.bytes().saturating_add(ROOM_TO_PREPARE), parent_of(dir), true)?;
    tell(&format!("checking and unpacking {}", size(manifest.bytes())));
    unpack(file, &archive, &manifest, &staging)?;
    let at = now();
    let prepared = check_and_prepare(&staging.dir, &manifest, at).map_err(|e| blame_a_full_disk(e, &staging))?;
    let deleted_at_the_start = iron_historian::outlived(&staging.dir.join(HISTORIAN_FILE), &retention, at)
        .map_err(|e| Failure::new(format!("{HISTORIAN_FILE} in the backup cannot be used ({e}). Nothing was changed")))?;
    let _held_for_the_new = claim(&staging, &manifest)?;
    settle(&staging.dir, hands.next_owner.filter(|_| am_root())).while_(|| staging.writing())?;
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
        buffer: match &manifest.buffer_was_at {
            Some(at) if manifest.files.contains_key(BUFFER_FILE) => Buffer::Elsewhere {
                waiting: prepared.waiting_in_the_buffer,
                at: PathBuf::from(at),
                command: how_to_place_the_buffer(Path::new(at), place, hands.next_owner),
            },
            _ if prepared.marks_the_gap => Buffer::InPlace,
            _ => Buffer::MarksNoGap,
        },
        deleted_at_the_start,
        belongs_to: hands.next_owner.map(Owner::name),
        age: if age.is_positive() {
            format!("{} ago", duration(age))
        } else {
            "this computer's clock is behind it: check the time".to_string()
        },
        configuration,
        start_command: place.how_to_start(),
    })
}

fn blame_a_full_disk(trouble: Failure, staging: &Staging) -> Failure {
    match room_for(ROOM_TO_PREPARE, &staging.dir, false) {
        Err(_) => Failure::new(format!("{}: {DISK_FULL}. The backup itself is good", staging.writing())),
        Ok(()) => trouble,
    }
}

fn unpack(file: &Path, archive: &File, manifest: &Manifest, staging: &Staging) -> Result<(), Failure> {
    let mut trouble_here = None;
    let read = archive::read_checked(archive, manifest, |name| {
        let make = || {
            if !KNOWN.iter().any(|store| store.file == name) && !is_a_certificate(name) {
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
