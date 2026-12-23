use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use iron_config::visible::one_line;
use iron_domain::time::Timestamp;
use iron_notify::text::utc;
use iron_sqlite::{owner_only_file, Snapshot};

use super::archive::{self, Manifest, Writer};
use super::places::{content, parent_of, Content, Place};
use super::trust::{am_root, as_the_folders_owner, open_regular, refuse_a_folder_others_can_change, ActingAs, Owner};
use super::{
    is_a_certificate, make_private_directory, now, plain, reason, rename_to_a_free_name, room_for, size, sync_directory, Failure,
    KnownStore, While, CERTIFICATE_FOLDERS, KNOWN,
};
use crate::site_lock::{LastRun, SITE_LOCK_FILE};
use crate::{short_hash, Error, BUFFER_FILE};

const UNFINISHED: &str = ".unfinished-";
const LARGEST_CERTIFICATE: u64 = 1 << 20;
const UNFINISHED_ARCHIVE: &str = "backup.tar";
const UNFINISHED_COPY: &str = "copy.db";
const EXAMPLE_NAME: &str = "iron-backup.tar";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub file: PathBuf,
    pub bytes: u64,
    pub taken_at: Timestamp,
    from: String,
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
        let site = self.site.as_deref().map_or("this site".to_string(), one_line);
        writeln!(f, "✅ {site} is saved in {}", plain(&self.file))?;
        writeln!(f, "   it is the data in {}", self.from)?;
        writeln!(f, "   {}, as it was at {}; read back and checked", size(self.bytes), utc(self.taken_at))?;
        writeln!(f, "   it holds {}", self.holds.join(", "))?;
        writeln!(f, "   it does not hold the configuration: config/ is text you keep in Git")?;
        if let Some(hash) = &self.config_hash {
            writeln!(f, "   the site last ran configuration {}", one_line(short_hash(hash)))?;
        }
        if self.without_buffer {
            writeln!(f, "⚠️  buffer.db was not found, so values not yet in the history are missing from the backup")?;
        }
        if !self.left_out.is_empty() {
            writeln!(
                f,
                "⚠️  left out, because IRON does not know them or they are not plain files: {}",
                one_line(&self.left_out.join(", "))
            )?;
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
    fn open(target: &Path, tell: &mut dyn FnMut(&str)) -> Result<Workshop, Failure> {
        let doing = || format!("cannot write in {}", plain(parent_of(target)));
        let mut prefix = target.file_name().unwrap_or_default().to_os_string();
        prefix.push(UNFINISHED);
        clear_what_a_killed_backup_left(target, &prefix, tell)?;
        for attempt in 0_u32.. {
            let mut name = prefix.clone();
            name.push(format!("{}-{attempt}", std::process::id()));
            let dir = parent_of(target).join(name);
            match make_private_directory(&dir) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && attempt < 100 => {}
                made => {
                    made.while_(doing)?;
                    let lock = File::open(&dir).while_(doing)?;
                    let _ = lock.try_lock();
                    return Ok(Workshop { dir, _lock: lock });
                }
            }
        }
        unreachable!("the last attempt returns")
    }
}

impl Drop for Workshop {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn clear_what_a_killed_backup_left(target: &Path, prefix: &std::ffi::OsStr, tell: &mut dyn FnMut(&str)) -> Result<(), Failure> {
    use std::os::unix::ffi::OsStrExt;
    let entries = fs::read_dir(parent_of(target)).into_iter().flatten().flatten();
    for left in entries.filter(|entry| entry.file_name().as_bytes().starts_with(prefix.as_bytes())).map(|entry| entry.path()) {
        let ours = fs::symlink_metadata(&left).is_ok_and(|found| found.is_dir() && found.uid() == nix::unistd::geteuid().as_raw());
        let removed = ours && {
            let lock = File::open(&left).while_(|| format!("cannot open {}", plain(&left)))?;
            if matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock)) {
                return Err(Failure::new(format!("another `iron backup` is writing {} now; wait until it is done", plain(target))));
            }
            fs::remove_dir_all(&left).is_ok()
        };
        if !removed {
            tell(&format!("{} looks like it is left from a backup that was interrupted; delete it if you know it", plain(&left)));
        }
    }
    Ok(())
}

fn check_target(file: &Path, place: &Place, overwrite: bool) -> Result<PathBuf, Failure> {
    let shown = plain(file);
    let parent = parent_of(file);
    let folder = parent.canonicalize().map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => Failure::new(format!(
            "the folder {} does not exist. If it is on a USB stick, plug the stick in and mount it first; `lsblk` shows where it is",
            plain(parent)
        )),
        _ => Failure::new(format!("cannot write into the folder {}: {}", plain(parent), reason(&e))),
    })?;
    if folder.starts_with(&place.dir) {
        return Err(Failure::new(format!(
            "{shown} is inside the data directory it would save. Choose another folder, best on another disk"
        )));
    }
    let target = match file.file_name() {
        Some(name) => folder.join(name),
        None if file.is_dir() => folder,
        None => return Err(Failure::new(format!("{shown} is not a file name"))),
    };
    let Ok(found) = fs::symlink_metadata(&target) else { return Ok(target) };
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
    Ok(target)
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
    snapshot: OwnersSnapshot,
    bytes: u64,
}

