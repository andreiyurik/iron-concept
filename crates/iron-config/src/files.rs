use crate::mimic;
use crate::schema::{self, CONFIG_DIR, PACKAGES_DIR, SCENARIOS_DIR, TAGS, TYPES};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

pub type Files = BTreeMap<String, String>;

pub fn load(root: &Path) -> io::Result<Files> {
    let tags = TAGS.location.path();
    if !root.join(tags).is_dir() {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("{} is not an IRON project: {tags} not found", root.display())));
    }
    let mut files = Files::new();
    walk(root, &root.join(CONFIG_DIR), &mut files)?;
    let scenarios = root.join(SCENARIOS_DIR);
    if scenarios.is_dir() {
        walk(root, &scenarios, &mut files)?;
    }
    for package in packages(root)? {
        let types = package.join(TYPES.location.path());
        if types.is_dir() {
            walk(root, &types, &mut files)?;
        }
    }
    Ok(files)
}

pub fn packages(root: &Path) -> io::Result<Vec<PathBuf>> {
    let dir = root.join(PACKAGES_DIR);
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut packages: Vec<PathBuf> = std::fs::read_dir(dir)?.map(|entry| Ok(entry?.path())).collect::<io::Result<_>>()?;
    packages.retain(|path| path.is_dir());
    packages.sort();
    Ok(packages)
}

fn walk(root: &Path, dir: &Path, files: &mut Files) -> io::Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(std::fs::DirEntry::path);
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            walk(root, &path, files)?;
        } else {
            let rel: Vec<String> =
                path.strip_prefix(root).unwrap_or(&path).components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
            let rel = rel.join("/");
            if !(schema::is_yaml(&rel) || mimic::is_mimic_file(&rel)) {
                continue;
            }
            let text = std::fs::read_to_string(&path).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
            files.insert(rel, text);
        }
    }
    Ok(())
}
