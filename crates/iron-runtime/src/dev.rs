use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use iron_core::Files;
use iron_server::api::{self, DevState, Problem};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::{files_hash, interrupted, launch, prepare, raised, Error, Options, Rejected, Site};

pub const POLL: Duration = Duration::from_millis(250);
pub const DEV_DIR: &str = ".iron";
pub const IGNORE_EVERYTHING: &str = "*\n";
pub const SCENARIO_HINT: &str = "--scenario is not implemented yet: scenarios run with `iron test --sim`, and `iron dev` plays the tags' own `simulate:` generators; override one tag with --set TAG=GENERATOR";
pub const PLANT_HINT: &str =
    "--plant is not implemented yet: it needs the NATS transport binding; `iron dev` runs the whole site in one process";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Applied { generation: u64, took: Duration },
    Rejected(Rejected),
    Restored,
}

pub type Events = Arc<dyn Fn(&Event) + Send + Sync>;

pub struct Dev {
    pub address: SocketAddr,
    pub data_dir: PathBuf,
    pub site: String,
    pub buffer: crate::BufferStore,
    pub warnings: Vec<String>,
    status: watch::Receiver<DevState>,
    stop: watch::Sender<bool>,
    task: JoinHandle<Result<(), Error>>,
}

impl Dev {
    #[must_use]
    pub fn status(&self) -> DevState {
        self.status.borrow().clone()
    }

    pub async fn shutdown(self) -> Result<(), Error> {
        self.stop.send_replace(true);
        self.task.await.map_err(|e| Error::Stopped(e.to_string()))?
    }

    pub async fn until<F: Future<Output = ()>>(mut self, signal: F) -> Result<(), Error> {
        tokio::select! {
            () = signal => self.shutdown().await,
            finished = &mut self.task => finished.map_err(|e| Error::Stopped(e.to_string()))?,
        }
    }
}

#[must_use]
pub fn default_data_dir(project: &Path) -> PathBuf {
    project.join(DEV_DIR)
}

fn scan(project: &Path) -> Result<Files, String> {
    iron_core::project::load(project).map_err(|e| e.to_string())
}

fn fingerprint(scanned: &Result<Files, String>) -> String {
    match scanned {
        Ok(files) => files_hash(files),
        Err(message) => format!("unreadable: {message}"),
    }
}

fn problem(rejected: &Rejected) -> Problem {
    match rejected {
        Rejected::Invalid(report) => Problem::Invalid(report.clone()),
        Rejected::Refused(message) => Problem::Refused(message.clone()),
    }
}

fn ignore_in_git(dir: &Path) {
    let ignore = dir.join(".gitignore");
    if !ignore.exists() {
        let _ = std::fs::write(ignore, IGNORE_EVERYTHING);
    }
}

pub async fn start(mut options: Options, events: Events) -> Result<Dev, Error> {
    options.sim = true;
    let chosen = options.data_dir.is_none();
    if chosen {
        options.data_dir = Some(default_data_dir(&options.project));
    }
    let files = scan(&options.project).map_err(Error::Refused)?;
    let (project, hash) = prepare(&options, &files)?;
    let listener = api::listen(options.listen).await.map_err(|e| Error::Refused(e.to_string()))?;
    let master = listener.into_std().map_err(|e| Error::Refused(format!("cannot keep the listener: {e}")))?;
    let (status, watching) = watch::channel(DevState::applied(1, &hash));
    let site = launch(&options, project, &hash, own(&master)?, Some(watching.clone())).await?;
    if chosen {
        ignore_in_git(&site.data_dir);
    }
    let (stop, stopping) = watch::channel(false);
    let dev = Dev {
        address: site.address,
        data_dir: site.data_dir.clone(),
        site: site.site.clone(),
        buffer: site.buffer.clone(),
        warnings: site.warnings.clone(),
        status: watching,
        stop,
        task: tokio::spawn(supervise(Supervised { site, master, options, status, running: hash, events }, stopping)),
    };
    Ok(dev)
}

fn own(master: &std::net::TcpListener) -> Result<tokio::net::TcpListener, Error> {
    master.try_clone().and_then(tokio::net::TcpListener::from_std).map_err(|e| Error::Refused(format!("cannot reuse the listener: {e}")))
}

struct Supervised {
    site: Site,
    master: std::net::TcpListener,
    options: Options,
    status: watch::Sender<DevState>,
    running: String,
    events: Events,
}

async fn supervise(supervised: Supervised, stopping: watch::Receiver<bool>) -> Result<(), Error> {
    let Supervised { mut site, master, options, status, mut running, events } = supervised;
    let mut seen = running.clone();
    let mut settled = true;
    let mut every = tokio::time::interval(POLL);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            () = raised(stopping.clone()) => return site.shutdown().await,
            finished = &mut site.task => return finished.map_err(|e| Error::Stopped(e.to_string()))?,
            _ = every.tick() => {}
        }
        let project = options.project.clone();
        let scanned = tokio::task::spawn_blocking(move || scan(&project)).await.unwrap_or_else(|e| Err(e.to_string()));
        let now = fingerprint(&scanned);
        if now != seen {
            seen = now;
            settled = false;
            continue;
        }
        if std::mem::replace(&mut settled, true) {
            continue;
        }
        let files = match scanned {
            Ok(files) => files,
            Err(message) => {
                let rejected = Rejected::Refused(message);
                status.send_modify(|s| s.problem = Some(problem(&rejected)));
                events(&Event::Rejected(rejected));
                continue;
            }
        };
        if seen == running {
            if status.send_if_modified(|s| s.problem.take().is_some()) {
                events(&Event::Restored);
            }
            continue;
        }
        let (project, hash) = match prepare(&options, &files) {
            Ok(prepared) => prepared,
            Err(rejected) => {
                status.send_modify(|s| s.problem = Some(problem(&rejected)));
                events(&Event::Rejected(rejected));
                continue;
            }
        };
        let began = Instant::now();
        site.stop_with(api::SERVICE_RESTART).await?;
        let generation = status.borrow().generation + 1;
        status.send_replace(DevState::applied(generation, &hash));
        site = launch(&options, project, &hash, own(&master)?, Some(status.subscribe())).await?;
        running = hash;
        events(&Event::Applied { generation, took: began.elapsed() });
    }
}

pub fn run(options: Options, ready: impl FnOnce(&Dev), events: Events) -> Result<(), Error> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| Error::Refused(format!("cannot start the async runtime: {e}")))?;
    runtime.block_on(async move {
        let dev = start(options, events).await?;
        ready(&dev);
        dev.until(interrupted()).await
    })
}
