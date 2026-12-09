use std::collections::BTreeSet;
use std::fmt;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use iron_core::diag::Report;
use iron_core::model::{Project, Source};
use iron_core::Files;
use iron_domain::alarm_state::Role;
use iron_domain::publish::DEFAULT_PUBLISH_HEARTBEAT_MS;
use iron_domain::sim::Generator;
use iron_domain::source::SourceError;
use iron_domain::transport::area;
use iron_drivers::modbus::Tcp;
use iron_edge::{EdgeConfig, ModbusPlan, Plan};
use iron_historian::{SqliteHistorian, Storage};
use iron_server::api::{self, Api, DevState, History};

pub use iron_edge::agent::BufferStore;
pub use iron_server::api::has_ui;
use iron_server::{Actor, AlarmJournal, HistorianStore, IntakeError, Server};
use iron_transport::{in_process, Bus, Clock, Config, DataReceiver, SystemClock};
pub use notify::{delivery_alarm_tag, ChannelFactory, NotifyOptions, Secret, DELIVERY_ALARM, NOTIFY_FILE};
use tokio::sync::watch;
use tokio::task::JoinHandle;

pub mod dev;
mod notify;

pub const EDGE_ID: &str = "local";
pub const DEFAULT_LISTEN: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 4000);
pub const DEFAULT_DATA_DIR: &str = "/var/iron";
pub const DATA_DIR_VARIABLE: &str = "IRON_DATA_DIR";
pub const HISTORIAN_FILE: &str = "historian.db";
pub const JOURNAL_FILE: &str = "alarms.db";
pub const BUFFER_FILE: &str = "buffer.db";
pub const OWNER_ONLY_DIRECTORY: u32 = 0o700;
pub const OWNER_ONLY_FILE: u32 = 0o600;
pub const BUFFER_PATH_VARIABLE: &str = "IRON_BUFFER_PATH";
pub const BUFFER_SYNC_VARIABLE: &str = "IRON_BUFFER_SYNC";
pub const LOCAL_IDENTITY: &str = "local";
pub const TICK: Duration = Duration::from_secs(1);
pub const MAINTENANCE: Duration = Duration::from_secs(60);
pub const MAX_BATCH: usize = 512;
pub const CLOSE_GRACE: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub project: PathBuf,
    pub listen: SocketAddr,
    pub data_dir: Option<PathBuf>,
    pub sim: bool,
    pub sets: Vec<String>,
    pub buffer_path: Option<PathBuf>,
    pub notify: NotifyOptions,
}