struct OwnersSnapshot {
    open: Option<Snapshot>,
    owner: Option<Owner>,
}

impl Drop for OwnersSnapshot {
    fn drop(&mut self) {
        let _as_owner = ActingAs::owner(self.owner);
        self.open.take();
    }
}

impl std::ops::Deref for OwnersSnapshot {
    type Target = Snapshot;

    fn deref(&self) -> &Snapshot {
        self.open.as_ref().expect("a snapshot is open until it is dropped")
    }
}

fn identity(dir: &Path) -> io::Result<(u64, u64)> {
    fs::metadata(dir).map(|found| (found.dev(), found.ino()))
}

fn pin_every_store(dir: &Path, buffer: &Path, owner: Option<Owner>, mut between_pins: impl FnMut()) -> Result<Vec<Pinned>, Failure> {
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
        open_regular(&path).while_(|| format!("cannot read {}", plain(&path)))?;
        let doing = || format!("cannot read {}", plain(&path));
        let snapshot = OwnersSnapshot { open: Some(Snapshot::pin(&path).while_(doing)?), owner };
        let bytes = snapshot.bytes().while_(doing)?;
        pinned.push(Pinned { store, snapshot, bytes });
        between_pins();
    }
    Ok(pinned)
}

fn unknown_entries(dir: &Path, buffer: &Path) -> Vec<String> {
    let expected = |name: &str| {
        let known = |base: &str| base == SITE_LOCK_FILE || dir.join(base) == buffer || KNOWN.iter().any(|store| store.file == base);
        let folder = |name: &str| CERTIFICATE_FOLDERS.contains(&name);
        let side_file = ["-wal", "-shm", ".lock"].iter().any(|suffix| name.strip_suffix(suffix).is_some_and(known));
        known(name) || side_file || folder(name) || name == ".gitignore"
    };
    let mut names: Vec<String> =
        fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
    names.retain(|name| !expected(name));
    names.sort();
    names
}

#[derive(Default)]
struct Certificates {
    files: Vec<(String, Vec<u8>)>,
    left_out: Vec<String>,
}

