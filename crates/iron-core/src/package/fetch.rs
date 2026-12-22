use super::content::{select, texts, Entry, MAX_BYTES};
use super::source::{Failure, Fetched};
use super::AUTHORS_WORDS;
use std::collections::hash_map::RandomState;
use std::fs::File;
use std::hash::BuildHasher;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SETTINGS: [&str; 9] = [
    "core.hooksPath=/dev/null",
    "core.bigFileThreshold=1m",
    "fetch.recurseSubmodules=false",
    "fetch.unpackLimit=1",
    "gc.auto=0",
    "maintenance.auto=false",
    "transfer.fsckObjects=true",
    "transfer.bundleURI=false",
    "protocol.version=2",
];
const INHERITED: [&str; 8] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_SHALLOW_FILE",
];
const LISTING_BYTES: u64 = 2 * 1024 * 1024;
const POLL: Duration = Duration::from_millis(20);
const SAID_AT_MOST: usize = 400;

#[derive(Clone, Copy)]
pub struct Limits {
    pub bytes: u64,
    pub time: Duration,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { bytes: 64 * 1024 * 1024, time: Duration::from_secs(120) }
    }
}

struct Repository {
    path: PathBuf,
    protocols: &'static str,
}

impl Drop for Repository {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub fn repository(url: &str, protocols: &'static str, at: Option<&str>, limits: Limits) -> Result<Fetched, Failure> {
    let wanted = at.unwrap_or("HEAD");
    if !is_revision(wanted) {
        return Err(format!("--at '{}' is not a tag, a branch, or a full commit id", wanted.escape_debug()).into());
    }
    let repository = Repository::new(protocols)?;
    repository.output(&["init", "--quiet", "--bare", "--template="], LISTING_BYTES)?;
    repository.fetch(url, wanted, limits)?;
    let commit = repository.output(&["rev-parse", "--verify", "--quiet", "FETCH_HEAD^{commit}"], LISTING_BYTES)?;
    let commit = String::from_utf8_lossy(&commit).trim().to_string();
    let listed = repository.output(&["ls-tree", "-r", "-z", "-l", "--full-tree", &commit], LISTING_BYTES)?;
    let entries: Vec<(String, Entry, String)> = listed.split(|b| *b == 0).filter(|line| !line.is_empty()).filter_map(entry).collect();
    let selected = select(&entries.iter().map(|(path, entry, _)| (path.clone(), *entry)).collect::<Vec<_>>())?;
    let objects = entries.iter().filter(|(path, _, _)| selected.files.contains(path));
    let raw = objects.map(|(path, _, object)| Ok((path.clone(), repository.output(&["cat-file", "blob", object], MAX_BYTES)?)));
    let raw = raw.collect::<Result<Vec<_>, String>>()?;
    Ok(Fetched { contents: texts(raw)?, left_out: selected.left_out, commit: Some(commit) })
}

fn is_revision(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        && text.chars().all(|c| c.is_ascii_alphanumeric() || "._-/+".contains(c))
        && !text.contains("..")
}

fn entry(line: &[u8]) -> Option<(String, Entry, String)> {
    let line = String::from_utf8_lossy(line);
    let (about, path) = line.split_once('\t')?;
    let mut about = about.split_whitespace();
    let (mode, _, object, size) = (about.next()?, about.next()?, about.next()?, about.next()?);
    let entry = match mode {
        "100644" | "100755" | "100664" => Entry::File(size.parse().ok()?),
        "120000" => Entry::Link,
        "160000" => Entry::Repository,
        _ => Entry::Other,
    };
    Some((path.to_string(), entry, object.to_string()))
}

impl Repository {
    fn new(protocols: &'static str) -> Result<Repository, String> {
        let path = std::env::temp_dir().join(format!("iron-package-{:016x}", RandomState::new().hash_one(std::process::id())));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Repository { path, protocols })
    }

    fn git(&self, args: &[&str]) -> Command {
        let mut git = Command::new("git");
        INHERITED.iter().for_each(|name| _ = git.env_remove(name));
        SETTINGS.iter().for_each(|setting| _ = git.args(["-c", setting]));
        git.arg("--git-dir").arg(&self.path).args(args).current_dir(&self.path);
        git.env("GIT_ALLOW_PROTOCOL", self.protocols).env("GIT_TERMINAL_PROMPT", "0").env("GIT_NO_REPLACE_OBJECTS", "1");
        git.env("SSH_ASKPASS_REQUIRE", "never");
        if self.protocols == "file" {
            git.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
        }
        git.stdin(Stdio::null());
        git
    }

