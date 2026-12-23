use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, Write};
use std::path::{Component, Path};

use iron_config::visible::first_invisible;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub const SNAPSHOT_FORMAT: u64 = 1;
pub const CONFIG_FORMAT: u64 = 1;
pub const MANIFEST: &str = "snapshot.json";
pub const CHECKSUMS: &str = "SHA256SUMS";
const LARGEST_TEXT: u64 = 1 << 20;
const CHUNK: usize = 1 << 20;
const LATEST_TIME_MS: i64 = 253_402_300_799_999;
const DAMAGED: io::ErrorKind = io::ErrorKind::InvalidData;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub format: u64,
    pub iron: String,
    pub config_format: u64,
    pub config_hash: Option<String>,
    pub site: Option<String>,
    pub taken_at: i64,
    pub buffer_was_at: Option<String>,
    pub files: BTreeMap<String, u64>,
}

impl Manifest {
    pub fn text(&self) -> String {
        let manifest = json!({
            "format": self.format,
            "iron": self.iron,
            "config_format": self.config_format,
            "config_hash": self.config_hash,
            "site": self.site,
            "taken_at_ms": self.taken_at,
            "buffer_was_at": self.buffer_was_at,
            "files": self.files,
        });
        format!("{manifest:#}\n")
    }

    fn parse(text: &[u8]) -> io::Result<Manifest> {
        let read = || {
            let found: Value = serde_json::from_slice(text).ok()?;
            let optional = |name: &str, fits: fn(&str) -> bool| match &found[name] {
                Value::Null => Some(None),
                Value::String(text) if is_one_visible_line(text) && fits(text) => Some(Some(text.clone())),
                _ => None,
            };
            let files = found["files"].as_object()?.iter().map(|(name, bytes)| Some((name.clone(), bytes.as_u64()?)));
            let files = files.collect::<Option<BTreeMap<String, u64>>>()?;
            files.values().try_fold(0_u64, |sum, bytes| sum.checked_add(*bytes))?;
            Some(Manifest {
                format: found["format"].as_u64()?,
                iron: optional("iron", |_| true)??,
                config_format: found["config_format"].as_u64()?,
                config_hash: optional("config_hash", |hash| hash.chars().all(|c| c.is_ascii_alphanumeric()))?,
                site: optional("site", |_| true)?,
                taken_at: found["taken_at_ms"].as_i64().filter(|at| (0..=LATEST_TIME_MS).contains(at))?,
                buffer_was_at: optional("buffer_was_at", is_a_plain_absolute_path)?,
                files,
            })
        };
        read().ok_or_else(|| damaged(format!("{MANIFEST} cannot be read")))
    }

    pub fn bytes(&self) -> u64 {
        self.files.values().sum()
    }
}

fn is_one_visible_line(text: &str) -> bool {
    !text.contains(['\n', '\t']) && first_invisible(text).is_none()
}

fn is_a_plain_absolute_path(text: &str) -> bool {
    let path = Path::new(text);
    path.is_absolute() && path.file_name().is_some() && !text.ends_with('/') && !path.components().any(|part| part == Component::ParentDir)
}

fn damaged(what: String) -> io::Error {
    io::Error::new(DAMAGED, what)
}

fn hex(digest: Sha256) -> String {
    digest.finalize().iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

struct Hashing<R> {
    inner: R,
    hash: Sha256,
    read: u64,
}

impl<R: Read> Hashing<R> {
    fn new(inner: R) -> Hashing<R> {
        Hashing { inner, hash: Sha256::new(), read: 0 }
    }
}

impl<R: Read> Read for Hashing<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(buffer)?;
        self.hash.update(&buffer[..count]);
        self.read += count as u64;
        Ok(count)
    }
}

pub struct Writer {
    tar: tar::Builder<BufWriter<File>>,
    checksums: String,
    mtime: u64,
}

impl Writer {
    pub fn begin(file: File, manifest: &Manifest) -> io::Result<Writer> {
        let mtime = u64::try_from(manifest.taken_at / 1000).unwrap_or(0);
        let mut writer = Writer { tar: tar::Builder::new(BufWriter::with_capacity(CHUNK, file)), checksums: String::new(), mtime };
        let text = manifest.text();
        writer.add(MANIFEST, text.as_bytes(), text.len() as u64)?;
        Ok(writer)
    }

