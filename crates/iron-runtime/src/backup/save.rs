use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use iron_domain::time::Timestamp;
use iron_notify::text::utc;
use iron_sqlite::{owner_only_file, Snapshot};

use super::archive::{self, Manifest, Writer};
use super::places::{am_root, content, parent_of, Content, Place};
use super::{
    make_private_directory, now, plain, reason, rename_to_a_free_name, room_for, short, size, suffixed, sync_directory, Failure,
    KnownStore, While, CERTIFICATES, KNOWN,
};
use crate::site_lock::{LastRun, SITE_LOCK_FILE};
use crate::{Error, BUFFER_FILE};

const UNFINISHED: &str = ".unfinished";
const UNFINISHED_ARCHIVE: &str = "backup.tar";
const UNFINISHED_COPY: &str = "copy.db";
const EXAMPLE_NAME: &str = "iron-backup.tar";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub file: PathBuf,
    pub bytes: u64,
    pub taken_at: Timestamp,
    pub site: Option<String>,
    pub config_hash: Option<String>,
    pub holds: Vec<&'static str>,
    pub without_buffer: bool,
    pub left_out: Vec<String>,
    pub readable_by_others: bool,
    pub on_the_same_disk: bool,
    restore_command: String,
}

impl fmt::Display for Saved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let site = self.site.as_deref().unwrap_or("this site");
        writeln!(f, "✅ {site} is saved in {}", plain(&self.file))?;
        writeln!(f, "   {}, as it was at {}; read back and checked", size(self.bytes), utc(self.taken_at))?;
        writeln!(f, "   it holds {}", self.holds.join(", "))?;
        writeln!(f, "   it does not hold the configuration: config/ is text you keep in Git")?;
        if let Some(hash) = &self.config_hash {
            writeln!(f, "   the site last ran configuration {}", short(hash))?;
        }
        if self.without_buffer {
            writeln!(f, "⚠️  buffer.db was not found, so values not yet in the history are missing from the backup")?;
        }
        if !self.left_out.is_empty() {
            writeln!(f, "⚠️  left out, because IRON does not know them: {}", self.left_out.join(", "))?;
        }
        if self.readable_by_others {
            writeln!(f, "⚠️  this disk cannot hide the file from others, and it holds password hashes: keep the disk in a safe place")?;
        }
        if self.on_the_same_disk {
            writeln!(f, "⚠️  it is on the same disk as the site: copy it to another computer or a USB stick, or it dies with the disk")?;
        }
        write!(f, "to get the site back: {}", self.restore_command)
    }
}

struct Workshop {
    dir: PathBuf,
    _lock: File,
}

impl Workshop {
    fn open(target: &Path) -> Result<Workshop, Failure> {
        let dir = suffixed(target, UNFINISHED);
        let doing = || format!("cannot write in {}", plain(parent_of(target)));
        match make_private_directory(&dir) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e).while_(doing),
            _ => {}
        }
        let lock = File::open(&dir).while_(doing)?;
        if matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock)) {
            return Err(Failure::new(format!("another `iron backup` is writing {} now; wait until it is done", plain(target))));
        }
        let workshop = Workshop { dir, _lock: lock };
        workshop.sweep();
        Ok(workshop)
    }

    fn sweep(&self) {
        for name in [UNFINISHED_ARCHIVE, UNFINISHED_COPY] {
            let _ = fs::remove_file(self.dir.join(name));
        }
    }
}

impl Drop for Workshop {
    fn drop(&mut self) {
        self.sweep();
        let _ = fs::remove_dir(&self.dir);
    }
}

fn check_target(file: &Path, place: &Place, overwrite: bool) -> Result<(), Failure> {
    let shown = plain(file);
    let parent = parent_of(file);
    let folder =
        parent.canonicalize().map_err(|e| Failure::new(format!("cannot write into the folder {}: {}", plain(parent), reason(&e))))?;
    if folder.starts_with(&place.dir) {
        return Err(Failure::new(format!(
            "{shown} is inside the data directory it would save. Choose another folder, best on another disk"
        )));
    }
    let Ok(found) = fs::symlink_metadata(file) else {
        return if file.file_name().is_some() { Ok(()) } else { Err(Failure::new(format!("{shown} is not a file name"))) };
    };
    if found.is_dir() {
        let example = plain(&file.join(EXAMPLE_NAME));
        return Err(Failure::new(format!("{shown} is a folder. Add a file name: {}iron backup {example}", place.sudo())));
    }
    if found.is_symlink() {
        return Err(Failure::new(format!("{shown} is a link to another place. Give the real path, so you know where the backup is")));
    }
    if !found.is_file() {
        return Err(Failure::new(format!("{shown} is not a plain file")));
    }
    if !overwrite {
        return Err(Failure::new(format!(
            "{shown} exists already and was not touched. Choose another name, or add --overwrite to replace it"
        )));
    }
    Ok(())
}

