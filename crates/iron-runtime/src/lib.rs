use std::convert::Infallible;
use std::fmt;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use iron_auth::{first_user_hint, Auth, Store, AUTH_FILE};
use iron_config::diag::{plural, Report};
use iron_config::model::{Project, Source, Tag};
use iron_config::Files;
use iron_domain::alarm::{AlarmKey, Detector};
use iron_domain::path::{EdgeId, Segment};
use iron_domain::publish::DEFAULT_PUBLISH_HEARTBEAT;
use iron_domain::report::{quoted, Throttle, QUIET};
use iron_domain::sim::Generator;
use iron_domain::source::SourceError;
use iron_domain::time::Millis;
use iron_domain::transport::Ownership;
use iron_domain::TagType;
use iron_edge::{EdgeConfig, Plan, Stopped};
use iron_historian::{Maintained, SqliteHistorian, Storage};
use iron_server::api::{self, Access, Api, DevLink, History, ServedScreens};

use connection_watch::ConnectionWatch;
pub use iron_edge::agent::BufferStore;
pub use iron_server::api::has_ui;
use iron_server::{AlarmJournal, IntakeError, Server};
use iron_transport::{in_process, Bus, CheckedClock, Clock, Config, DataReceiver};
pub use notify::{delivery_alarm_tag, ChannelFactory, NotifyOptions, Secret, DELIVERY_ALARM, NOTIFY_FILE};
use site_lock::{LastRun, SiteLock};
use subsystem::{Subsystem, Subsystems};
use tokio::sync::watch;
use tokio::task::JoinHandle;

mod automation;
#[cfg(unix)]
pub mod backup;
pub mod clock;
pub mod commands;
mod connection_watch;
pub mod dev;
pub mod disk;
mod notify;
pub mod probe;
pub mod process_log;
pub mod site_lock;
pub mod subsystem;
mod system_alarms;
#[cfg(unix)]
pub mod systemd;
pub mod tls;
pub mod tokens;
mod unseen;
pub mod users;

pub const EDGE_ID: Segment = Segment::new("local");
pub const DEFAULT_LISTEN: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 4000);
pub const DEFAULT_DATA_DIR: &str = "/var/iron";
pub const DATA_DIR_VARIABLE: &str = "IRON_DATA_DIR";
pub const HISTORIAN_FILE: &str = "historian.db";
pub const JOURNAL_FILE: &str = "alarms.db";
pub const BUFFER_FILE: &str = "buffer.db";
pub const OWNER_ONLY_DIRECTORY: u32 = 0o700;
pub const BUFFER_PATH_VARIABLE: &str = "IRON_BUFFER_PATH";
pub const BUFFER_SYNC_VARIABLE: &str = "IRON_BUFFER_SYNC";
pub const TICK: Duration = Duration::from_secs(1);
pub const MAINTENANCE: Duration = Duration::from_secs(60);
pub const MAX_BATCH: usize = 512;
pub const CLOSE_GRACE: Duration = Duration::from_secs(5);
pub const DRAIN_GRACE: Duration = Duration::from_secs(20);

