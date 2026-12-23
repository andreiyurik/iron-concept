use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iron_config::Files;
use iron_domain::report::quoted;
use iron_server::api::{self, Applied, ApplyNow, ApplyRequest, DevLink, DevState, Problem, Served};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use crate::{interrupted, launch, prepare, raised, run_to_exit, Error, Options, Prepared, Rejected, Site, BUFFER_FILE};

pub const POLL: Duration = Duration::from_millis(250);
pub const APPLY_QUEUE: usize = 8;
pub const DEV_DIR: &str = ".iron";
pub(crate) const GITIGNORE: &str = ".gitignore";
pub const IGNORE_EVERYTHING: &str = "*\n";
pub const SCENARIO_HINT: &str = "--scenario is not implemented yet: scenarios run with `iron test --sim`, and `iron dev` plays the tags' own `simulate:` generators; override one tag with --set TAG=GENERATOR";
pub const PLANT_HINT: &str =
    "--plant is not implemented yet: it needs the NATS transport binding; `iron dev` runs the whole site in one process";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Applied { generation: u64, took: Duration },
    Swapped { generation: u64 },
    Rejected(Rejected),
    Restored,
    Unchanged,
}

pub type Events = Arc<dyn Fn(&Event) + Send + Sync>;

pub type Starting = Pin<Box<dyn Future<Output = Result<Site, Error>> + Send>>;

pub type Launch = Arc<dyn Fn(Options, Prepared, tokio::net::TcpListener, DevLink) -> Starting + Send + Sync>;

