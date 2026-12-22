use std::io;
use std::path::Path;

use iron_config::file_hash;
use iron_config::mimic::{self, MimicName};
use iron_config::staged::Staged;

pub enum Failure {
    Stale(Option<String>),
    Io(io::Error),
}

impl From<io::Error> for Failure {
    fn from(e: io::Error) -> Failure {
        Failure::Io(e)
    }
}

pub fn replace(project: &Path, mimic: &MimicName, text: &str, base: Option<&str>) -> Result<(), Failure> {
    let dir = project.join(mimic::DIR);
    std::fs::create_dir_all(&dir)?;
    let target = dir.join(format!("{}.svg", mimic.as_str()));
    let staged = Staged::write(&target, text)?;
    let on_disk = match std::fs::read_to_string(&target) {
        Ok(text) => Some(file_hash(&text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    if on_disk.as_deref() != base {
        return Err(Failure::Stale(on_disk));
    }
    Ok(staged.place()?)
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
