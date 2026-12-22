use std::collections::hash_map::RandomState;
use std::fs::{File, OpenOptions};
use std::hash::BuildHasher;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub struct Staged {
    temporary: PathBuf,
    target: PathBuf,
    placed: bool,
}

impl Staged {
    pub fn write(target: &Path, text: &str) -> io::Result<Staged> {
        let name = target.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_string_lossy();
        let suffix = RandomState::new().hash_one(std::process::id());
        let temporary = target.with_file_name(format!(".{name}.{suffix:016x}.tmp"));
        let kept = writable(target)?;
        let mut file = OpenOptions::new().write(true).create_new(true).open(&temporary)?;
        let staged = Staged { temporary, target: target.to_path_buf(), placed: false };
        if let Some(existing) = kept {
            file.set_permissions(existing.metadata()?.permissions())?;
        }
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        Ok(staged)
    }

    pub fn place(mut self) -> io::Result<()> {
        std::fs::rename(&self.temporary, &self.target)?;
        self.placed = true;
        Ok(())
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if !self.placed {
            let _ = std::fs::remove_file(&self.temporary);
        }
    }
}

fn writable(target: &Path) -> io::Result<Option<File>> {
    match OpenOptions::new().write(true).open(target) {
        Ok(existing) => Ok(Some(existing)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