#[must_use]
pub fn site_launcher() -> Launch {
    Arc::new(|options, prepared, listener, link| Box::pin(async move { launch(&options, prepared, listener, Some(link)).await }))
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
    pub fingerprint: Option<String>,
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

pub(crate) fn ignore_in_git(dir: &Path) {
    use std::io::Write;
    if let Ok(mut ignore) = std::fs::File::options().write(true).create_new(true).open(dir.join(GITIGNORE)) {
        let _ = ignore.write_all(IGNORE_EVERYTHING.as_bytes());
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
    let prepared = prepare(&options, &files)?;
    let listener = api::listen(options.listen).await.map_err(|e| Error::Refused(e.to_string()))?;
    let master = listener.into_std().map_err(|e| Error::Refused(format!("cannot keep the listener: {e}")))?;
    let (status, watching) = watch::channel(DevState::applied(1, &prepared.hash));
    let (apply, applying) = mpsc::channel(APPLY_QUEUE);
    if let Some(dir) = options.data_dir.as_deref().filter(|_| chosen) {
        crate::prepare_data_dir(dir)?;
        ignore_in_git(dir);
    }
    let site = launch(options.clone(), prepared.clone(), own(&master)?, DevLink { status: watching.clone(), apply: apply.clone() }).await?;
    let (stop, stopping) = watch::channel(false);
    let dev = Dev {
        address: site.address,
        data_dir: site.data_dir.clone(),
        site: site.site.clone(),
        buffer: site.buffer.clone(),
        warnings: site.warnings.clone(),
        notifying: site.notifying.clone(),
        fingerprint: site.fingerprint.clone(),
        status: watching,
        stop,
        task: tokio::spawn(supervise(
            Supervised { site, master, options, status, good: prepared, applied: files, events, launch, apply, applying },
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
    good: Prepared,
    applied: Files,
    events: Events,
    launch: Launch,
    apply: ApplyNow,
    applying: mpsc::Receiver<ApplyRequest>,
}

#[must_use]
pub fn candidate(applied: &Files, on_disk: &Files, file: &str, text: &str) -> Option<Files> {
    (on_disk.get(file).map(String::as_str) == Some(text)).then(|| {
        let mut candidate = applied.clone();
        candidate.insert(file.to_string(), text.to_string());
        candidate
    })
}

enum Written {
    Swap(Box<Prepared>, Files),
    Unchanged(Files),
    Not(Applied),
}

fn written(request: &ApplyRequest, scanned: &Scanned, applied: &Files, options: &Options, good: &Prepared) -> Written {
    let Ok(on_disk) = scanned else { return Written::Not(Applied::NotApplied) };
    let Some(candidate) = candidate(applied, on_disk, &request.file, &request.text) else { return Written::Not(Applied::Superseded) };
    let Ok(prepared) = prepare(options, &candidate) else { return Written::Not(Applied::NotApplied) };
    if prepared.hash == good.hash {
        Written::Unchanged(candidate)
    } else if good.project.only_screens_differ(&prepared.project) {
        Written::Swap(Box::new(prepared), candidate)
    } else {
        Written::Not(Applied::NotApplied)
    }
}

fn still_awaited(request: ApplyRequest) -> Option<ApplyRequest> {
    (!request.answer.is_closed()).then_some(request)
}

fn served(status: &watch::Sender<DevState>) -> Served {
    let now = status.borrow();
    Served { generation: now.generation, config: now.config.clone() }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OnDisk {
    AllApplied,
    MoreToApply,
}

fn swapped(state: &DevState, config: &str, on_disk: OnDisk) -> DevState {
    let problem = match on_disk {
        OnDisk::AllApplied => None,
        OnDisk::MoreToApply => state.problem.clone(),
    };
    DevState { generation: state.generation + 1, config: config.to_string(), problem }
}

fn swap(site: &Site, status: &watch::Sender<DevState>, events: &Events, prepared: &Prepared, on_disk: OnDisk) -> Served {
    let next = swapped(&status.borrow(), &prepared.hash, on_disk);
    let generation = next.generation;
    site.screens.replace(&prepared.project);
    status.send_replace(next);
    log::info!("configuration applied in place generation={generation} changed=screens");
    events(&Event::Swapped { generation });
    Served { generation, config: prepared.hash.clone() }
}

fn link(status: &watch::Sender<DevState>, apply: &ApplyNow) -> DevLink {
    DevLink { status: status.subscribe(), apply: apply.clone() }
}

fn watching_from(applied: &Files) -> Debounce<Scanned> {
    Debounce::settled_on(Ok(applied.clone()))
}

async fn supervise(supervised: Supervised, stopping: watch::Receiver<bool>) -> Result<(), Error> {
    let Supervised { mut site, master, options, status, mut good, mut applied, events, launch, apply, mut applying } = supervised;
    let mut debounce = watching_from(&applied);
    let mut every = tokio::time::interval(POLL);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        let asked = tokio::select! {
            biased;
            () = raised(stopping.clone()) => return site.shutdown().await,
            finished = &mut site.task => return finished.map_err(|e| Error::Stopped(e.to_string()))?,
            Some(request) = applying.recv() => still_awaited(request),
            _ = every.tick() => None,
        };
        let project = options.project.clone();
        let read = tokio::task::spawn_blocking(move || {
            let began = Instant::now();
            let scanned = scan(&project);
            (scanned, began, Instant::now())
        })
        .await;
        let (scanned, read_began, read_ended) = read.unwrap_or_else(|e| (Err(e.to_string()), Instant::now(), Instant::now()));
        if let Some(request) = asked {
            let answer = match written(&request, &scanned, &applied, &options, &good) {
                Written::Swap(prepared, candidate) => {
                    let all = scanned.as_ref().is_ok_and(|on_disk| *on_disk == candidate);
                    let now = swap(&site, &status, &events, &prepared, if all { OnDisk::AllApplied } else { OnDisk::MoreToApply });
                    (good, applied) = (*prepared, candidate);
                    Applied::InPlace(now)
                }
                Written::Unchanged(candidate) => {
                    applied = candidate;
                    Applied::Unchanged(served(&status))
                }
                Written::Not(not) => not,
            };
            if !matches!(answer, Applied::NotApplied | Applied::Superseded) {
                debounce = watching_from(&applied);
            }
            let _ = request.answer.send(answer);
            continue;
        }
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
        let prepared = match prepare(&options, &files) {
            Ok(prepared) => prepared,
            Err(rejected) => {
                log_rejected(&rejected);
                status.send_modify(|s| s.problem = Some(problem(&rejected)));
                events(&Event::Rejected(rejected));
                continue;
            }
        };
        if prepared.hash == good.hash {
            good = prepared;
            applied = files;
            if status.send_if_modified(|s| s.problem.take().is_some()) {
                log::info!("configuration files match the running configuration again");
                events(&Event::Restored);
            } else {
                log::info!("saved files change no configuration; nothing reloaded");
                events(&Event::Unchanged);
            }
            continue;
        }
        if good.project.only_screens_differ(&prepared.project) {
            swap(&site, &status, &events, &prepared, OnDisk::AllApplied);
            (good, applied) = (prepared, files);
            continue;
        }
        let began = Instant::now();
        let generation = status.borrow().generation;
        let started = match site.stop_with(api::SERVICE_RESTART).await {
            Ok(()) => launch(options.clone(), prepared.clone(), own(&master)?, link(&status, &apply)).await,
            Err(failure) => Err(failure),
        };
        match started {
            Ok(next) => {
                site = next;
                good = prepared;
                applied = files;
                status.send_replace(DevState::applied(generation + 1, &good.hash));
                let took = began.elapsed();
                log::info!("configuration applied generation={} took_ms={}", generation + 1, took.as_millis());
                events(&Event::Applied { generation: generation + 1, took });
            }
            Err(failure) => {
                site = launch(options.clone(), good.clone(), own(&master)?, link(&status, &apply)).await.map_err(|again| {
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
    run_to_exit(async move {
        let dev = start(options, events).await?;
        let stop = interrupted();
        ready(&dev);
        dev.until(stop).await
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::oneshot;

    const MIMIC: &str = "config/mimics/plant.svg";
    const TAGS: &str = "config/tags/plant.yaml";

    fn files(pairs: &[(&str, &str)]) -> Files {
        pairs.iter().map(|(file, text)| ((*file).to_string(), (*text).to_string())).collect()
    }

    #[test]
    fn req_api_027_files_put_back_within_one_poll_of_an_editors_write_are_applied_again() {
        let before = files(&[(TAGS, "running tags"), (MIMIC, "A")]);
        let applied = files(&[(TAGS, "running tags"), (MIMIC, "B")]);
        let origin = Instant::now();
        let read_twice = |mut watcher: Debounce<Scanned>| {
            let on_disk = Ok(before.clone());
            watcher.settles(&on_disk, origin, origin) || watcher.settles(&on_disk, origin + POLL, origin + POLL)
        };
        assert!(!read_twice(watching_from(&before)), "files that are what the watcher last acted on are not a change");
        assert!(read_twice(watching_from(&applied)), "the site serves B while the files hold A");
    }

    #[test]
    fn req_api_027_a_mimic_saved_again_by_another_program_before_the_apply_supersedes_the_write() {
        let applied = files(&[(TAGS, "running tags"), (MIMIC, "A")]);
        let on_disk = files(&[(TAGS, "running tags"), (MIMIC, "C")]);
        assert_eq!(candidate(&applied, &on_disk, MIMIC, "B"), None, "the written B is not what the files hold now");
        let written = files(&[(TAGS, "running tags"), (MIMIC, "B")]);
        assert_eq!(candidate(&applied, &written, MIMIC, "B"), Some(written));
    }

    #[test]
    fn req_api_027_the_write_is_applied_over_the_running_files_so_another_unsettled_save_waits_for_the_watcher() {
        let applied = files(&[(TAGS, "running tags"), (MIMIC, "A")]);
        let on_disk = files(&[(TAGS, "half-saved tags"), (MIMIC, "B"), ("config/mimics/new.svg", "unsettled")]);
        assert_eq!(candidate(&applied, &on_disk, MIMIC, "B"), Some(files(&[(TAGS, "running tags"), (MIMIC, "B")])));
    }

    #[test]
    fn req_cli_009_an_in_place_apply_of_the_editor_keeps_the_problem_of_files_it_did_not_apply() {
        let refused = DevState { problem: Some(Problem::Refused("did not start".into())), ..DevState::applied(3, "old") };
        let kept = swapped(&refused, "new", OnDisk::MoreToApply);
        assert_eq!((kept.generation, kept.config.as_str(), kept.problem), (4, "new", refused.problem.clone()));
        assert_eq!(swapped(&refused, "new", OnDisk::AllApplied).problem, None, "the files on disk as a whole now run");
    }

    #[test]
    fn req_api_027_a_request_whose_answer_nobody_awaits_any_more_is_dropped_unapplied() {
        let (answer, awaited) = oneshot::channel();
        let request = ApplyRequest { file: MIMIC.to_string(), text: "B".to_string(), answer };
        drop(awaited);
        assert!(still_awaited(request).is_none());
        let (answer, _awaited) = oneshot::channel();
        assert!(still_awaited(ApplyRequest { file: MIMIC.to_string(), text: "B".to_string(), answer }).is_some());
    }
}