    fn ssh_that_never_asks(&self) -> String {
        let own = std::env::var("GIT_SSH_COMMAND").ok();
        let configured =
            || self.output(&["config", "--get", "core.sshCommand"], LISTING_BYTES).ok().and_then(|out| String::from_utf8(out).ok());
        let ssh = own.or_else(configured).map(|command| command.trim().to_string()).filter(|command| !command.is_empty());
        format!("{} -o BatchMode=yes", ssh.as_deref().unwrap_or("ssh"))
    }

    fn output(&self, args: &[&str], at_most: u64) -> Result<Vec<u8>, String> {
        let mut git = self.git(args).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(cannot_run)?;
        let mut out = Vec::new();
        let read = git.stdout.take().map_or(Ok(0), |stdout| stdout.take(at_most + 1).read_to_end(&mut out));
        if read.is_err() || out.len() as u64 > at_most {
            let _ = git.kill();
            let _ = git.wait();
            return Err(format!("git {}: the repository holds more than a package can", args[0]));
        }
        let done = git.wait().map_err(cannot_run)?;
        done.success().then_some(out).ok_or_else(|| format!("git {} failed on the fetched repository", args[0]))
    }

    fn fetch(&self, url: &str, wanted: &str, limits: Limits) -> Result<(), String> {
        let said = self.path.join("said");
        let stderr = File::create(&said).map_err(|e| format!("{}: {e}", said.display()))?;
        let args = ["fetch", "--quiet", "--depth=1", "--no-tags", "--no-recurse-submodules", "--no-write-commit-graph", "--", url, wanted];
        let mut git = self.git(&args);
        if self.protocols != "file" {
            git.env("GIT_SSH_COMMAND", self.ssh_that_never_asks());
        }
        let mut git = git.stdout(Stdio::null()).stderr(stderr).spawn().map_err(cannot_run)?;
        let started = Instant::now();
        loop {
            let done = git.try_wait().map_err(cannot_run)?;
            let stopped = if size_of(&self.path) > limits.bytes {
                Some(format!("the repository is larger than {} MiB; keep a package in a repository of its own", limits.bytes >> 20))
            } else if started.elapsed() > limits.time {
                Some(format!("{url} did not answer within {} s", limits.time.as_secs()))
            } else {
                None
            };
            if let Some(why) = stopped {
                let _ = git.kill();
                let _ = git.wait();
                return Err(why);
            }
            if let Some(done) = done {
                let failed =
                    || format!("cannot fetch '{wanted}' from {url}; {AUTHORS_WORDS} Git and the server said: {}", own_words(&said));
                return done.success().then_some(()).ok_or_else(failed);
            }
            std::thread::sleep(POLL);
        }
    }
}

fn cannot_run(e: std::io::Error) -> String {
    format!("cannot run git: {e}; packages from a repository need Git installed")
}

fn own_words(said: &Path) -> String {
    let mut bytes = Vec::new();
    let _ = File::open(said).map(|file| file.take(64 * 1024).read_to_end(&mut bytes));
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with("remote:")).collect();
    let words: String = lines.join(" ").chars().filter(|c| !c.is_control()).take(SAID_AT_MOST).collect();
    if words.is_empty() {
        "git gave no reason".into()
    } else {
        words
    }
}

fn size_of(dir: &Path) -> u64 {
    let entries = std::fs::read_dir(dir).into_iter().flatten().filter_map(Result::ok);
    entries.map(|entry| entry.metadata().map_or(0, |meta| if meta.is_dir() { size_of(&entry.path()) } else { meta.len() })).sum()
}

#[cfg(test)]
mod tests {
    use super::{repository, Failure, Limits};
    use iron_testkit::dir::TempDir;
    use iron_testkit::git::commit_all;
    use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
    use std::time::Duration;

    #[test]
    fn req_pkg_014_a_repository_over_the_size_or_the_time_is_given_up() {
        let dir = TempDir::new("package-fetch");
        std::fs::write(dir.join("package.yaml"), "name: fan\n").unwrap();
        let state = BuildHasherDefault::<DefaultHasher>::default();
        let noise: Vec<u8> = (0..50_000_u32).flat_map(|i| state.hash_one(i).to_le_bytes()).collect();
        std::fs::write(dir.join("manual.pdf"), noise).unwrap();
        commit_all(dir.path(), "one");
        let url = format!("file://{}", dir.path().display());
        let limits = Limits { bytes: 100_000, ..Limits::default() };
        let why = |limits| match repository(&url, "file", None, limits) {
            Err(Failure::Unreachable(why)) => why,
            Err(Failure::Refused(refused)) => format!("{refused:?}"),
            Ok(fetched) => format!("fetched {:?} without {:?}", fetched.contents.keys(), fetched.left_out),
        };
        assert!(why(limits).contains("larger than"), "{}", why(limits));
        assert!(why(Limits { time: Duration::ZERO, ..Limits::default() }).contains("did not answer"));
        assert_eq!(why(Limits::default()), "fetched [\"package.yaml\"] without [\"manual.pdf\"]");
    }
}
