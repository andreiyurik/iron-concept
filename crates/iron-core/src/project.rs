use iron_config::schema::CONFIG_DIR;
use iron_config::Files;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub use iron_config::load;

pub fn create(root: &Path, files: &Files) -> io::Result<()> {
    if root.as_os_str().is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "no project directory given; nothing written"));
    }
    if root.exists() {
        if !root.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} exists and is not a directory; nothing written", root.display()),
            ));
        }
        if std::fs::read_dir(root).map_err(|e| at(root, e))?.next().is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} exists and is not empty; nothing written", root.display()),
            ));
        }
    }
    let mut made = Vec::new();
    let written = write_all(root, files, &mut made);
    if written.is_err() {
        for path in made.iter().rev() {
            let _ = if path.is_dir() { std::fs::remove_dir(path) } else { std::fs::remove_file(path) };
        }
    }
    written
}

fn write_all(root: &Path, files: &Files, made: &mut Vec<PathBuf>) -> io::Result<()> {
    make_dirs(root, made)?;
    for (rel, text) in files {
        let path = root.join(rel);
        if let Some(dir) = path.parent() {
            make_dirs(dir, made)?;
        }
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| at(&path, e))?;
        made.push(path.clone());
        file.write_all(text.as_bytes()).map_err(|e| at(&path, e))?;
    }
    Ok(())
}

fn make_dirs(dir: &Path, made: &mut Vec<PathBuf>) -> io::Result<()> {
    let missing: Vec<&Path> = dir.ancestors().take_while(|d| !d.as_os_str().is_empty() && !d.exists()).collect();
    for d in missing.into_iter().rev() {
        std::fs::create_dir(d).map_err(|e| at(d, e))?;
        made.push(d.to_path_buf());
    }
    Ok(())
}

fn at(path: &Path, e: io::Error) -> io::Error {
    io::Error::new(e.kind(), format!("{}: {e}", path.display()))
}

pub fn inside(root: &Path, rel: &str) -> io::Result<PathBuf> {
    let refused = |why: &str| io::Error::new(io::ErrorKind::InvalidInput, format!("{rel}: {why}; nothing read or written"));
    let plain = !rel.is_empty() && !rel.starts_with('/') && !rel.contains('\\') && !rel.contains(':');
    if !plain || rel.split('/').any(|p| p.is_empty() || p == "." || p == "..") {
        return Err(refused("not a path inside the project"));
    }
    let mut path = root.to_path_buf();
    for part in rel.split('/') {
        path.push(part);
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_symlink() => return Err(refused("passes through a symbolic link")),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            Err(e) => return Err(at(&path, e)),
        }
    }
    Ok(root.join(rel))
}

pub fn write(root: &Path, loaded: &Files, files: &Files) -> io::Result<()> {
    let targets = files.keys().map(|rel| inside(root, rel)).collect::<io::Result<Vec<_>>>()?;
    for (path, rel) in targets.iter().zip(files.keys()).filter(|(_, rel)| rel.starts_with(CONFIG_DIR)) {
        let on_disk = match std::fs::read_to_string(path) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(at(path, e)),
        };
        if on_disk.as_ref() != loaded.get(rel) {
            let why = format!("{rel} changed on disk meanwhile; nothing written: read it again and repeat the change");
            return Err(io::Error::new(io::ErrorKind::InvalidData, why));
        }
    }
    for (path, text) in targets.iter().zip(files.values()) {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| at(dir, e))?;
        }
        std::fs::write(path, text).map_err(|e| at(path, e))?;
    }
    Ok(())
}
