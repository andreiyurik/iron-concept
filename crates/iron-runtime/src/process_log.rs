use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use iron_config::protocol::Protocol;
pub use log::LevelFilter;
use log::{Level, Log, Metadata, Record};

pub const LEVEL_VARIABLE: &str = "IRON_LOG";
pub const JOURNAL_VARIABLE: &str = "JOURNAL_STREAM";
pub const OWN_CRATES: &str = "iron_";
pub const LEVELS: &str = "off, error, warn, info, debug, trace";
pub const QUEUE: usize = 1024;
pub const FLUSH_WAIT: Duration = Duration::from_secs(1);
pub const SHORTEST_SECRET: usize = 8;
pub const REDACTED: &str = "<secret>";

static INSTALLED: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Plain,
    Journal,
}

pub enum Output {
    Stderr,
    Writer(Box<dyn Write + Send>),
}

enum Message {
    Line(String),
    Flush(SyncSender<()>),
}

struct ProcessLog {
    level: LevelFilter,
    style: Style,
    secrets: Vec<String>,
    queue: SyncSender<Message>,
    dropped: Arc<AtomicU64>,
}

#[must_use]
pub fn own(target: &str) -> bool {
    target.starts_with(OWN_CRATES)
}

#[must_use]
pub fn subsystem(module_path: &str) -> &str {
    let krate = module_path.split("::").next().unwrap_or(module_path);
    krate.strip_prefix(OWN_CRATES).unwrap_or(krate)
}

#[must_use]
pub fn priority(level: Level) -> u8 {
    match level {
        Level::Error => 3,
        Level::Warn => 4,
        Level::Info => 6,
        Level::Debug | Level::Trace => 7,
    }
}

#[must_use]
pub fn line(style: Style, level: Level, subsystem: &str, message: &str) -> String {
    let prefix = match style {
        Style::Journal => format!("<{}>", priority(level)),
        Style::Plain => String::new(),
    };
    let word = level.as_str().to_ascii_lowercase();
    let mut out = String::new();
    for (i, part) in message.split('\n').enumerate() {
        let indent = if i == 0 { "" } else { "  " };
        let clean: String = part.chars().map(|c| if c.is_control() && c != '\t' { '?' } else { c }).collect();
        out.push_str(&format!("{prefix}{word} {subsystem}: {indent}{clean}\n"));
    }
    out
}

#[must_use]
pub fn redact(text: &str, secrets: &[String]) -> String {
    secrets.iter().filter(|s| s.len() >= SHORTEST_SECRET).fold(text.to_string(), |text, secret| text.replace(secret.as_str(), REDACTED))
}

fn is_password_variable(name: &str) -> bool {
    Protocol::ALL.iter().filter_map(|p| p.password_prefix()).any(|prefix| name.starts_with(prefix))
}

#[must_use]
pub fn secrets_from_env() -> Vec<String> {
    [iron_config::TELEGRAM_TOKEN_VARIABLE, iron_config::model::PING_URL_VARIABLE]
        .iter()
        .map(ToString::to_string)
        .chain(std::env::vars_os().filter_map(|(name, _)| name.into_string().ok()).filter(|n| is_password_variable(n)))
        .filter_map(|name| std::env::var(name).ok())
        .map(|value| value.trim().to_string())
        .filter(|value| value.len() >= SHORTEST_SECRET)
        .collect()
}

#[must_use]
pub fn dropped_line(style: Style, dropped: u64) -> String {
    line(style, Level::Warn, "runtime", &format!("process log output was blocked dropped={dropped}"))
}

impl ProcessLog {
    fn send(&self, message: Message) -> bool {
        match self.queue.try_send(message) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                self.dropped.fetch_add(1, Ordering::SeqCst);
                false
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    }

    fn wait_for_writer(&self) {
        let deadline = Instant::now() + FLUSH_WAIT;
        let (done, written) = mpsc::sync_channel(1);
        let mut message = Message::Flush(done);
        loop {
            match self.queue.try_send(message) {
                Ok(()) => break,
                Err(TrySendError::Full(back)) if Instant::now() < deadline => {
                    message = back;
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => return,
            }
        }
        let _ = written.recv_timeout(deadline.saturating_duration_since(Instant::now()));
    }
}

impl Log for ProcessLog {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level() <= self.level && own(metadata.target())
    }

