use std::collections::hash_map::RandomState;
use std::fs::{File, OpenOptions};
use std::hash::BuildHasher;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use iron_config::file_hash;
use iron_config::mimic::{self, MimicName};

pub enum Failure {
    Stale(Option<String>),
    Io(io::Error),
}

impl From<io::Error> for Failure {
    fn from(e: io::Error) -> Failure {
        Failure::Io(e)
    }
}

struct Staged(Option<PathBuf>);

impl Drop for Staged {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub fn replace(project: &Path, mimic: &MimicName, text: &str, base: Option<&str>) -> Result<(), Failure> {
    let dir = project.join(mimic::DIR);
    std::fs::create_dir_all(&dir)?;
    let target = dir.join(format!("{}.svg", mimic.as_str()));
    let suffix = RandomState::new().hash_one(std::process::id());
    let temporary = dir.join(format!(".{}.svg.{suffix:016x}.tmp", mimic.as_str()));
    let mut file = OpenOptions::new().write(true).create_new(true).open(&temporary)?;
    let mut staged = Staged(Some(temporary.clone()));
    keep_permissions(&target, &file)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    let on_disk = match std::fs::read_to_string(&target) {
        Ok(text) => Some(file_hash(&text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    if on_disk.as_deref() != base {
        return Err(Failure::Stale(on_disk));
    }
    std::fs::rename(&temporary, &target)?;
    staged.0 = None;
    Ok(())
}

fn keep_permissions(target: &Path, file: &File) -> io::Result<()> {
    match std::fs::metadata(target) {
        Ok(existing) => file.set_permissions(existing.permissions()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_testkit::dir::TempDir;

    #[test]
    fn req_api_026_a_file_changed_on_disk_before_the_rename_is_stale_and_nothing_is_left() {
        let root = TempDir::new("replace-stale");
        let mimic = MimicName::parse("plant").unwrap();
        let dir = root.join(mimic::DIR);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("plant.svg"), "changed by another program").unwrap();
        let read_with = file_hash("as the editor read it");
        assert!(matches!(replace(root.path(), &mimic, "edited", Some(&read_with)), Err(Failure::Stale(Some(_)))));
        assert_eq!(std::fs::read_to_string(dir.join("plant.svg")).unwrap(), "changed by another program");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "the temporary file is removed");
        assert!(matches!(replace(root.path(), &mimic, "edited", None), Err(Failure::Stale(Some(_)))));
        let now = file_hash("changed by another program");
        assert!(replace(root.path(), &mimic, "edited", Some(&now)).is_ok());
        assert_eq!(std::fs::read_to_string(dir.join("plant.svg")).unwrap(), "edited");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    }

    #[test]
    fn req_api_026_the_staged_temporary_file_is_never_read_as_configuration() {
        let root = TempDir::new("replace-staged");
        std::fs::create_dir_all(root.join("config/tags")).unwrap();
        let dir = root.join(mimic::DIR);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("plant.svg"), "drawn").unwrap();
        std::fs::write(dir.join(".plant.svg.0123456789abcdef.tmp"), "half written").unwrap();
        let files = iron_config::load(root.path()).unwrap();
        assert_eq!(files.keys().collect::<Vec<_>>(), ["config/mimics/plant.svg"]);
    }
}