#[derive(Debug, Clone)]
pub struct Options {
    pub project: PathBuf,
    pub listen: SocketAddr,
    pub data_dir: Option<PathBuf>,
    pub sim: bool,
    pub sets: Vec<String>,
    pub buffer_path: Option<PathBuf>,
    pub notify: NotifyOptions,
    pub tls: Option<tls::Pair>,
    pub clock_check: fn() -> Option<bool>,
    pub secret: fn(&str) -> Option<String>,
    pub site_zone: fn() -> Option<jiff::tz::TimeZone>,
    pub edit_files: Option<api::EditFiles>,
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
            tls: None,
            clock_check: clock::checked,
            secret: secret_from_environment,
            site_zone: automation::site_zone,
            edit_files: None,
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

fn secret_from_environment(name: &str) -> Option<String> {
    verbatim(std::env::var(name).ok())
}

fn verbatim(secret: Option<String>) -> Option<String> {
    secret.filter(|s| !s.is_empty())
}

#[must_use]
pub fn buffer_path(data_dir: &Path) -> PathBuf {
    variable(BUFFER_PATH_VARIABLE).map_or_else(|| data_dir.join(BUFFER_FILE), PathBuf::from)
}

pub fn buffer_sync() -> Result<Option<Millis>, Error> {
    let Some(text) = variable(BUFFER_SYNC_VARIABLE) else { return Ok(None) };
    let text = text.to_string_lossy();
    match Millis::parse(&text) {
        Some(span) if span.is_positive() => Ok(Some(span)),
        _ => Err(Error::Refused(format!("{BUFFER_SYNC_VARIABLE}={text}: write a positive duration such as 1s or 500ms"))),
    }
}

fn site_id(project: &Path) -> String {
    let name = std::fs::canonicalize(project).ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
    name.filter(|n| !n.is_empty()).unwrap_or_else(|| "site".to_string())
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
        if generator.is_process() {
            return Err(format!(
                "--set {set}: follow, integrate, and calc read other tags; write them as the tag's `simulate:` in its file"
            ));
        }
        if generator.kind() != Some(spec.ty.expr_type()) {
            return Err(format!("--set {set}: the generator's values do not match the type of '{tag}'"));
        }
        spec.source = Some(Source::Sim(generator));
    }
    Ok(())
}

pub fn declared_simulations(project: &mut Project) {
    for tag in project.tags.values_mut() {
        if let (Some(Source::Device(_) | Source::Unsupported(_)), Some(generator)) = (&tag.source, &tag.simulate) {
            tag.source = Some(Source::Sim(generator.clone()));
        }
    }
}

const TAGS_NAMED: usize = 3;

#[must_use]
pub fn unsimulated(project: &Project) -> Option<String> {
    let silent: Vec<_> =
        project.tags.iter().filter(|(_, tag)| matches!(tag.source, Some(Source::Device(_) | Source::Unsupported(_)))).collect();
    let (first, tag) = silent.first()?;
    let named: Vec<&str> = silent.iter().map(|(path, _)| path.as_str()).collect();
    let (verb, generator) = (if silent.len() == 1 { "reads" } else { "read" }, example_generator(tag));
    Some(format!(
        "{} {verb} a device and {} no `simulate:`, so nothing gives a value here: {}. Give each one, such as: iron edit set {first}.simulate \"{generator}\"",
        plural(silent.len(), "tag"),
        if silent.len() == 1 { "has" } else { "have" },
        first_few(&named),
    ))
}

fn first_few(tags: &[&str]) -> String {
    let named = tags[..tags.len().min(TAGS_NAMED)].join(", ");
    if tags.len() > TAGS_NAMED {
        format!("{named}, and {} more", tags.len() - TAGS_NAMED)
    } else {
        named
    }
}

#[must_use]
pub fn invented(plan: &Plan) -> Option<String> {
    let tags: Vec<&str> = plan.tags.iter().filter(|tag| tag.invented).map(|tag| tag.path.as_str()).collect();
    if tags.is_empty() {
        return None;
    }
    Some(format!(
        "{} {} no device: the values are invented by the simulator (`source: sim://…`), so they stay UNCERTAIN and no rule acts on them: {}. Give each one the address of its device, or run the simulator on purpose with --sim",
        plural(tags.len(), "tag"),
        if tags.len() == 1 { "reads" } else { "read" },
        first_few(&tags),
    ))
}

