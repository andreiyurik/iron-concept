use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{plain, reason, Failure, KNOWN};
use crate::site_lock::SITE_LOCK_FILE;
use crate::{variable, DATA_DIR_VARIABLE, DEFAULT_DATA_DIR};

pub const SERVICE_DATA_DIR: &str = "/var/lib/iron";
pub const SERVICE_PROJECT: &str = "/etc/iron/project";
const SERVICE_UNIT: &str = "/usr/lib/systemd/system/iron.service";
const SERVICE_USER: &str = "iron";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub dir: PathBuf,
    pub of_the_service: bool,
    named: Option<PathBuf>,
}

impl Place {
    pub fn choose(given: Option<&Path>) -> Result<Place, Failure> {
        let named = given.map(Path::to_path_buf);
        let from_environment = variable(DATA_DIR_VARIABLE).map(PathBuf::from);
        let installed = Path::new(SERVICE_UNIT).exists();
        let usual = PathBuf::from(if installed { SERVICE_DATA_DIR } else { DEFAULT_DATA_DIR });
        let dir = named.clone().or(from_environment).unwrap_or(usual);
        let of_the_service = dir == Path::new(SERVICE_DATA_DIR);
        let dir = match fs::canonicalize(&dir) {
            Ok(real) => real,
            Err(e) if e.kind() == io::ErrorKind::NotFound && fs::symlink_metadata(&dir).is_err() => beside_its_parent(&dir)?,
            Err(e) => return Err(Failure::new(format!("cannot open the data directory {}: {}", plain(&dir), reason(&e)))),
        };
        Ok(Place { dir, of_the_service, named })
    }

    pub fn option(&self) -> String {
        self.named.as_ref().map(|dir| format!(" --data-dir {}", plain(dir))).unwrap_or_default()
    }

    pub fn sudo(&self) -> &'static str {
        if self.of_the_service {
            "sudo "
        } else {
            ""
        }
    }

    pub fn how_to_stop(&self) -> &'static str {
        if self.of_the_service {
            "sudo systemctl stop iron"
        } else {
            "press Ctrl-C where it runs"
        }
    }

    pub fn owner(&self) -> Option<(u32, u32)> {
        if !am_root() {
            return None;
        }
        let service = || nix::unistd::User::from_name(SERVICE_USER).ok().flatten().map(|user| (user.uid.as_raw(), user.gid.as_raw()));
        self.of_the_service.then(service).flatten().or_else(|| owner_of(&self.dir))
    }

    pub fn belongs_to_someone_else(&self) -> bool {
        !am_root() && owner_of(&self.dir).is_some_and(|(uid, _)| uid != nix::unistd::geteuid().as_raw())
    }
}

fn beside_its_parent(dir: &Path) -> Result<PathBuf, Failure> {
    let missing = || Failure::new(format!("{} cannot be made: the folder it belongs in does not exist", plain(dir)));
    let name = dir.file_name().ok_or_else(missing)?;
    Ok(parent_of(dir).canonicalize().map_err(|_| missing())?.join(name))
}

pub fn parent_of(path: &Path) -> &Path {
    path.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

pub fn am_root() -> bool {
    nix::unistd::geteuid().is_root()
}

pub fn owner_of(path: &Path) -> Option<(u32, u32)> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).ok().map(|found| (found.uid(), found.gid()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Content {
    Nothing,
    ASite,
    SomethingElse,
}

pub fn content(dir: &Path) -> io::Result<Content> {
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Content::Nothing),
        entries => entries?,
    };
    let names: Vec<String> = entries.map(|e| Ok(e?.file_name().to_string_lossy().into_owned())).collect::<io::Result<_>>()?;
    let ours = |name: &String| name == SITE_LOCK_FILE || KNOWN.iter().any(|store| store.file == name);
    Ok(match (names.is_empty(), names.iter().any(ours)) {
        (true, _) => Content::Nothing,
        (_, true) => Content::ASite,
        (_, false) => Content::SomethingElse,
    })
}
