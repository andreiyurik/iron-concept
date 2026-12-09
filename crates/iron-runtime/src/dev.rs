use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iron_config::model::Project;
use iron_config::Files;
use iron_domain::report::quoted;
use iron_server::api::{self, DevState, Problem};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::{interrupted, launch, prepare, raised, Error, Options, Rejected, Site, BUFFER_FILE};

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
    Unchanged,
}

pub type Events = Arc<dyn Fn(&Event) + Send + Sync>;

pub type Starting = Pin<Box<dyn Future<Output = Result<Site, Error>> + Send>>;

pub type Launch = Arc<dyn Fn(Options, Project, String, tokio::net::TcpListener, watch::Receiver<DevState>) -> Starting + Send + Sync>;

#[must_use]
pub fn site_launcher() -> Launch {
    Arc::new(|options, project, hash, listener, dev| Box::pin(async move { launch(&options, project, &hash, listener, Some(dev)).await }))
}

#[must_use]
pub fn launch_failed(failure: &Error, generation: u64) -> String {
    format!(
        "the configuration validated but did not start: {failure}. Configuration {generation}, the last valid one, was started again. hint: this is a failure of the environment that iron validate cannot see — fix its cause (the data directory, a file, a port) and save again"
    )
}

pub struct Dev {
    pub address: SocketAddr,
    pub data_dir: PathBuf,
    pub site: String,
    pub buffer: crate::BufferStore,
    pub warnings: Vec<String>,
    pub notifying: Option<String>,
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

type Scanned = Result<Files, String>;

fn scan(project: &Path) -> Scanned {
    iron_config::load(project).map_err(|e| e.to_string())
}

#[derive(Debug)]
pub struct Debounce<T> {
    seen: T,
    unchanged_since: Option<Instant>,
}

impl<T: PartialEq + Clone> Debounce<T> {
    #[must_use]
    pub fn settled_on(snapshot: T) -> Self {
        Debounce { seen: snapshot, unchanged_since: None }
    }

    pub fn settles(&mut self, snapshot: &T, read_began: Instant, read_ended: Instant) -> bool {
        if *snapshot != self.seen {
            self.seen = snapshot.clone();
            self.unchanged_since = Some(read_ended);
            return false;
        }
        match self.unchanged_since {
            Some(since) if read_began.saturating_duration_since(since) >= POLL => {
                self.unchanged_since = None;
                true
            }
            _ => false,
        }
    }
}

fn log_rejected(rejected: &Rejected) {
    match rejected {
        Rejected::Invalid(report) => {
            let errors = report.errors();
            log::info!("configuration not applied errors={errors}; the site keeps the last valid configuration");
        }
        Rejected::Refused(message) => {
            log::info!("configuration not applied error={}; the site keeps the last valid configuration", quoted(message));
        }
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

pub async fn start(options: Options, events: Events) -> Result<Dev, Error> {
    start_with(options, events, site_launcher()).await
}

pub async fn start_with(mut options: Options, events: Events, launch: Launch) -> Result<Dev, Error> {
    options.sim = true;
    let chosen = options.data_dir.is_none();
    let dir = options.data_dir.clone().unwrap_or_else(|| default_data_dir(&options.project));
    options.buffer_path = Some(dir.join(BUFFER_FILE));
    options.data_dir = Some(dir);
    let files = scan(&options.project).map_err(Error::Refused)?;
    let (project, hash) = prepare(&options, &files)?;
    let scanned = Ok(files);
    let listener = api::listen(options.listen).await.map_err(|e| Error::Refused(e.to_string()))?;
    let master = listener.into_std().map_err(|e| Error::Refused(format!("cannot keep the listener: {e}")))?;
    let (status, watching) = watch::channel(DevState::applied(1, &hash));
    let site = launch(options.clone(), project.clone(), hash.clone(), own(&master)?, watching.clone()).await?;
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
        notifying: site.notifying.clone(),
        status: watching,
        stop,
        task: tokio::spawn(supervise(
            Supervised { site, master, options, status, good: project, running: hash, scanned, events, launch },
            stopping,
        )),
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
    good: Project,
    running: String,
    scanned: Scanned,
    events: Events,
    launch: Launch,
}

async fn supervise(supervised: Supervised, stopping: watch::Receiver<bool>) -> Result<(), Error> {
    let Supervised { mut site, master, options, status, mut good, mut running, scanned, events, launch } = supervised;
    let mut debounce = Debounce::settled_on(scanned);
    let mut every = tokio::time::interval(POLL);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            () = raised(stopping.clone()) => return site.shutdown().await,
            finished = &mut site.task => return finished.map_err(|e| Error::Stopped(e.to_string()))?,
            _ = every.tick() => {}
        }
        let project = options.project.clone();
        let read = tokio::task::spawn_blocking(move || {
            let began = Instant::now();
            let scanned = scan(&project);
            (scanned, began, Instant::now())
        })
        .await;
        let (scanned, read_began, read_ended) = read.unwrap_or_else(|e| (Err(e.to_string()), Instant::now(), Instant::now()));
        if !debounce.settles(&scanned, read_began, read_ended) {
            continue;
        }
        let files = match scanned {
            Ok(files) => files,
            Err(message) => {
                let rejected = Rejected::Refused(message);
                log_rejected(&rejected);
                status.send_modify(|s| s.problem = Some(problem(&rejected)));
                events(&Event::Rejected(rejected));
                continue;
            }
        };
        let (project, hash) = match prepare(&options, &files) {
            Ok(prepared) => prepared,
            Err(rejected) => {
                log_rejected(&rejected);
                status.send_modify(|s| s.problem = Some(problem(&rejected)));
                events(&Event::Rejected(rejected));
                continue;
            }
        };
        if hash == running {
            good = project;
            if status.send_if_modified(|s| s.problem.take().is_some()) {
                log::info!("configuration files match the running configuration again");
                events(&Event::Restored);
            } else {
                log::info!("saved files change no configuration; nothing reloaded");
                events(&Event::Unchanged);
            }
            continue;
        }
        let began = Instant::now();
        let generation = status.borrow().generation;
        let started = match site.stop_with(api::SERVICE_RESTART).await {
            Ok(()) => launch(options.clone(), project.clone(), hash.clone(), own(&master)?, status.subscribe()).await,
            Err(failure) => Err(failure),
        };
        match started {
            Ok(next) => {
                site = next;
                good = project;
                running = hash;
                status.send_replace(DevState::applied(generation + 1, &running));
                let took = began.elapsed();
                log::info!("configuration applied generation={} took_ms={}", generation + 1, took.as_millis());
                events(&Event::Applied { generation: generation + 1, took });
            }
            Err(failure) => {
                site =
                    launch(options.clone(), good.clone(), running.clone(), own(&master)?, status.subscribe()).await.map_err(|again| {
                        Error::Stopped(format!(
                            "a new configuration did not start ({failure}), and starting the last valid one again failed too: {again}"
                        ))
                    })?;
                log::warn!(
                    "configuration validated but did not start; the last valid one runs again generation={generation} error={}",
                    quoted(&failure.to_string())
                );
                let rejected = Rejected::Refused(launch_failed(&failure, generation));
                status.send_modify(|s| s.problem = Some(problem(&rejected)));
                events(&Event::Rejected(rejected));
            }
        }
    }
}

pub fn run(options: Options, ready: impl FnOnce(&Dev), events: Events) -> Result<(), Error> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| Error::Refused(format!("cannot start the async runtime: {e}")))?;
    runtime.block_on(async move {
        let dev = start(options, events).await?;
        let stop = interrupted();
        ready(&dev);
        dev.until(stop).await
    })
}