fn example_generator(tag: &Tag) -> String {
    match (tag.ty, tag.range) {
        (TagType::Bool, _) => "cycle:30s:false:true".to_string(),
        (_, Some((lowest, highest))) => format!("sine:{lowest}:{highest}:60s"),
        _ => "sine:0:100:60s".to_string(),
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

#[derive(Debug, Clone)]
pub struct Prepared {
    pub project: Project,
    pub hash: String,
    pub plan: Plan,
}

pub fn prepare(options: &Options, files: &Files) -> Result<Prepared, Rejected> {
    if !options.sim && !options.sets.is_empty() {
        return Err(Rejected::Refused("--set replaces a source with the simulator and needs --sim".to_string()));
    }
    if options.listen.ip().is_loopback() && options.tls.is_some() {
        return Err(Rejected::Refused(
            "--tls-cert and --tls-key are for a listener off loopback; on loopback the server speaks plain HTTP".to_string(),
        ));
    }
    let checked = iron_config::check(files);
    if !checked.report.is_valid() {
        return Err(Rejected::Invalid(checked.report));
    }
    let mut report = checked.report;
    report.diagnostics.extend(iron_config::missing_secrets(files, |name| match name {
        iron_config::TELEGRAM_TOKEN_VARIABLE => options.notify.telegram_token.is_some(),
        _ => false,
    }));
    if !options.sim {
        report.diagnostics.extend(iron_config::missing_passwords(files, &checked.project, |name| (options.secret)(name).is_some()));
    }
    if !report.is_valid() {
        return Err(Rejected::Invalid(report));
    }
    let hash = iron_config::config_hash(&checked.project);
    let mut project = checked.project;
    if options.sim {
        declared_simulations(&mut project);
    }
    simulate(&mut project, &options.sets).map_err(Rejected::Refused)?;
    let local = ownership(&project);
    let mut plan = Plan::new(&project, &EdgeConfig::new(&local.edge, local.areas, &hash))
        .map_err(|errors| Rejected::Refused(errors.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")))?;
    if options.sim {
        plan.connections.clear();
    } else {
        for simulated in &plan.sim_tags {
            plan.tags[*simulated].invented = true;
        }
    }
    Ok(Prepared { project, hash, plan })
}

fn load(options: &Options) -> Result<Prepared, Error> {
    let files = iron_config::load(&options.project).map_err(|e| Error::Refused(e.to_string()))?;
    Ok(prepare(options, &files)?)
}

fn ownership(project: &Project) -> Ownership {
    Ownership { edge: EdgeId::from(EDGE_ID), areas: project.areas() }
}

struct Stores {
    writer: SqliteHistorian,
    reader: History,
    journal: AlarmJournal,
    auth: Arc<Auth>,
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

fn open_stores(dir: &Path, project: &Project) -> Result<Stores, Error> {
    let in_force = project.in_force(DEFAULT_PUBLISH_HEARTBEAT);
    let historian = dir.join(HISTORIAN_FILE);
    let refused = |what: &Path, e: &dyn fmt::Display| Error::Refused(format!("cannot open {}: {e}", what.display()));
    let writer = SqliteHistorian::open(&historian, project.historian, in_force.clone()).map_err(|e| refused(&historian, &e))?;
    let reader = SqliteHistorian::open_again(&historian, project.historian, in_force).map_err(|e| refused(&historian, &e))?;
    let journal_path = dir.join(JOURNAL_FILE);
    let journal = AlarmJournal::open(&journal_path, project).map_err(|e| refused(&journal_path, &e))?;
    let auth_path = dir.join(AUTH_FILE);
    let auth = Store::open(&auth_path).map_err(|e| refused(&auth_path, &e))?;
    let reader: Box<dyn Storage + Send> = Box::new(reader);
    Ok(Stores { writer, reader: Arc::new(Mutex::new(reader)), journal, auth: Arc::new(Auth::new(auth)) })
}

pub struct Site {
    pub address: SocketAddr,
    pub data_dir: PathBuf,
    pub site: String,
    pub config_hash: String,
    pub buffer: BufferStore,
    pub warnings: Vec<String>,
    pub notifying: Option<String>,
    pub fingerprint: Option<String>,
    screens: ServedScreens,
    stop: watch::Sender<Option<u16>>,
    alive: watch::Receiver<bool>,
    task: JoinHandle<Result<(), Error>>,
}

impl Site {
    #[must_use]
    pub fn alive(&self) -> watch::Receiver<bool> {
        self.alive.clone()
    }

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
    let prepared = load(&options)?;
    let listener = api::listen(options.listen).await.map_err(|e| Error::Refused(e.to_string()))?;
    launch(&options, prepared, listener, None).await
}

async fn launch(options: &Options, prepared: Prepared, listener: tokio::net::TcpListener, dev: Option<DevLink>) -> Result<Site, Error> {
    let Prepared { project, hash, plan } = prepared;
    let hash = hash.as_str();
    let dir = data_dir(options.data_dir.as_deref());
    let sync = buffer_sync()?;
    let site = site_id(&options.project);
    let address = listener.local_addr().map_err(|e| Error::Refused(e.to_string()))?;
    let buffer_file = options.buffer_path.clone().unwrap_or_else(|| buffer_path(&dir));
    let warnings: Vec<String> = prepare_data_dir(&dir)?.into_iter().chain(invented(&plan)).collect();
    let run = LastRun::new(&site, hash, &dir, &buffer_file);
    let sole_use = site_lock::occupy(&dir, &run)?;
    let stores = open_stores(&dir, &project)?;
    let (access, fingerprint) = access(options, address, &dir, stores.auth.clone())?;
    let summary = counts(&project);
    let unsimulated = if options.sim { unsimulated(&project) } else { None };
    let checked = Arc::new(CheckedClock::default());
    clock::keep_checking(&checked, options.clock_check, clock::CHECK_EVERY).await;
    let clock: Arc<dyn Clock> = checked;
    let local = ownership(&project);
    let owners = vec![local.clone()];
    let mut bus = Config::new(&site, hash, owners.clone());
    bus.longest_command_window = commands::longest_window(&commands::definitions(&project));
    let Bus { data, edges, commands: sender, .. } = in_process(bus, clock.clone()).map_err(|e| Error::Refused(format!("{e:?}")))?;
    let server = Arc::new(Server::new(&project, &owners, DEFAULT_PUBLISH_HEARTBEAT, stores.journal, clock.clone()));
    server.add_store(Box::new(disk::ReservedHistorian::new(stores.writer, &dir, disk::data_disk)));
    let notifications = notify::attach(&project, &options.notify, &dir, &server, clock.clone())?;
    let (notifying, notifications) = notifications.map(|n| (n.summary, n.subsystem)).unzip();
    let mut config = EdgeConfig::new(&local.edge, local.areas, hash);
    config.buffer_path = Some(buffer_file);
    config.journaled_alarms = server
        .journal()
        .alarms()
        .into_iter()
        .map(|view| (AlarmKey { tag: view.tag, alarm: view.alarm }, Detector::resumed(view.state.active, view.state.condition_ts)))
        .collect();
    if let Some(span) = sync {
        config.buffer_sync = span;
    }
    let watch = ConnectionWatch::new(&plan, &server, clock.clone());
    let wiring = commands::Wiring {
        simulated: options.sim,
        project: &project,
        hash,
        dir: &dir,
        secret: options.secret,
        server: &server,
        clock: clock.clone(),
        site_zone: options.site_zone,
    };
    let commands::Wired { edge, beside, service, recovered } = commands::wire(&wiring, plan, config, edges, sender)?;
    let mut warnings = warnings;
    if !recovered.is_empty() {
        warnings.push(format!(
            "{} command(s) had no final state when the server last stopped and are journaled as outcome unknown: {}; check the process",
            recovered.len(),
            recovered.join(", ")
        ));
    }
    let buffer = edge.buffer_store().clone();
    let (api, closer) = Api::new(server.clone(), project, &site, stores.reader.clone(), access, clock.clone(), address.port());
    let screens = api.served_screens();
    let (status, apply) = dev.map(|link| (link.status, link.apply)).unzip();
    let editor = options.edit_files.zip(apply).map(|(edit, apply)| api::Editor::new(&options.project, edit, apply));
    let api = Arc::new(api.with_dev(status, editor).simulated(options.sim));
    let (stop, stopping) = watch::channel(None);
    let http = Http { listener, api, beside, closer, stopping: stopping.clone() };
    let parts = Parts { server, history: stores.reader, http, edge, data, clock, notifications, service, watch };
    let subsystems = register_subsystems(parts);
    let alive = subsystems.alive();
    let task = tokio::spawn(operate(subsystems, stopping, sole_use));
    let started = Started { site: &site, hash, address, data_dir: &dir, sim: options.sim, notifying: notifying.as_deref() };
    log_started(&started, &summary);
    log_store_warnings(&warnings, &buffer);
    warnings.extend(unsimulated);
    Ok(Site {
        address,
        data_dir: dir,
        site,
        config_hash: hash.to_string(),
        buffer,
        warnings,
        notifying,
        fingerprint,
        screens,
        stop,
        alive,
        task,
    })
}

fn access(options: &Options, address: SocketAddr, dir: &Path, auth: Arc<Auth>) -> Result<(Access, Option<String>), Error> {
    let loopback = address.ip().is_loopback();
    let tls = if loopback { None } else { Some(tls::prepare(options.tls.clone(), dir, address.ip())?) };
    if let Some(tls) = &tls {
        log::info!(
            "tls certificate={} fingerprint_sha256={} cert={}",
            quoted(tls.origin.name()),
            tls.fingerprint,
            quoted(&tls.pair.cert.display().to_string())
        );
    }
    let local = options.sim && loopback;
    let hint = first_user_hint_for(dir);
    if !local && !auth.has_users().map_err(|e| Error::Refused(e.to_string()))? {
        log::warn!("no user can log in yet; {hint}");
    }
    let fingerprint = tls.as_ref().map(|t| t.fingerprint.clone());
    Ok((Access::new(auth, local, tls.map(|t| t.acceptor), hint), fingerprint))
}

fn first_user_hint_for(dir: &Path) -> String {
    let named = (dir != data_dir(None)).then(|| quoted(&dir.display().to_string()).into_owned());
    first_user_hint(named.as_deref())
}

struct Started<'a> {
    site: &'a str,
    hash: &'a str,
    address: SocketAddr,
    data_dir: &'a Path,
    sim: bool,
    notifying: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub tags: usize,
    pub connections: usize,
    pub alarms: usize,
}

#[must_use]
pub fn counts(project: &Project) -> Counts {
    Counts { tags: project.tags.len(), connections: project.connections.len(), alarms: project.tags.values().map(|t| t.alarms.len()).sum() }
}

#[must_use]
fn short_hash(hash: &str) -> &str {
    hash.get(..8).unwrap_or(hash)
}

fn log_started(started: &Started<'_>, counts: &Counts) {
    let data_dir = started.data_dir.display().to_string();
    let config = short_hash(started.hash);
    log::info!(
        "site started site={} version={} config={config} tags={} connections={} alarms={} sources={} data_dir={} listen={} notifications={}",
        quoted(started.site),
        env!("CARGO_PKG_VERSION"),
        counts.tags,
        counts.connections,
        counts.alarms,
        if started.sim { "simulator" } else { "devices" },
        quoted(&data_dir),
        started.address,
        quoted(started.notifying.unwrap_or("off")),
    );
}

fn log_store_warnings(warnings: &[String], buffer: &BufferStore) {
    for warning in warnings {
        log::warn!("{warning}");
    }
    match buffer {
        BufferStore::Opened | BufferStore::Memory => {}
        BufferStore::Quarantined(path) => {
            log::warn!("edge buffer store was unreadable and was quarantined moved_to={}", quoted(&path.display().to_string()));
        }
        BufferStore::Unavailable(why) => log::error!("edge buffer store unavailable; buffering in memory only error={}", quoted(why)),
    }
}

struct Parts {
    server: Arc<Server>,
    history: History,
    http: Http,
    edge: iron_edge::Running,
    data: DataReceiver,
    clock: Arc<dyn Clock>,
    notifications: Option<Subsystem>,
    service: Subsystem,
    watch: ConnectionWatch,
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

fn tell_what_was_deleted(done: &Maintained) -> bool {
    let Maintained { samples_deleted, buckets_deleted, alarm_events_deleted, .. } = *done;
    if samples_deleted + buckets_deleted + alarm_events_deleted == 0 {
        return false;
    }
    log::info!(
        "history older than its retention is deleted samples={samples_deleted} averages={buckets_deleted} alarm_events={alarm_events_deleted}; \
         the periods are set under `retention:` in config/historian.yaml"
    );
    true
}

async fn maintain(history: History, clock: Arc<dyn Clock>) -> Infallible {
    let mut failures = Throttle::new(QUIET);
    let key = "historian maintenance";
    let mut told_what_was_deleted = false;
    loop {
        let history = history.clone();
        let now = clock.now();
        let outcome = tokio::task::spawn_blocking(move || {
            history.lock().unwrap_or_else(PoisonError::into_inner).maintain(now).map_err(|e| e.to_string())
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
        let pending = match outcome {
            Ok(done) => {
                if !told_what_was_deleted {
                    told_what_was_deleted = tell_what_was_deleted(&done);
                }
                if failures.forget(&key).is_some() {
                    log::info!("historian maintenance works again");
                }
                done.rollups_pending
            }
            Err(error) => {
                if let Some(admitted) = failures.admit(&key, std::time::Instant::now()) {
                    log::error!("historian maintenance failed error={} suppressed={}", quoted(&error), admitted.suppressed);
                }
                false
            }
        };
        tokio::time::sleep(if pending { TICK } else { MAINTENANCE }).await;
    }
}

fn maintainer(history: History, clock: Arc<dyn Clock>) -> Subsystem {
    Subsystem::spawn("historian maintenance", CLOSE_GRACE, move |stop| async move {
        tokio::select! {
            () = stop.asked() => Ok(()),
            never = maintain(history, clock) => match never {},
        }
    })
}

fn ticker(server: Arc<Server>) -> Subsystem {
    Subsystem::spawn("schedule", CLOSE_GRACE, move |stop| async move {
        tokio::select! {
            () = stop.asked() => Ok(()),
            failed = tick(server) => Err(failed.to_string()),
        }
    })
}

fn connections(watch: ConnectionWatch) -> Subsystem {
    Subsystem::spawn("connection watch", CLOSE_GRACE, move |stop| async move {
        tokio::select! {
            () = stop.asked() => {}
            () = watch.run() => {}
        }
        Ok(())
    })
}

fn intake(server: Arc<Server>, mut data: DataReceiver) -> Subsystem {
    Subsystem::spawn("intake", DRAIN_GRACE, move |stop| async move {
        iron_server::run_until(&mut data, server, MAX_BATCH, stop.asked()).await.map_err(|e| e.to_string())
    })
    .returning_unasked_means("the transport closed")
}

fn edge(running: iron_edge::Running) -> Subsystem {
    Subsystem::spawn("edge", DRAIN_GRACE + CLOSE_GRACE, move |stop| async move {
        match running.run_until(stop.asked(), DRAIN_GRACE).await {
            Stopped::Drained => Ok(()),
            Stopped::CutOff => {
                subsystem::cut_off("edge");
                Ok(())
            }
            Stopped::Ended(reason) => Err(reason),
        }
    })
}

struct Http {
    listener: tokio::net::TcpListener,
    api: Arc<Api>,
    beside: axum::Router,
    closer: api::Closer,
    stopping: watch::Receiver<Option<u16>>,
}

fn http(http: Http) -> Subsystem {
    Subsystem::spawn("http", CLOSE_GRACE * 3, move |stop| async move {
        let Http { listener, api, beside, closer, stopping } = http;
        let (quit, quitting) = watch::channel(false);
        let serving = api::serve_with(listener, api, beside, raised(quitting));
        tokio::pin!(serving);
        tokio::select! {
            () = stop.asked() => {}
            served = &mut serving => return served.map_err(|e| e.to_string()),
        }
        closer.close_with(stopping.borrow().unwrap_or(api::GOING_AWAY));
        quit.send_replace(true);
        let served = serving.await;
        let _ = tokio::time::timeout(CLOSE_GRACE, closer.closed()).await;
        served.map_err(|e| e.to_string())
    })
}

fn register_subsystems(parts: Parts) -> Subsystems {
    let Parts { server, history, http: served, edge: running, data, clock, notifications, service, watch } = parts;
    let mut subsystems = Subsystems::default();
    subsystems.register(maintainer(history, clock));
    subsystems.register(ticker(server.clone()));
    subsystems.register(intake(server, data));
    subsystems.register(service);
    subsystems.register(connections(watch));
    subsystems.register(edge(running));
    notifications.into_iter().for_each(|s| subsystems.register(s));
    subsystems.register(http(served));
    subsystems
}

async fn stopped(mut stop: watch::Receiver<Option<u16>>) {
    let code = stop.wait_for(Option::is_some).await.ok().and_then(|code| *code).unwrap_or(api::GOING_AWAY);
    log::info!("site stopping reason={}", if code == api::SERVICE_RESTART { "reload" } else { "shutdown" });
}

async fn operate(subsystems: Subsystems, stopping: watch::Receiver<Option<u16>>, sole_use: Option<SiteLock>) -> Result<(), Error> {
    let ran = subsystems.run_until(stopped(stopping)).await;
    drop(sole_use);
    ran.map_err(|failure| Error::Stopped(failure.to_string()))?;
    log::info!("site stopped");
    Ok(())
}

fn interrupted() -> impl Future<Output = ()> {
    let signal = listen_for_signals();
    async move {
        let name = signal.await;
        log::info!("shutdown requested signal={name}");
    }
}

#[cfg(unix)]
fn listen_for_signals() -> impl Future<Output = &'static str> {
    use tokio::signal::unix::{signal, SignalKind};
    let interrupt = signal(SignalKind::interrupt());
    let terminate = signal(SignalKind::terminate());
    async move {
        match (interrupt, terminate) {
            (Ok(mut interrupt), Ok(mut terminate)) => {
                tokio::select! {
                    _ = interrupt.recv() => "SIGINT",
                    _ = terminate.recv() => "SIGTERM",
                }
            }
            _ => {
                let _ = tokio::signal::ctrl_c().await;
                "SIGINT"
            }
        }
    }
}

#[cfg(not(unix))]
fn listen_for_signals() -> impl Future<Output = &'static str> {
    async {
        let _ = tokio::signal::ctrl_c().await;
        "Ctrl-C"
    }
}

fn run_to_exit<F: Future<Output = Result<(), Error>>>(work: F) -> Result<(), Error> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| Error::Refused(format!("cannot start the async runtime: {e}")))?;
    let ran = runtime.block_on(work);
    runtime.shutdown_timeout(CLOSE_GRACE);
    ran
}

pub fn run(options: Options, ready: impl FnOnce(&Site)) -> Result<(), Error> {
    run_to_exit(async move {
        let site = start(options).await?;
        let stop = interrupted();
        ready(&site);
        let supervised = supervise(&site);
        let ran = site.until(stop).await;
        if let Some(supervised) = supervised {
            let _ = supervised.await;
        }
        ran
    })
}

#[cfg(unix)]
#[must_use]
fn service_status(site: &Site) -> String {
    format!(
        "site {} version {} config {} listening on {}",
        site.site,
        env!("CARGO_PKG_VERSION"),
        short_hash(&site.config_hash),
        site.address
    )
}

#[cfg(unix)]
fn supervise(site: &Site) -> Option<JoinHandle<()>> {
    let mut manager = systemd::ServiceManager::connect(&systemd::Environment::read(), std::process::id())?;
    manager.ready(&service_status(site));
    Some(tokio::spawn(manager.keep_alive(site.alive())))
}

#[cfg(not(unix))]
fn supervise(_: &Site) -> Option<JoinHandle<()>> {
    None
}

#[cfg(test)]
mod tests {
    use std::future::pending;

    use super::*;
    use crate::subsystem::Failure;

    #[test]
    fn req_drv_046_a_password_is_used_exactly_as_it_is_set() {
        assert_eq!(verbatim(Some(" pass word ".into())).as_deref(), Some(" pass word "));
        assert_eq!(verbatim(Some(String::new())), None);
    }

    #[tokio::test]
    async fn req_dep_019_the_intake_wiring_fails_the_site_by_name_when_the_transport_closes() {
        let project = Project::default();
        let clock: Arc<dyn Clock> = Arc::new(iron_transport::SystemClock);
        let Bus { data, .. } = in_process(Config::new("site", "h", Vec::new()), clock.clone()).unwrap();
        let journal = AlarmJournal::open_in_memory(&project).unwrap();
        let server = Arc::new(Server::new(&project, &[], DEFAULT_PUBLISH_HEARTBEAT, journal, clock));
        let mut subsystems = Subsystems::default();
        subsystems.register(intake(server, data));
        let stopped = tokio::time::timeout(CLOSE_GRACE, subsystems.run_until(pending())).await.expect("a closed transport stops the site");
        assert_eq!(stopped, Err(Failure { subsystem: "intake", reason: "the transport closed".to_string() }));
    }
}
