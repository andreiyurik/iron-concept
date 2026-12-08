use crate::validate::Files;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub fn load(root: &Path) -> io::Result<Files> {
    if !root.join("config/tags").is_dir() {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("{} is not an IRON project: config/tags/ not found", root.display())));
    }
    let mut files = Files::new();
    walk(root, &root.join("config"), &mut files)?;
    let scenarios = root.join("test/sim/scenarios");
    if scenarios.is_dir() {
        walk(root, &scenarios, &mut files)?;
    }
    Ok(files)
}

fn walk(root: &Path, dir: &Path, files: &mut Files) -> io::Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(std::fs::DirEntry::path);
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            walk(root, &path, files)?;
        } else if path.extension().is_some_and(|e| e == "yaml" || e == "yml") {
            let rel: Vec<String> =
                path.strip_prefix(root).unwrap_or(&path).components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
            let text = std::fs::read_to_string(&path).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
            files.insert(rel.join("/"), text);
        }
    }
    Ok(())
}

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

pub fn write(root: &Path, files: &Files) -> io::Result<()> {
    let targets = files.keys().map(|rel| inside(root, rel)).collect::<io::Result<Vec<_>>>()?;
    for (path, text) in targets.iter().zip(files.values()) {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| at(dir, e))?;
        }
        std::fs::write(path, text).map_err(|e| at(path, e))?;
    }
    Ok(())
}
