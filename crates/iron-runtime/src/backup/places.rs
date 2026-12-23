use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::trust::{am_root, Owner};
use super::{plain, reason, Failure, KNOWN};
use crate::dev::{DEV_DIR, GITIGNORE};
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
        let from_environment = variable(DATA_DIR_VARIABLE).map(PathBuf::from);
        let installed = Path::new(SERVICE_UNIT).exists();
        let of_this_project = || {
            let here = std::env::current_dir().ok()?;
            (!installed && from_environment.is_none() && is_a_project(&here)).then(|| here.join(DEV_DIR))
        };
        let named = given.map(Path::to_path_buf).or_else(of_this_project);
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

    pub fn next_owner(&self) -> Option<Owner> {
        let service = self.of_the_service.then(|| Owner::named(SERVICE_USER)).flatten();
        service.or_else(|| Owner::of(&self.dir)).or_else(|| Owner::of(parent_of(&self.dir)))
    }

    pub fn belongs_to_someone_else(&self) -> bool {
        !am_root() && Owner::of(&self.dir).is_some_and(|owner| owner.uid != nix::unistd::geteuid().as_raw())
    }

    pub fn project_around_it(&self) -> Option<&Path> {
        let project = self.dir.parent().filter(|parent| is_a_project(parent))?;
        (self.dir.file_name()? == DEV_DIR).then_some(project)
    }

    pub fn what_it_is(&self) -> String {
        let simulated = if self.project_around_it().is_some() { ", simulated by iron dev, not a real site" } else { "" };
        format!("{}{simulated}", plain(&self.dir))
    }

    pub fn how_to_start(&self) -> String {
        match self.project_around_it() {
            _ if self.of_the_service => "sudo systemctl start iron".to_string(),
            Some(project) if std::env::current_dir().and_then(fs::canonicalize).is_ok_and(|here| here == project) => "iron dev".to_string(),
            Some(project) => format!("iron dev --project {}", plain(project)),
            None => format!("iron server --project YOUR-PROJECT --data-dir {}", plain(&self.dir)),
        }
    }
}

fn is_a_project(dir: &Path) -> bool {
    dir.join("config").is_dir()
}

fn beside_its_parent(dir: &Path) -> Result<PathBuf, Failure> {
    let missing = || Failure::new(format!("{} cannot be made: the folder it belongs in does not exist", plain(dir)));
    let name = dir.file_name().ok_or_else(missing)?;
    Ok(parent_of(dir).canonicalize().map_err(|_| missing())?.join(name))
}

pub fn parent_of(path: &Path) -> &Path {
    path.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or(Path::new("."))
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
    let only_the_ignore_file = names.len() == 1 && names[0] == GITIGNORE;
    Ok(match (names.is_empty(), only_the_ignore_file || names.iter().any(ours)) {
        (true, _) => Content::Nothing,
        (_, true) => Content::ASite,
        (_, false) => Content::SomethingElse,
    })
}