fn no_site_here(place: &Place) -> Failure {
    Failure::new(format!(
        "no site has run in {}, so there is nothing to save. Say where its data is: iron backup FILE --data-dir DIR. \
         The installed service keeps it in /var/lib/iron, `iron dev` in the project's .iron folder",
        plain(&place.dir)
    ))
}

struct Pinned {
    store: &'static KnownStore,
    snapshot: Snapshot,
    bytes: u64,
}

fn identity(dir: &Path) -> io::Result<(u64, u64)> {
    fs::metadata(dir).map(|found| (found.dev(), found.ino()))
}

fn pin_every_store(dir: &Path, buffer: &Path, mut between_pins: impl FnMut()) -> Result<Vec<Pinned>, Failure> {
    let mut pinned = Vec::new();
    for store in &KNOWN {
        let path = if store.file == BUFFER_FILE { buffer.to_path_buf() } else { dir.join(store.file) };
        match fs::metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound && !store.always_there => continue,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err(Failure::new(format!(
                    "{} is missing, so a backup would not hold {}. Nothing was saved",
                    plain(&path),
                    store.holds
                )))
            }
            found => {
                found.while_(|| format!("cannot read {}", plain(&path)))?;
            }
        }
        File::open(&path).while_(|| format!("cannot read {}", plain(&path)))?;
        let doing = || format!("cannot read {}", plain(&path));
        let snapshot = Snapshot::pin(&path).while_(doing)?;
        let bytes = snapshot.bytes().while_(doing)?;
        pinned.push(Pinned { store, snapshot, bytes });
        between_pins();
    }
    Ok(pinned)
}

fn unknown_entries(dir: &Path) -> Vec<String> {
    let expected = |name: &str| {
        let known = |base: &str| base == SITE_LOCK_FILE || KNOWN.iter().any(|store| store.file == base);
        let folder = |name: &str| CERTIFICATES.iter().any(|file| file.split_once('/').is_some_and(|(folder, _)| folder == name));
        let side_file = ["-wal", "-shm", ".lock"].iter().any(|suffix| name.strip_suffix(suffix).is_some_and(known));
        known(name) || side_file || folder(name) || name == ".gitignore"
    };
    let mut names: Vec<String> =
        fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
    names.retain(|name| !expected(name));
    names.sort();
    names
}

fn certificates(dir: &Path) -> Result<Vec<(&'static str, Vec<u8>)>, Failure> {
    let mut found = Vec::new();
    for name in CERTIFICATES {
        match fs::read(dir.join(name)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            read => found.push((name, read.while_(|| format!("cannot read {}", plain(&dir.join(name))))?)),
        }
    }
    Ok(found)
}

fn hand_to_the_person_behind_sudo(file: &Path) {
    let id = |name: &str| std::env::var(name).ok()?.parse::<u32>().ok();
    if let (true, Some(uid), Some(gid)) = (am_root(), id("SUDO_UID"), id("SUDO_GID")) {
        let _ = std::os::unix::fs::chown(file, Some(uid), Some(gid));
    }
}

pub fn save(file: &Path, data_dir: Option<&Path>, overwrite: bool, tell: &mut dyn FnMut(&str)) -> Result<Saved, Error> {
    Ok(save_to(file, &Place::choose(data_dir)?, overwrite, tell)?)
}