    fn log(&self, record: &Record<'_>) {
        let Some(module) = record.module_path().filter(|m| own(m)) else { return };
        if !self.enabled(record.metadata()) {
            return;
        }
        let message = redact(&record.args().to_string(), &self.secrets);
        self.send(Message::Line(line(self.style, record.level(), subsystem(module), &message)));
    }

    fn flush(&self) {
        self.wait_for_writer();
    }
}

fn write(out: &mut dyn Write, text: &str) {
    let _ = out.write_all(text.as_bytes());
    let _ = out.flush();
}

fn serve(mut out: Box<dyn Write + Send>, queue: Receiver<Message>, dropped: Arc<AtomicU64>, style: Style) {
    for message in queue {
        match message {
            Message::Line(text) => write(&mut *out, &text),
            Message::Flush(done) => {
                let _ = done.try_send(());
            }
        }
        let lost = dropped.swap(0, Ordering::SeqCst);
        if lost > 0 {
            write(&mut *out, &dropped_line(style, lost));
        }
    }
}

fn parse(text: &str, shown: &str) -> Result<LevelFilter, String> {
    text.trim().parse().map_err(|_| format!("{shown}: write one of {LEVELS}"))
}

pub fn level(flag: Option<&str>, default: LevelFilter) -> Result<LevelFilter, String> {
    if let Some(text) = flag {
        return parse(text, &format!("--log {text}"));
    }
    match std::env::var(LEVEL_VARIABLE) {
        Ok(text) if !text.trim().is_empty() => parse(&text, &format!("{LEVEL_VARIABLE}={text}")),
        _ => Ok(default),
    }
}

#[must_use]
pub fn journal_matches(stream: &str, device: u64, inode: u64) -> bool {
    let Some((d, i)) = stream.trim().split_once(':') else { return false };
    d.parse() == Ok(device) && i.parse() == Ok(inode)
}

#[cfg(unix)]
#[must_use]
pub fn stderr_style() -> Style {
    use std::os::fd::AsFd;
    use std::os::unix::fs::MetadataExt;
    let Ok(stream) = std::env::var(JOURNAL_VARIABLE) else { return Style::Plain };
    let meta = std::io::stderr().as_fd().try_clone_to_owned().and_then(|fd| std::fs::File::from(fd).metadata());
    match meta {
        Ok(meta) if journal_matches(&stream, meta.dev(), meta.ino()) => Style::Journal,
        _ => Style::Plain,
    }
}

#[cfg(not(unix))]
#[must_use]
pub fn stderr_style() -> Style {
    Style::Plain
}

fn panic_message(info: &std::panic::PanicHookInfo<'_>) -> String {
    let thread = std::thread::current();
    let name = thread.name().unwrap_or("unnamed");
    let at = info.location().map_or_else(|| "unknown".to_string(), |l| format!("{}:{}", l.file(), l.line()));
    let payload = info.payload();
    let what = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("a non-text payload");
    format!(
        "panic thread={} at={} message={}",
        iron_domain::report::quoted(name),
        iron_domain::report::quoted(&at),
        iron_domain::report::quoted(what)
    )
}

#[must_use]
pub fn panic_straight_to_stderr(to_stderr: bool, error_enabled: bool) -> bool {
    to_stderr && !error_enabled
}

pub fn install(level: LevelFilter, output: Output, secrets: Vec<String>) -> Result<(), String> {
    let (style, out, to_stderr): (Style, Box<dyn Write + Send>, bool) = match output {
        Output::Stderr => (stderr_style(), Box::new(std::io::stderr()), true),
        Output::Writer(writer) => (Style::Plain, writer, false),
    };
    let (queue, served) = mpsc::sync_channel(QUEUE);
    let dropped = Arc::new(AtomicU64::new(0));
    let hidden = secrets.clone();
    let logger: &'static ProcessLog = Box::leak(Box::new(ProcessLog { level, style, secrets, queue, dropped: dropped.clone() }));
    log::set_logger(logger).map_err(|_| "a process log is already installed".to_string())?;
    std::thread::Builder::new()
        .name("iron-log".to_string())
        .spawn(move || serve(out, served, dropped, style))
        .map_err(|e| format!("cannot start the process log thread: {e}"))?;
    log::set_max_level(level);
    INSTALLED.store(true, Ordering::SeqCst);
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let error_enabled = log::log_enabled!(Level::Error);
        let message = panic_message(info);
        if error_enabled {
            log::error!("{message}");
            log::logger().flush();
        }
        if panic_straight_to_stderr(to_stderr, error_enabled) {
            aside(line(style, Level::Error, "runtime", &redact(&message, &hidden)));
        }
        if !to_stderr {
            previous(info);
        }
    }));
    log::debug!("process log installed level={} journal={}", level.as_str().to_ascii_lowercase(), style == Style::Journal);
    Ok(())
}

