use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, PoisonError, Weak};
use std::time::Duration;

use iron_config::model::{AlarmInfo, Project};
use iron_domain::path::TagPath;
use iron_domain::publish::{PublishFilter, DEFAULT_PUBLISH_HEARTBEAT};
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage, SampleMessage};
use iron_domain::TagValue;
use iron_domain::{Quality, Value};
use iron_notify::dispatch::{SYSTEM_PRIORITY, TAG_PREFIX};
use iron_notify::telegram::{API_BASE, PING_VARIABLE, TOKEN_VARIABLE};
use iron_notify::{Channel, Dispatch, Event, Hook, HttpPing, Outcome, Ping, Settings, Telegram, Timeouts};
use iron_server::journal::{AlarmView, Entry};
use iron_server::{Notifier, Server, TagState};
use iron_transport::Clock;
use tokio::sync::oneshot;

use crate::subsystem::Subsystem;
use crate::{Error, CLOSE_GRACE};

pub use iron_config::model::{delivery_alarm_tag, notify_health_tags, DELIVERY_ALARM};

pub const NOTIFY_FILE: &str = "notify.db";
pub const SAMPLE_EVERY: Duration = Duration::from_secs(1);
const SHORTEST_WAIT: Duration = Duration::from_millis(10);

#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    #[must_use]
    pub fn new(text: &str) -> Option<Secret> {
        Some(text.trim()).filter(|t| !t.is_empty()).map(|t| Secret(t.to_string()))
    }

    fn from_variable(name: &str) -> Option<Secret> {
        Secret::new(&std::env::var(name).ok()?)
    }

    #[must_use]
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

#[derive(Clone)]
pub struct ChannelFactory(pub Arc<dyn Fn() -> Box<dyn Channel> + Send + Sync>);

impl fmt::Debug for ChannelFactory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ChannelFactory")
    }
}