fn certificates(dir: &Path) -> Result<Certificates, Failure> {
    let mut found = Certificates::default();
    for folder in CERTIFICATE_FOLDERS {
        let reading = || format!("cannot read {}", plain(&dir.join(folder)));
        let entries = match fs::read_dir(dir.join(folder)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            entries => entries.while_(reading)?,
        };
        for entry in entries {
            let entry = entry.while_(reading)?;
            let name = format!("{folder}/{}", entry.file_name().to_string_lossy());
            let plain_and_small = entry.metadata().is_ok_and(|meta| meta.is_file() && meta.len() <= LARGEST_CERTIFICATE);
            if !plain_and_small || !is_a_certificate(&name) || dir.join(&name) != entry.path() {
                found.left_out.push(name);
                continue;
            }
            let mut bytes = Vec::new();
            let reading = || format!("cannot read {}", plain(&entry.path()));
            open_regular(&entry.path()).and_then(|file| file.take(LARGEST_CERTIFICATE).read_to_end(&mut bytes)).while_(reading)?;
            found.files.push((name, bytes));
        }
    }
    found.files.sort();
    found.left_out.sort();
    Ok(found)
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
    let target = check_target(file, place, overwrite)?;
    refuse_a_folder_others_can_change(parent_of(&target))?;
    let owner = Owner::of(dir);
    let as_the_folders_owner = if am_root() { as_the_folders_owner(dir, owner)? } else { None };
    let as_owner = ActingAs::owner(owner)?;
    let before = identity(dir).while_(reading)?;
    let last_run = LastRun::read(dir);
    let buffer = last_run.as_ref().map_or_else(|| dir.join(BUFFER_FILE), |run| dir.join(&run.buffer));
    let stores = pin_every_store(dir, &buffer, owner, || {})?;
    let taken_at = now();
    if identity(dir).while_(reading)? != before {
        return Err(Failure::new("the data directory was replaced while it was read, by a restore; run the backup again".into()));
    }
    let certificates = certificates(dir)?;
    let mut left_out = unknown_entries(dir, &buffer);
    left_out.extend(certificates.left_out);
    drop(as_owner);
    drop(as_the_folders_owner);

    let mut files: BTreeMap<String, u64> = stores.iter().map(|pinned| (pinned.store.file.to_string(), pinned.bytes)).collect();
    files.extend(certificates.files.iter().map(|(name, bytes)| (name.clone(), bytes.len() as u64)));
    let manifest = Manifest {
        format: archive::SNAPSHOT_FORMAT,
        iron: env!("CARGO_PKG_VERSION").to_string(),
        config_format: archive::CONFIG_FORMAT,
        config_hash: last_run.as_ref().map(|run| run.config_hash.clone()),
        site: last_run.map(|run| run.site),
        taken_at: taken_at.epoch_ms(),
        buffer_was_at: (buffer != dir.join(BUFFER_FILE)).then(|| buffer.to_string_lossy().into_owned()),
        files,
    };
    let largest = stores.iter().map(|pinned| pinned.bytes).max().unwrap_or(0);
    let on_the_same_disk = identity(parent_of(&target)).is_ok_and(|(disk, _)| disk == before.0);
    room_for(manifest.bytes().saturating_add(largest), parent_of(&target), on_the_same_disk)?;
    let holds = stores.iter().map(|pinned| pinned.store.holds).chain((!certificates.files.is_empty()).then_some("certificates")).collect();
    let without_buffer = !manifest.files.contains_key(BUFFER_FILE);

    let workshop = Workshop::open(&target, tell)?;
    tell(&format!("saving {}; the site keeps running", size(manifest.bytes())));
    let unfinished = workshop.dir.join(UNFINISHED_ARCHIVE);
    let writing = || format!("cannot write the backup into {}", plain(parent_of(&target)));
    let archive = owner_only_file().read(true).create_new(true).open(&unfinished).while_(writing)?;
    let mut writer = archive.try_clone().and_then(|file| Writer::begin(file, &manifest)).while_(writing)?;
    for Pinned { store, snapshot, bytes } in stores {
        let copy = workshop.dir.join(UNFINISHED_COPY);
        snapshot.copy_checked(&copy).while_(|| format!("cannot copy {}, so nothing was saved", store.file))?;
        drop(snapshot);
        File::open(&copy).and_then(|from| writer.add(store.file, from, bytes)).while_(writing)?;
        fs::remove_file(&copy).while_(writing)?;
    }
    for (name, bytes) in &certificates.files {
        writer.add(name, bytes.as_slice(), bytes.len() as u64).while_(writing)?;
    }
    writer.finish().while_(writing)?;
    read_back_and_publish(&archive, &manifest, &unfinished, &target, overwrite)?;
    drop(workshop);

    let written = archive.metadata().while_(|| format!("cannot read {}", plain(&target)))?;
    Ok(Saved {
        restore_command: format!("{}iron restore {}{}", place.sudo(), plain(&target), place.option()),
        file: target,
        bytes: written.len(),
        taken_at,
        from: place.what_it_is(),
        site: manifest.site,
        config_hash: manifest.config_hash,
        holds,
        without_buffer,
        left_out,
        readable_by_others: written.mode() & 0o077 != 0,
        on_the_same_disk,
    })
}

fn read_back_and_publish(archive: &File, manifest: &Manifest, unfinished: &Path, target: &Path, overwrite: bool) -> Result<(), Failure> {
    archive::read_checked(archive, manifest, |_| Ok(io::sink()))
        .while_(|| "the backup did not read back as it was written, so it was thrown away".to_string())?;
    if let Some(person) = Owner::behind_sudo() {
        let _ = person.take(archive);
    }
    let published = if overwrite { fs::rename(unfinished, target) } else { rename_to_a_free_name(unfinished, target) };
    published
        .and_then(|()| sync_directory(parent_of(target)))
        .while_(|| format!("cannot write the backup into {}", plain(parent_of(target))))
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
        let pinned = pin_every_store(&dir, &dir.join(BUFFER_FILE), None, || {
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

    #[test]
    fn req_ops_020_a_backup_that_does_not_read_back_is_never_published() {
        let dir = TempDir::new("read-back");
        let (unfinished, target) = (dir.join("unfinished.tar"), dir.join("farm.tar"));
        let manifest = Manifest {
            format: archive::SNAPSHOT_FORMAT,
            iron: "0.0.0".to_string(),
            config_format: archive::CONFIG_FORMAT,
            config_hash: None,
            site: None,
            taken_at: 0,
            buffer_was_at: None,
            files: [("tls/cert.pem".to_string(), 4)].into(),
        };
        let file = owner_only_file().read(true).create_new(true).open(&unfinished).unwrap();
        let mut writer = Writer::begin(file.try_clone().unwrap(), &manifest).unwrap();
        writer.add("tls/cert.pem", b"cert".as_slice(), 4).unwrap();
        writer.finish().unwrap();
        let good = fs::read(&unfinished).unwrap();
        let at = good.windows(4).rposition(|bytes| bytes == b"cert").unwrap();
        let mut spoiled = good.clone();
        spoiled[at] ^= 1;
        fs::write(&unfinished, spoiled).unwrap();
        let refused = read_back_and_publish(&file, &manifest, &unfinished, &target, false).unwrap_err();
        assert!(refused.to_string().contains("did not read back"), "{refused}");
        assert!(!target.exists());
        fs::write(&unfinished, good).unwrap();
        read_back_and_publish(&file, &manifest, &unfinished, &target, false).unwrap();
        assert!(target.exists());
    }
}