pub fn flush() {
    log::logger().flush();
}

pub fn fatal(message: &str) {
    if INSTALLED.load(Ordering::SeqCst) && log::log_enabled!(Level::Error) {
        log::error!("{message}");
        flush();
    } else {
        aside(format_args!("iron: {message}\n"));
    }
}

pub fn aside(text: impl std::fmt::Display) {
    let mut reader = std::io::stderr().lock();
    let _reader_may_have_left = write!(reader, "{text}").and_then(|()| reader.flush());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn req_dep_013_one_event_is_one_line_with_level_and_subsystem_and_no_escape_codes() {
        assert_eq!(line(Style::Plain, Level::Info, "edge", "connection up alias=plc_1"), "info edge: connection up alias=plc_1\n");
        assert_eq!(line(Style::Plain, Level::Warn, "edge", "x\u{1b}[31my"), "warn edge: x?[31my\n");
    }

    #[test]
    fn req_dep_013_the_journal_gets_the_syslog_priority_on_every_line() {
        assert_eq!(line(Style::Journal, Level::Error, "runtime", "a\nb"), "<3>error runtime: a\n<3>error runtime:   b\n");
        assert_eq!(line(Style::Journal, Level::Warn, "edge", "w"), "<4>warn edge: w\n");
        assert_eq!(line(Style::Journal, Level::Info, "edge", "i"), "<6>info edge: i\n");
        assert_eq!(line(Style::Journal, Level::Debug, "edge", "d"), "<7>debug edge: d\n");
    }

    #[test]
    fn req_dep_013_the_journal_is_recognized_only_by_its_own_stream() {
        assert!(journal_matches("8:41234", 8, 41234));
        assert!(!journal_matches("8:41234", 8, 41235));
        assert!(!journal_matches("garbage", 8, 41234));
        assert!(!journal_matches("", 0, 0));
    }

    #[test]
    fn req_dep_017_only_irons_own_crates_are_printed() {
        assert!(own("iron_edge::agent"));
        assert!(own("iron_runtime"));
        assert!(!own("ureq::run"));
        assert!(!own("rustls::client"));
        assert!(!own("ironclad"));
        assert_eq!(subsystem("iron_edge::report"), "edge");
        assert_eq!(subsystem("iron_runtime"), "runtime");
    }

    #[test]
    fn req_dep_014_a_level_is_one_of_six_words() {
        assert_eq!(level(Some("debug"), LevelFilter::Info), Ok(LevelFilter::Debug));
        assert_eq!(level(Some("WARN"), LevelFilter::Info), Ok(LevelFilter::Warn));
        assert_eq!(level(Some("off"), LevelFilter::Info), Ok(LevelFilter::Off));
        let refused = level(Some("loud"), LevelFilter::Info).unwrap_err();
        assert!(refused.contains("--log loud") && refused.contains(LEVELS), "{refused}");
    }

    #[test]
    fn req_dep_017_a_configured_secret_is_redacted_from_any_line_and_a_short_one_is_ignored() {
        let secrets = vec!["123456789:AAHsecret".to_string(), "abc".to_string()];
        assert_eq!(redact("panic message=\"bad token 123456789:AAHsecret\" abc", &secrets), "panic message=\"bad token <secret>\" abc");
    }

    #[test]
    fn req_drv_046_073_the_password_variable_of_every_protocol_is_a_secret() {
        assert!(is_password_variable("IRON_OPCUA_PASSWORD_PLC") && is_password_variable("IRON_MQTT_PASSWORD_BROKER"));
        assert!(!is_password_variable("IRON_LOG"));
    }

    #[test]
    fn req_dep_015_a_panic_reaches_stderr_even_when_the_log_is_off() {
        assert!(panic_straight_to_stderr(true, false));
        assert!(!panic_straight_to_stderr(true, true));
        assert!(!panic_straight_to_stderr(false, false));
    }
}