impl PartialEq for ChannelFactory {
    fn eq(&self, other: &ChannelFactory) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for ChannelFactory {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotifyOptions {
    pub telegram_override: Option<ChannelFactory>,
    pub telegram_token: Option<Secret>,
    pub ping_url: Option<Secret>,
    pub telegram_api: String,
    pub proxy_from_env: bool,
    pub timeouts: Timeouts,
    pub settings: Settings,
}

impl NotifyOptions {
    #[must_use]
    pub fn from_env() -> NotifyOptions {
        NotifyOptions {
            telegram_override: None,
            telegram_token: Secret::from_variable(TOKEN_VARIABLE),
            ping_url: Secret::from_variable(PING_VARIABLE),
            telegram_api: API_BASE.to_string(),
            proxy_from_env: true,
            timeouts: Timeouts::default(),
            settings: Settings::default(),
        }
    }
}

fn delivery_alarm_info(channel: &str) -> AlarmInfo {
    AlarmInfo {
        priority: SYSTEM_PRIORITY,
        message: format!("Alarm notifications over {channel} are not getting through"),
        suppressed_when: None,
        cause: Some(format!("Every attempt to deliver over {channel} has failed for a while: the internet link is down, the bot token was revoked, or the service is unreachable.")),
        consequence: Some("Alarms are shown here but nobody away from this screen is told about them. Queued notifications are sent once delivery works again.".to_string()),
        operator_action: Some(format!(
            "Check the server's internet link and the bot token; the server's log names the last error, and the {TAG_PREFIX}.{channel}.* tags show the queue."
        )),
        adjustable: false,
    }
}

#[derive(Default)]
struct Flags {
    woken: bool,
    stopping: bool,
}

#[derive(Default)]
struct Signal {
    flags: Mutex<Flags>,
    changed: Condvar,
}

impl Signal {
    fn flags(&self) -> std::sync::MutexGuard<'_, Flags> {
        self.flags.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wake(&self) {
        self.flags().woken = true;
        self.changed.notify_all();
    }

    fn stopping(&self) -> bool {
        self.flags().stopping
    }

    fn stop(&self) {
        self.flags().stopping = true;
        self.changed.notify_all();
    }

    fn keeps_running_after(&self, longest: Duration) -> bool {
        let flags = self.flags();
        let (mut flags, _) =
            self.changed.wait_timeout_while(flags, longest, |f| !f.woken && !f.stopping).unwrap_or_else(PoisonError::into_inner);
        flags.woken = false;
        !flags.stopping
    }
}

const STOPPING: &str = "the server is stopping";

struct UntilStopped<T> {
    inner: T,
    signal: Arc<Signal>,
}

impl Channel for UntilStopped<Box<dyn Channel>> {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn ready(&self) -> Result<(), String> {
        self.inner.ready()
    }

    fn send(&mut self, address: &str, html: &str) -> Outcome {
        if self.signal.stopping() {
            return Outcome::Transient(STOPPING.to_string());
        }
        self.inner.send(address, html)
    }

    fn min_interval(&self, address: &str) -> Millis {
        self.inner.min_interval(address)
    }
}

impl Ping for UntilStopped<Box<dyn Ping>> {
    fn ping(&mut self) -> Result<(), String> {
        if self.signal.stopping() {
            return Err(STOPPING.to_string());
        }
        self.inner.ping()
    }
}

struct Waking {
    hook: Hook,
    signal: Arc<Signal>,
}

impl Notifier for Waking {
    fn notify(&mut self, entry: &Entry, alarm: Option<&AlarmView>, value: Option<&TagState>) {
        self.hook.notify(entry, alarm, value);
        self.signal.wake();
    }
}

pub struct Notifications {
    pub summary: String,
    pub subsystem: Subsystem,
}

enum WorkerEnd {
    Returned,
    PanickedAndContained,
}

fn notifier(signal: Arc<Signal>, mut ended: oneshot::Receiver<WorkerEnd>) -> Subsystem {
    Subsystem::spawn("notifier", CLOSE_GRACE, move |stop| async move {
        let asked = stop.asked();
        tokio::pin!(asked);
        let ended_unasked = tokio::select! {
            () = &mut asked => None,
            end = &mut ended => Some(end),
        };
        match ended_unasked {
            None => {
                signal.stop();
                let _ = ended.await;
                Ok(())
            }
            Some(Ok(WorkerEnd::PanickedAndContained)) => {
                asked.await;
                Ok(())
            }
            Some(Ok(WorkerEnd::Returned) | Err(_)) => Err("the notification thread ended".to_string()),
        }
    })
}

fn channels_in_use(project: &Project) -> BTreeSet<String> {
    project.notifications.iter().flat_map(|n| n.recipients.values().map(|r| r.channel.clone())).collect()
}

pub fn attach(
    project: &Project,
    options: &NotifyOptions,
    dir: &Path,
    server: &Arc<Server>,
    clock: Arc<dyn Clock>,
) -> Result<Option<Notifications>, Error> {
    if project.notifications.is_none() {
        return Ok(None);
    }
    let path = dir.join(NOTIFY_FILE);
    let refused = |e: &dyn fmt::Display| Error::Refused(format!("cannot open {}: {e}", path.display()));
    let signal = Arc::new(Signal::default());
    let telegram: Box<dyn Channel> = match &options.telegram_override {
        Some(factory) => (factory.0)(),
        None => {
            let token = options.telegram_token.as_ref().map(|t| t.reveal().to_string());
            Box::new(Telegram::new(&options.telegram_api, token, options.timeouts, options.proxy_from_env))
        }
    };
    let channels: Vec<Box<dyn Channel>> = vec![Box::new(UntilStopped { inner: telegram, signal: signal.clone() })];
    let ping = options.ping_url.as_ref().map(|url| {
        let inner: Box<dyn Ping> = Box::new(HttpPing::new(url.reveal(), options.timeouts, options.proxy_from_env));
        Box::new(UntilStopped { inner, signal: signal.clone() }) as Box<dyn Ping>
    });
    let mut dispatch = Dispatch::open(&path, project, channels, ping, options.settings).map_err(|e| refused(&e))?;
    let used = channels_in_use(project);
    {
        let mut journal = server.journal();
        for (channel, tag) in used.iter().filter_map(|c| Some((c, delivery_alarm_tag(c)?))) {
            journal.add_system_alarm(&tag, DELIVERY_ALARM, delivery_alarm_info(channel)).map_err(|e| refused(&e))?;
        }
    }
    let last_entry = server.journal().last_entry().map_err(|e| refused(&e))?;
    dispatch.leave_untold_what_came_before_the_first_start(last_entry).map_err(|e| refused(&e))?;
    server.add_notifier(Box::new(Waking { hook: dispatch.hook(), signal: signal.clone() }));
    dispatch.catch_up(&server.journal()).map_err(|e| refused(&e))?;
    let (finished, ended) = oneshot::channel();
    let tags = project.notifications.as_ref().map(notify_health_tags).unwrap_or_default();
    let fallback = Fallback { server: Arc::downgrade(server), clock: clock.clone(), used: used.clone(), tags };
    let worker = Worker { dispatch, server: Arc::downgrade(server), clock, signal: signal.clone(), used, filters: BTreeMap::new() };
    std::thread::Builder::new()
        .name("iron-notify".to_string())
        .spawn(move || {
            let end = if std::panic::catch_unwind(AssertUnwindSafe(|| worker.run())).is_err() {
                fallback.worker_failed();
                WorkerEnd::PanickedAndContained
            } else {
                WorkerEnd::Returned
            };
            let _ = finished.send(end);
        })
        .map_err(|e| Error::Refused(format!("cannot start the notification thread: {e}")))?;
    Ok(Some(Notifications { summary: summary(project, options), subsystem: notifier(signal, ended) }))
}

fn summary(project: &Project, options: &NotifyOptions) -> String {
    let recipients = project.notifications.as_ref().map_or(0, |n| n.recipients.len());
    let channels: Vec<String> = channels_in_use(project).into_iter().collect();
    let ping = if options.ping_url.is_some() { "; dead-man's-switch ping on" } else { "" };
    let plural = if recipients == 1 { "" } else { "s" };
    format!("alarms are sent over {} to {recipients} recipient{plural}{ping}", channels.join(", "))
}

fn report(event: &Event) {
    if event.is_error() {
        log::error!("notifications: {event}");
    } else if matches!(event, Event::Failed { .. }) {
        log::warn!("notifications: {event}");
    } else {
        log::info!("notifications: {event}");
    }
}

struct Fallback {
    server: Weak<Server>,
    clock: Arc<dyn Clock>,
    used: BTreeSet<String>,
    tags: Vec<TagPath>,
}

impl Fallback {
    fn worker_failed(&self) {
        log::error!(
            "notifications: the notification thread failed and stopped; no notification is sent until the server restarts, the delivery alarm is raised, and the {TAG_PREFIX}.* tags are BAD"
        );
        let Some(server) = self.server.upgrade() else { return };
        let now = self.clock.now();
        let mut messages: Vec<DataMessage> = self
            .tags
            .iter()
            .map(|tag| {
                let value = tag.as_str().ends_with(".failing").then_some(Value::Bool(true));
                DataMessage::Sample(SampleMessage { tag: tag.clone(), value, quality: Quality::Bad, ts: now, clock_suspect: false })
            })
            .collect();
        {
            let journal = server.journal();
            for tag in self.used.iter().filter_map(|c| delivery_alarm_tag(c)) {
                if !journal.alarm(&tag, DELIVERY_ALARM).is_some_and(|view| view.state.active) {
                    let transition = AlarmTransition::Active;
                    messages.push(DataMessage::Alarm(AlarmEvent { tag, alarm: DELIVERY_ALARM.to_string(), transition, ts: now }));
                }
            }
        }
        if let Err(e) = server.ingest_own(&messages) {
            log::error!("notifications: the delivery alarm could not be recorded: {e}");
        }
    }
}

struct Worker {
    dispatch: Dispatch,
    server: Weak<Server>,
    clock: Arc<dyn Clock>,
    signal: Arc<Signal>,
    used: BTreeSet<String>,
    filters: BTreeMap<TagPath, PublishFilter>,
}

impl Worker {
    fn run(mut self) {
        let mut last_problem = None;
        loop {
            if self.server.strong_count() == 0 {
                return;
            }
            let now = self.clock.now();
            let problem = self.round(now).err();
            if problem.is_some() && problem != last_problem {
                log::error!("notifications: {}", problem.as_deref().unwrap_or_default());
            } else if problem.is_none() && last_problem.is_some() {
                log::info!("notifications: the notifier works again");
            }
            let wait = match (&problem, self.dispatch.next_wake(now)) {
                (None, Some(at)) => at.saturating_since(now).to_duration().min(SAMPLE_EVERY),
                _ => SAMPLE_EVERY,
            };
            last_problem = problem;
            if !self.signal.keeps_running_after(wait.max(SHORTEST_WAIT)) {
                return;
            }
        }
    }

    fn round(&mut self, now: Timestamp) -> Result<(), String> {
        if self.dispatch.behind() {
            let server = self.server.upgrade().ok_or("the server stopped")?;
            self.dispatch.catch_up(&server.journal()).map_err(|e| e.to_string())?;
        }
        let pumped = self.dispatch.pump(now).map_err(|e| e.to_string());
        if self.signal.stopping() {
            return Ok(());
        }
        for event in self.dispatch.take_events() {
            report(&event);
        }
        let server = self.server.upgrade().ok_or("the server stopped")?;
        let mut messages = self.samples(now);
        messages.extend(self.delivery_alarms(&server, now));
        if !messages.is_empty() {
            server.ingest_own(&messages).map_err(|e| e.to_string())?;
        }
        pumped
    }

    fn samples(&mut self, now: Timestamp) -> Vec<DataMessage> {
        let mut messages = Vec::new();
        for TagValue { tag, value } in self.dispatch.system_tags() {
            let filter = self.filters.entry(tag.clone()).or_insert_with(|| PublishFilter::new(0.0, DEFAULT_PUBLISH_HEARTBEAT, Vec::new()));
            if let Some(stamp) = filter.offer(now, Some(value), Quality::Good) {
                messages.push(DataMessage::Sample(SampleMessage {
                    tag,
                    value: Some(value),
                    quality: Quality::Good,
                    ts: stamp.at,
                    clock_suspect: stamp.restamped,
                }));
            }
        }
        messages
    }

    fn delivery_alarms(&self, server: &Server, now: Timestamp) -> Vec<DataMessage> {
        let journal = server.journal();
        let mut events = Vec::new();
        for channel in &self.used {
            let Some(tag) = delivery_alarm_tag(channel) else { continue };
            let active = journal.alarm(&tag, DELIVERY_ALARM).is_some_and(|view| view.state.active);
            let health = self.dispatch.health(channel);
            let raise = health.is_some_and(|h| h.delivery_alarm);
            let clear = health.is_none_or(|h| !h.failing);
            let transition = match (active, raise, clear) {
                (false, true, _) => AlarmTransition::Active,
                (true, _, true) => AlarmTransition::Rtn,
                _ => continue,
            };
            events.push(DataMessage::Alarm(AlarmEvent { tag, alarm: DELIVERY_ALARM.to_string(), transition, ts: now }));
        }
        events
    }
}