    pub fn add(&mut self, name: &str, from: impl Read, bytes: u64) -> io::Result<()> {
        let mut header = tar::Header::new_ustar();
        header.set_size(bytes);
        header.set_mode(0o600);
        header.set_mtime(self.mtime);
        let mut from = Hashing::new(BufReader::with_capacity(CHUNK, from).take(bytes));
        self.tar.append_data(&mut header, name, &mut from)?;
        if from.read != bytes {
            return Err(io::Error::other(format!("{name} changed its size while it was copied")));
        }
        let _ = writeln!(self.checksums, "{}  {name}", hex(from.hash));
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<()> {
        let checksums = std::mem::take(&mut self.checksums);
        self.add(CHECKSUMS, checksums.as_bytes(), checksums.len() as u64)?;
        self.tar.into_inner()?.into_inner().map_err(io::IntoInnerError::into_error)?.sync_all()
    }
}

fn entry_name<R: Read>(entry: &tar::Entry<'_, R>) -> io::Result<String> {
    let name = String::from_utf8(entry.path_bytes().into_owned()).map_err(|_| damaged("it holds a name that is not text".into()))?;
    if entry.header().entry_type() != tar::EntryType::Regular {
        return Err(damaged(format!("{name:?} is not a plain file")));
    }
    Ok(name)
}

fn small_text(entry: impl Read, name: &str) -> io::Result<Vec<u8>> {
    let mut text = Vec::new();
    entry.take(LARGEST_TEXT + 1).read_to_end(&mut text)?;
    if text.len() as u64 > LARGEST_TEXT {
        return Err(damaged(format!("{name} is too long")));
    }
    Ok(text)
}

pub fn manifest(mut file: &File) -> io::Result<Manifest> {
    file.rewind()?;
    let mut archive = tar::Archive::new(BufReader::new(file));
    let not_ours = |_| damaged("it does not start like a file made by `iron backup`".into());
    let first = archive.entries()?.next().ok_or_else(|| damaged("it is empty".into()))?.map_err(not_ours)?;
    if entry_name(&first).map_err(not_ours)? != MANIFEST {
        return Err(not_ours(damaged(String::new())));
    }
    Manifest::parse(&small_text(first, MANIFEST)?)
}

pub fn read_checked<W: Write>(mut file: &File, expected: &Manifest, mut sink: impl FnMut(&str) -> io::Result<W>) -> io::Result<()> {
    file.rewind()?;
    let mut archive = tar::Archive::new(BufReader::with_capacity(CHUNK, file));
    let mut found: BTreeMap<String, String> = BTreeMap::new();
    let mut checksums = None;
    for entry in archive.entries()? {
        let entry = entry?;
        let name = entry_name(&entry)?;
        if checksums.is_some() || found.contains_key(&name) {
            return Err(damaged(format!("it holds {name:?} where nothing belongs")));
        }
        let declared = entry.size();
        let mut from = Hashing::new(entry);
        if name == CHECKSUMS {
            checksums = Some(small_text(from, CHECKSUMS)?);
            continue;
        }
        if name == MANIFEST {
            if Manifest::parse(&small_text(&mut from, MANIFEST)?)? != *expected {
                return Err(damaged(format!("{MANIFEST} changed while it was read")));
            }
        } else if expected.files.get(&name) != Some(&declared) {
            return Err(damaged(format!("{name:?} is not what {MANIFEST} announces")));
        } else {
            let mut to = sink(&name)?;
            io::copy(&mut from, &mut to)?;
            to.flush()?;
        }
        if from.read != declared {
            return Err(damaged(format!("{name} is cut short")));
        }
        found.insert(name, hex(from.hash));
    }
    let checksums = checksums.ok_or_else(|| damaged("its end is missing".into()))?;
    let listed: BTreeMap<String, String> = String::from_utf8_lossy(&checksums)
        .lines()
        .filter_map(|line| line.split_once("  ").map(|(sum, name)| (name.to_string(), sum.to_string())))
        .collect();
    if let Some(name) = expected.files.keys().find(|name| !found.contains_key(*name)) {
        return Err(damaged(format!("{name} is missing")));
    }
    if let Some((name, _)) = found.iter().find(|(name, sum)| listed.get(*name) != Some(sum)) {
        return Err(damaged(format!("{name} does not match its checksum")));
    }
    if listed.len() != found.len() {
        return Err(damaged(format!("{CHECKSUMS} names files that are not there")));
    }
    Ok(())
}

pub fn is_damage(e: &io::Error) -> bool {
    matches!(e.kind(), DAMAGED | io::ErrorKind::UnexpectedEof | io::ErrorKind::Other | io::ErrorKind::InvalidInput)
}
