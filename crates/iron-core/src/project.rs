use crate::package::{takes, LOCK, MANIFEST};
use crate::plc::{decode, is_part_of_a_program, PLC_DIR};
use iron_config::schema::{in_package, CONFIG_DIR, PACKAGES_DIR};
use iron_config::staged::Staged;
use iron_config::Files;
use std::collections::BTreeSet;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub fn load(root: &Path) -> io::Result<Files> {
    let mut files = iron_config::load(root)?;
    let programs = root.join(PLC_DIR);
    if programs.is_dir() {
        add_texts(root, &programs, &is_part_of_a_program, &mut files)?;
    }
    for directory in iron_config::files::packages(root)? {
        add_texts(root, &directory, &|file| in_package(file).is_some(), &mut files)?;
    }
    for file in [LOCK, MANIFEST] {
        match std::fs::read_to_string(root.join(file)) {
            Ok(text) => drop(files.insert(file.to_string(), text)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(at(&root.join(file), e)),
        }
    }
    Ok(files)
}

fn add_texts(root: &Path, dir: &Path, wanted: &dyn Fn(&str) -> bool, files: &mut Files) -> io::Result<()> {
    for entry in std::fs::read_dir(dir).map_err(|e| at(dir, e))? {
        let path = entry?.path();
        if path.is_dir() {
            add_texts(root, &path, wanted, files)?;
            continue;
        }
        let relative = path.strip_prefix(root).unwrap_or(&path).components().map(|c| c.as_os_str().to_string_lossy());
        let relative = relative.collect::<Vec<_>>().join("/");
        if wanted(&relative) {
            let text = if is_program(&relative) {
                decode(&std::fs::read(&path).map_err(|e| at(&path, e))?)
            } else if in_package(&relative).is_some_and(|(_, inner)| !takes(inner)) {
                String::from_utf8_lossy(&std::fs::read(&path).map_err(|e| at(&path, e))?).into_owned()
            } else {
                std::fs::read_to_string(&path).map_err(|e| at(&path, e))?
            };
            files.insert(relative, text);
        }
    }
    Ok(())
}

fn is_program(file: &str) -> bool {
    is_part_of_a_program(in_package(file).map_or(file, |(_, inner)| inner))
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

pub fn write(root: &Path, loaded: &Files, files: &Files) -> io::Result<()> {
    replace(root, loaded, files, &BTreeSet::new())
}

pub fn replace(root: &Path, loaded: &Files, files: &Files, removed: &BTreeSet<String>) -> io::Result<()> {
    let gone = removed.iter().map(|rel| inside(root, rel)).collect::<io::Result<Vec<_>>>()?;
    for rel in removed {
        unchanged_since(root, loaded, rel)?;
    }
    let targets = files.keys().map(|rel| Ok((rel, inside(root, rel)?))).collect::<io::Result<Vec<_>>>()?;
    let mut made = Vec::new();
    let staged = stage(root, &targets, loaded, files, &mut made);
    if staged.is_err() {
        made.iter().rev().for_each(|dir| drop(std::fs::remove_dir(dir)));
    }
    let mut placed: Vec<&str> = Vec::new();
    for ((rel, path), staged) in targets.iter().zip(staged?) {
        staged.place().map_err(|e| {
            let already = if placed.is_empty() { "nothing written".to_string() } else { format!("already written: {}", placed.join(", ")) };
            io::Error::new(e.kind(), format!("{}: {e}; {already}", path.display()))
        })?;
        placed.push(rel);
    }
    for path in gone {
        std::fs::remove_file(&path).map_err(|e| at(&path, e))?;
        let emptied = path.ancestors().skip(1).take_while(|dir| *dir != root).take_while(|dir| std::fs::remove_dir(dir).is_ok());
        emptied.for_each(drop);
    }
    Ok(())
}

fn unchanged_since(root: &Path, loaded: &Files, rel: &str) -> io::Result<()> {
    let path = root.join(rel);
    let on_disk = match std::fs::read(&path) {
        Ok(bytes) if is_program(rel) => Some(decode(&bytes)),
        Ok(bytes) => Some(String::from_utf8_lossy(&bytes).into_owned()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(at(&path, e)),
    };
    if on_disk.as_ref() == loaded.get(rel) {
        return Ok(());
    }
    let why = format!("{rel} changed on disk meanwhile; nothing written: read it again and repeat the change");
    Err(io::Error::new(io::ErrorKind::InvalidData, why))
}

fn stage(root: &Path, targets: &[(&String, PathBuf)], loaded: &Files, files: &Files, made: &mut Vec<PathBuf>) -> io::Result<Vec<Staged>> {
    let mut staged = Vec::with_capacity(targets.len());
    for (rel, path) in targets {
        if let Some(dir) = path.parent() {
            make_dirs(dir, made)?;
        }
        staged.push(Staged::write(path, &files[*rel]).map_err(|e| {
            let why = format!("{}: {e}; nothing written", path.display());
            io::Error::new(e.kind(), why)
        })?);
    }
    let guarded = |rel: &str| rel.starts_with(CONFIG_DIR) || rel.starts_with(PACKAGES_DIR) || is_part_of_a_program(rel);
    for (rel, _) in targets.iter().filter(|(rel, _)| guarded(rel)) {
        unchanged_since(root, loaded, rel)?;
    }
    Ok(staged)
}