impl Options {
    #[must_use]
    pub fn new(project: &Path) -> Options {
        Options {
            project: project.to_path_buf(),
            listen: DEFAULT_LISTEN,
            data_dir: None,
            sim: false,
            sets: Vec::new(),
            buffer_path: None,
            notify: NotifyOptions::from_env(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Invalid(String),
    Refused(String),
    Stopped(String),
}

impl Error {
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        match self {
            Error::Invalid(_) => 1,
            Error::Refused(_) | Error::Stopped(_) => 2,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Invalid(report) => write!(f, "{report}the project has errors; nothing started"),
            Error::Refused(message) => f.write_str(message),
            Error::Stopped(message) => write!(f, "the server stopped: {message}"),
        }
    }
}

impl std::error::Error for Error {}

#[must_use]
pub fn data_dir(given: Option<&Path>) -> PathBuf {
    given
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os(DATA_DIR_VARIABLE).filter(|v| !v.is_empty()).map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from(DEFAULT_DATA_DIR))
}

fn variable(name: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(name).filter(|v| !v.is_empty())
}

#[must_use]
pub fn buffer_path(data_dir: &Path) -> PathBuf {
    variable(BUFFER_PATH_VARIABLE).map_or_else(|| data_dir.join(BUFFER_FILE), PathBuf::from)
}

pub fn buffer_sync_ms() -> Result<Option<i64>, Error> {
    let Some(text) = variable(BUFFER_SYNC_VARIABLE) else { return Ok(None) };
    let text = text.to_string_lossy();
    match iron_domain::duration_ms(&text) {
        Some(ms) if ms > 0 => Ok(Some(ms)),
        _ => Err(Error::Refused(format!("{BUFFER_SYNC_VARIABLE}={text}: write a positive duration such as 1s or 500ms"))),
    }
}

fn site_id(project: &Path) -> String {
    let name = std::fs::canonicalize(project).ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
    name.filter(|n| !n.is_empty()).unwrap_or_else(|| "site".to_string())
}

#[must_use]
pub fn files_hash(files: &Files) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for (path, text) in files {
        for byte in path.bytes().chain([0]).chain(text.bytes()).chain([0]) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{hash:016x}")
}

fn generator_error(e: &SourceError) -> String {
    match e {
        SourceError::Syntax(message) => message.clone(),
        SourceError::Scheme | SourceError::DatasheetNotation { .. } => "not a generator".to_string(),
    }
}

pub fn simulate(project: &mut Project, sets: &[String]) -> Result<(), String> {
    for set in sets {
        let Some((tag, text)) = set.split_once('=') else {
            return Err(format!("--set {set}: write TAG=GENERATOR, such as zone_1.air_temperature=sine:30:42:60s"));
        };
        let Some(spec) = project.tags.get_mut(tag) else { return Err(format!("--set {set}: no tag '{tag}' in the project")) };
        if spec.source.is_none() {
            return Err(format!("--set {set}: '{tag}' is derived; only a tag with a source can be simulated"));
        }
        let generator = Generator::parse(text).map_err(|e| {
            format!("--set {set}: {}; the grammar is sine:<min>:<max>:<period>, walk:<start>:<step>[:<min>:<max>], step:<before>:<after>:<at>, or cycle:<dwell>:<v1>:<v2>[:<v>…]", generator_error(&e))
        })?;
        if generator.kind() != spec.ty.expr_type() {
            return Err(format!("--set {set}: the generator's values do not match the type of '{tag}'"));
        }
        spec.source = Some(Source::Sim(generator));
    }
    Ok(())
}

pub fn declared_simulations(project: &mut Project) {
    for tag in project.tags.values_mut() {
        if let (Some(Source::Modbus(_) | Source::Unsupported(_)), Some(generator)) = (&tag.source, &tag.simulate) {
            tag.source = Some(Source::Sim(generator.clone()));
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rejected {
    Invalid(Report),
    Refused(String),
}

impl From<Rejected> for Error {
    fn from(rejected: Rejected) -> Error {
        match rejected {
            Rejected::Invalid(report) => Error::Invalid(report.text()),
            Rejected::Refused(message) => Error::Refused(message),
        }
    }
}

pub fn prepare(options: &Options, files: &Files) -> Result<(Project, String), Rejected> {
    if !options.sim && !options.sets.is_empty() {
        return Err(Rejected::Refused("--set replaces a source with the simulator and needs --sim".to_string()));
    }
    let checked = iron_core::check(files);
    if !checked.report.is_valid() {
        return Err(Rejected::Invalid(checked.report));
    }
    let mut report = checked.report;
    report.diagnostics.extend(iron_core::missing_secrets(files, |name| match name {
        iron_core::TELEGRAM_TOKEN_VARIABLE => options.notify.telegram_token.is_some(),
        _ => false,
    }));
    if !report.is_valid() {
        return Err(Rejected::Invalid(report));
    }
    let mut project = checked.project;
    if options.sim {
        declared_simulations(&mut project);
    }
    simulate(&mut project, &options.sets).map_err(Rejected::Refused)?;
    let hash = files_hash(files);
    Plan::new(&project, &EdgeConfig::new(EDGE_ID, ownership(&project)[0].1.clone(), &hash))
        .map_err(|errors| Rejected::Refused(errors.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")))?;
    Ok((project, hash))
}

fn load(options: &Options) -> Result<(Project, String), Error> {
    let files = iron_core::project::load(&options.project).map_err(|e| Error::Refused(e.to_string()))?;
    Ok(prepare(options, &files)?)
}

fn ownership(project: &Project) -> Vec<(String, Vec<String>)> {
    let areas: BTreeSet<String> = project.tags.keys().map(|path| area(path).to_string()).collect();
    vec![(EDGE_ID.to_string(), areas.into_iter().collect())]
}

struct Stores {
    writer: SqliteHistorian,
    reader: History,
    journal: AlarmJournal,
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn restrict(_: &Path, _: u32) -> std::io::Result<()> {
    Ok(())
}

pub(crate) fn owner_only_file(path: &Path) -> std::io::Result<()> {
    if path.exists() {
        return Ok(());
    }
    let mut options = std::fs::OpenOptions::new();
    options.create_new(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(OWNER_ONLY_FILE);
    }
    drop(options.open(path)?);
    restrict(path, OWNER_ONLY_FILE)
}

#[cfg(unix)]
fn own_uid() -> std::io::Result<u32> {
    use std::os::unix::fs::MetadataExt;
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    let probe = std::env::temp_dir().join(format!("iron-owner-probe-{}-{nanos}", std::process::id()));
    std::fs::File::create(&probe)?;
    let uid = std::fs::metadata(&probe).map(|m| m.uid());
    let _ = std::fs::remove_file(&probe);
    uid
}

#[cfg(unix)]
fn check_existing(dir: &Path) -> Result<Option<String>, Error> {
    use std::os::unix::fs::MetadataExt;
    let shown = dir.display();
    let meta = std::fs::metadata(dir).map_err(|e| Error::Refused(format!("cannot inspect the data directory {shown}: {e}")))?;
    if !meta.is_dir() {
        return Err(Error::Refused(format!("the data directory {shown} is not a directory; pass --data-dir or set {DATA_DIR_VARIABLE}")));
    }
    let mode = meta.mode() & 0o777;
    if mode & 0o022 != 0 {
        return Err(Error::Refused(format!(
            "the data directory {shown} is writable by group or others (mode {mode:04o}); IRON does not change an existing directory's permissions — remove their write access with `chmod go-w {shown}`, or pass --data-dir with a directory of your own"
        )));
    }
    let uid = own_uid().map_err(|e| Error::Refused(format!("cannot tell which user runs iron: {e}")))?;
    if meta.uid() != uid {
        return Err(Error::Refused(format!(
            "the data directory {shown} is not owned by the user running iron (owner uid {}, running as uid {uid}); pass --data-dir with a directory of your own",
            meta.uid()
        )));
    }
    if mode & 0o044 != 0 {
        return Ok(Some(format!(
            "the data directory {shown} is readable by group or others (mode {mode:04o}); history and alarm state are plant data — consider `chmod go-rwx {shown}`"
        )));
    }
    Ok(None)
}

#[cfg(not(unix))]
fn check_existing(_: &Path) -> Result<Option<String>, Error> {
    Ok(None)
}

fn prepare_data_dir(dir: &Path) -> Result<Option<String>, Error> {
    if dir.exists() {
        return check_existing(dir);
    }
    std::fs::create_dir_all(dir).map_err(|e| {
        Error::Refused(format!("cannot create the data directory {}: {e}; pass --data-dir or set {DATA_DIR_VARIABLE}", dir.display()))
    })?;
    restrict(dir, OWNER_ONLY_DIRECTORY)
        .map_err(|e| Error::Refused(format!("cannot restrict the new data directory {} to its owner: {e}", dir.display())))?;
    Ok(None)
}

fn open_stores(dir: &Path, buffer: &Path, project: &Project) -> Result<Stores, Error> {
    for file in [dir.join(HISTORIAN_FILE), dir.join(JOURNAL_FILE), buffer.to_path_buf()] {
        owner_only_file(&file).map_err(|e| Error::Refused(format!("cannot create {}: {e}", file.display())))?;
    }
    let in_force = project.in_force(DEFAULT_PUBLISH_HEARTBEAT_MS);
    let historian = dir.join(HISTORIAN_FILE);
    let refused = |what: &Path, e: &dyn fmt::Display| Error::Refused(format!("cannot open {}: {e}", what.display()));
    let writer = SqliteHistorian::open(&historian, project.historian, in_force.clone()).map_err(|e| refused(&historian, &e))?;
    let reader = SqliteHistorian::open(&historian, project.historian, in_force).map_err(|e| refused(&historian, &e))?;
    let journal_path = dir.join(JOURNAL_FILE);
    let journal = AlarmJournal::open(&journal_path, project).map_err(|e| refused(&journal_path, &e))?;
    let reader: Box<dyn Storage + Send> = Box::new(reader);
    Ok(Stores { writer, reader: Arc::new(Mutex::new(reader)), journal })
}

pub struct Site {
    pub address: SocketAddr,
    pub data_dir: PathBuf,
    pub site: String,
    pub buffer: BufferStore,
    pub warnings: Vec<String>,
    pub notifying: Option<String>,
    stop: watch::Sender<Option<u16>>,
    task: JoinHandle<Result<(), Error>>,
}

impl Site {
    pub async fn shutdown(self) -> Result<(), Error> {
        self.stop_with(api::GOING_AWAY).await
    }

    async fn stop_with(self, code: u16) -> Result<(), Error> {
        self.stop.send_replace(Some(code));
        self.task.await.map_err(|e| Error::Stopped(e.to_string()))?
    }

    pub async fn until<F: Future<Output = ()>>(mut self, signal: F) -> Result<(), Error> {
        tokio::select! {
            () = signal => self.shutdown().await,
            finished = &mut self.task => finished.map_err(|e| Error::Stopped(e.to_string()))?,
        }
    }
}

pub async fn start(options: Options) -> Result<Site, Error> {
    let (project, hash) = load(&options)?;
    let listener = api::listen(options.listen).await.map_err(|e| Error::Refused(e.to_string()))?;
    launch(&options, project, &hash, listener, None).await
}

async fn launch(
    options: &Options,
    project: Project,
    hash: &str,
    listener: tokio::net::TcpListener,
    dev: Option<watch::Receiver<DevState>>,
) -> Result<Site, Error> {
    let dir = data_dir(options.data_dir.as_deref());
    let sync_ms = buffer_sync_ms()?;
    let site = site_id(&options.project);
    let address = listener.local_addr().map_err(|e| Error::Refused(e.to_string()))?;
    let buffer_file = options.buffer_path.clone().unwrap_or_else(|| buffer_path(&dir));
    let warnings: Vec<String> = prepare_data_dir(&dir)?.into_iter().collect();
    let stores = open_stores(&dir, &buffer_file, &project)?;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let owners = ownership(&project);
    let Bus { data, edges, .. } =
        in_process(Config::new(&site, hash, owners.clone()), clock.clone()).map_err(|e| Error::Refused(format!("{e:?}")))?;
    let server = Arc::new(Server::new(&project, &owners, DEFAULT_PUBLISH_HEARTBEAT_MS, stores.journal, clock.clone()));
    server.add_store(Box::new(HistorianStore(stores.writer)));
    let notifications = notify::attach(&project, &options.notify, &dir, &server, clock.clone())?;
    let notifying = notifications.as_ref().map(|n| n.summary.clone());
    let mut config = EdgeConfig::new(EDGE_ID, owners[0].1.clone(), hash);
    config.buffer_path = Some(buffer_file);
    config.standing_alarms =
        server.journal().alarms().into_iter().filter(|view| view.state.active).map(|view| (view.tag, view.alarm)).collect();
    if let Some(ms) = sync_ms {
        config.buffer_sync_ms = ms;
    }
    let mut plan = Plan::new(&project, &config)
        .map_err(|errors| Error::Refused(errors.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")))?;
    if options.sim {
        plan.modbus.clear();
    }
    let dial = |m: &ModbusPlan| Tcp { host: m.host.clone(), port: m.port };
    let edge = iron_edge::start(plan, config, clock.clone(), dial, edges, None).map_err(|e| Error::Refused(e.to_string()))?;
    let buffer = edge.buffer_store().clone();
    let actor = Actor { identity: LOCAL_IDENTITY.to_string(), role: Role::Operator };
    let (api, closer) = Api::new(server.clone(), Arc::new(project), &site, stores.reader.clone(), actor, clock.clone(), address.port());
    let api = Arc::new(api.with_dev(dev));
    let (stop, stopping) = watch::channel(None);
    let parts = Parts { server, history: stores.reader, api, closer, edge, data, listener, clock, notifications };
    let task = tokio::spawn(operate(parts, stopping));
    Ok(Site { address, data_dir: dir, site, buffer, warnings, notifying, stop, task })
}

struct Parts {
    server: Arc<Server>,
    history: History,
    api: Arc<Api>,
    closer: api::Closer,
    edge: iron_edge::Running,
    data: DataReceiver,
    listener: tokio::net::TcpListener,
    clock: Arc<dyn Clock>,
    notifications: Option<notify::Notifications>,
}

async fn raised(mut flag: watch::Receiver<bool>) {
    let _ = flag.wait_for(|raised| *raised).await;
}

async fn tick(server: Arc<Server>) -> IntakeError {
    let mut every = tokio::time::interval(TICK);
    loop {
        every.tick().await;
        let server = server.clone();
        match tokio::task::spawn_blocking(move || server.tick()).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return e,
            Err(_) => return IntakeError::Stopped,
        }
    }
}

async fn maintain(history: History, clock: Arc<dyn Clock>) {
    loop {
        let history = history.clone();
        let now = clock.now_ms();
        let pending = tokio::task::spawn_blocking(move || {
            history.lock().unwrap_or_else(PoisonError::into_inner).maintain(now).is_ok_and(|m| m.rollups_pending)
        })
        .await
        .unwrap_or(false);
        tokio::time::sleep(if pending { TICK } else { MAINTENANCE }).await;
    }
}

async fn stopped(mut stop: watch::Receiver<Option<u16>>) -> u16 {
    stop.wait_for(Option::is_some).await.ok().and_then(|code| *code).unwrap_or(api::GOING_AWAY)
}

async fn operate(parts: Parts, stopping: watch::Receiver<Option<u16>>) -> Result<(), Error> {
    let Parts { server, history, api, closer, edge, mut data, listener, clock, notifications } = parts;
    let (quit, quitting) = watch::channel(false);
    let mut http = tokio::spawn(api::serve(listener, api, raised(quitting)));
    let (drain, draining) = watch::channel(false);
    let intake_server = server.clone();
    let mut intake = tokio::spawn(async move {
        let outcome = iron_server::run_until(&mut data, intake_server, MAX_BATCH, raised(draining)).await;
        (outcome, data)
    });
    let ticker = tokio::spawn(tick(server.clone()));
    let maintainer = tokio::spawn(maintain(history.clone(), clock));
    let mut failure = None;
    let mut ticker = ticker;
    let mut code = api::GOING_AWAY;
    tokio::select! {
        asked = stopped(stopping) => code = asked,
        finished = &mut intake => {
            failure = Some(match finished {
                Ok((Err(e), _)) => e.to_string(),
                Ok((Ok(()), _)) => "the transport closed".to_string(),
                Err(e) => e.to_string(),
            });
        }
        ticked = &mut ticker => {
            failure = Some(ticked.map_or_else(|e| e.to_string(), |e| e.to_string()));
        }
    }
    quit.send_replace(true);
    closer.close_with(code);
    let notifications = notifications.map(|n| n.stop(CLOSE_GRACE));
    edge.shutdown().await;
    if failure.is_none() {
        drain.send_replace(true);
        match intake.await {
            Ok((Err(e), _)) => failure = Some(e.to_string()),
            Ok((Ok(()), _)) => {}
            Err(e) => failure = Some(e.to_string()),
        }
    }
    ticker.abort();
    maintainer.abort();
    let _ = ticker.await;
    let _ = maintainer.await;
    if tokio::time::timeout(CLOSE_GRACE + CLOSE_GRACE, &mut http).await.is_err() {
        http.abort();
        let _ = http.await;
    }
    let _ = tokio::time::timeout(CLOSE_GRACE, closer.closed()).await;
    if let Some(n) = notifications {
        n.finished().await;
    }
    drop(history);
    drop(server);
    match failure {
        None => Ok(()),
        Some(message) => Err(Error::Stopped(message)),
    }
}

async fn interrupted() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        match signal(SignalKind::terminate()) {
            Ok(mut terminate) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = terminate.recv() => {}
                }
            }
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

pub fn run(options: Options, ready: impl FnOnce(&Site)) -> Result<(), Error> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| Error::Refused(format!("cannot start the async runtime: {e}")))?;
    runtime.block_on(async move {
        let site = start(options).await?;
        ready(&site);
        site.until(interrupted()).await
    })
}