fn save_to(file: &Path, place: &Place, overwrite: bool, tell: &mut dyn FnMut(&str)) -> Result<Saved, Failure> {
    let dir = &place.dir;
    let reading = || format!("cannot read the data directory {}", plain(dir));
    if content(dir).while_(reading)? != Content::ASite {
        return Err(no_site_here(place));
    }
    check_target(file, place, overwrite)?;
    let before = identity(dir).while_(reading)?;
    let last_run = LastRun::read(dir);
    let buffer = last_run.as_ref().map_or_else(|| dir.join(BUFFER_FILE), |run| dir.join(&run.buffer));
    let stores = pin_every_store(dir, &buffer, || {})?;
    let taken_at = now();
    if identity(dir).while_(reading)? != before {
        return Err(Failure::new("the data directory was replaced while it was read, by a restore; run the backup again".into()));
    }
    let certificates = certificates(dir)?;
    let mut files: BTreeMap<String, u64> = stores.iter().map(|pinned| (pinned.store.file.to_string(), pinned.bytes)).collect();
    files.extend(certificates.iter().map(|(name, bytes)| ((*name).to_string(), bytes.len() as u64)));
    let manifest = Manifest {
        format: archive::SNAPSHOT_FORMAT,
        iron: env!("CARGO_PKG_VERSION").to_string(),
        config_format: archive::CONFIG_FORMAT,
        config_hash: last_run.as_ref().map(|run| run.config_hash.clone()),
        site: last_run.map(|run| run.site),
        taken_at: taken_at.epoch_ms(),
        files,
    };
    let largest = stores.iter().map(|pinned| pinned.bytes).max().unwrap_or(0);
    let on_the_same_disk = identity(parent_of(file)).is_ok_and(|(disk, _)| disk == before.0);
    room_for(manifest.bytes() + largest, parent_of(file), on_the_same_disk)?;
    tell(&format!("saving {}; the site keeps running", size(manifest.bytes())));
    let holds = stores.iter().map(|pinned| pinned.store.holds).chain((!certificates.is_empty()).then_some("certificates")).collect();
    let without_buffer = !manifest.files.contains_key(BUFFER_FILE);

    let workshop = Workshop::open(file)?;
    let unfinished = workshop.dir.join(UNFINISHED_ARCHIVE);
    let writing = || format!("cannot write the backup into {}", plain(parent_of(file)));
    let archive = owner_only_file().create_new(true).open(&unfinished).while_(writing)?;
    let mut writer = Writer::begin(archive, &manifest).while_(writing)?;
    for Pinned { store, snapshot, bytes } in stores {
        let copy = workshop.dir.join(UNFINISHED_COPY);
        snapshot.copy_checked(&copy).while_(|| format!("cannot copy {}, so nothing was saved", store.file))?;
        drop(snapshot);
        File::open(&copy).and_then(|from| writer.add(store.file, from, bytes)).while_(writing)?;
        fs::remove_file(&copy).while_(writing)?;
    }
    for (name, bytes) in &certificates {
        writer.add(name, bytes.as_slice(), bytes.len() as u64).while_(writing)?;
    }
    writer.finish().while_(writing)?;
    archive::read_checked(&unfinished, &manifest, |_| Ok(io::sink()))
        .while_(|| "the backup did not read back as it was written, so it was thrown away".to_string())?;
    hand_to_the_person_behind_sudo(&unfinished);
    let published = if overwrite { fs::rename(&unfinished, file) } else { rename_to_a_free_name(&unfinished, file) };
    published.and_then(|()| sync_directory(parent_of(file))).while_(writing)?;
    drop(workshop);

    let written = fs::metadata(file).while_(|| format!("cannot read {}", plain(file)))?;
    let shown = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    Ok(Saved {
        restore_command: format!("{}iron restore {}{}", place.sudo(), plain(&shown), place.option()),
        file: shown,
        bytes: written.len(),
        taken_at,
        site: manifest.site,
        config_hash: manifest.config_hash,
        holds,
        without_buffer,
        left_out: unknown_entries(dir),
        readable_by_others: written.mode() & 0o077 != 0,
        on_the_same_disk,
    })
}

#[cfg(test)]
mod tests {
    use iron_sqlite::Profile;
    use iron_testkit::dir::TempDir;
    use iron_testkit::store::{execute, single_i64, texts};

    use super::*;

    #[test]
    fn req_ops_007_022_whatever_is_stored_between_two_pins_the_order_of_the_pins_loses_none_of_it() {
        let dir = TempDir::new("pins");
        for store in &KNOWN {
            iron_sqlite::open(&dir.join(store.file), Profile::RECORD, store.migrations).unwrap();
        }
        let write = |file: &str, sql: String| assert_eq!(execute(&dir.join(file), &sql), 1, "{sql}");
        let everything = i64::try_from(KNOWN.len()).unwrap();
        for n in 1..=everything {
            write("buffer.db", format!("INSERT INTO messages (id, kind, ts) VALUES ({n}, 0, {n})"));
        }
        let mut n = 0;
        let pinned = pin_every_store(&dir, &dir.join(BUFFER_FILE), || {
            n += 1;
            write("historian.db", format!("INSERT INTO samples VALUES (1, {n}, 0, 0, 0)"));
            write("buffer.db", format!("DELETE FROM messages WHERE id = {n}"));
            let command =
                "id, request_id, command, value, issued_at, ttl, deadline, awaits_feedback, config_hash, identity, role, confirmed";
            write(
                "commands.db",
                format!("INSERT INTO commands ({command}) VALUES ('{n}', '{n}', 'c', '1', 0, 0, 0, 0, 'h', 'a', 'operator', 1)"),
            );
            write("alarms.db", format!("INSERT INTO journal (seq, at, kind, annunciate) VALUES ({n}, 0, 'event', 1)"));
            write("notify.db", format!("INSERT OR REPLACE INTO marks VALUES ('last_seq', {n})"));
        })
        .unwrap();
        let copy = |file: &str| dir.join(&format!("copy of {file}"));
        for Pinned { store, snapshot, .. } in pinned {
            snapshot.copy_checked(&copy(store.file)).unwrap();
        }
        let mut held = texts(&copy("buffer.db"), "SELECT CAST(ts AS TEXT) FROM messages");
        held.extend(texts(&copy("historian.db"), "SELECT CAST(ts AS TEXT) FROM samples"));
        let lost: Vec<i64> = (1..=everything).filter(|n| !held.contains(&n.to_string())).collect();
        assert_eq!(lost, Vec::<i64>::new(), "samples in neither the buffer nor the history");
        let entries = single_i64(&copy("alarms.db"), "SELECT count(*) FROM journal");
        assert!(single_i64(&copy("commands.db"), "SELECT count(*) FROM commands") <= entries, "no command is held whose alarm is lost");
        assert!(single_i64(&copy("notify.db"), "SELECT value FROM marks") >= entries, "the queue has seen every entry held");
    }
}
