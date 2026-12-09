use std::io::Write;
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use iron_runtime::process_log::{self, LevelFilter, Output, QUEUE};
use log::{Level, Record};

const CHILD: &str = "IRON_PROCESS_LOG_PANIC_CHILD";
const SECRET: &str = "555555555:AAHpanic-secret-value";
const OFF_TEST: &str = "req_dep_015_a_panic_is_written_to_stderr_redacted_even_when_the_log_is_off";

#[derive(Clone, Default)]
struct Gate {
    open: Arc<(Mutex<bool>, Condvar)>,
    written: Arc<Mutex<Vec<u8>>>,
}

impl Gate {
    fn open(&self) {
        let (open, changed) = &*self.open;
        *open.lock().unwrap_or_else(PoisonError::into_inner) = true;
        changed.notify_all();
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.written.lock().unwrap_or_else(PoisonError::into_inner)).into_owned()
    }
}

impl Write for Gate {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let (open, changed) = &*self.open;
        let mut is_open = open.lock().unwrap_or_else(PoisonError::into_inner);
        while !*is_open {
            is_open = changed.wait(is_open).unwrap_or_else(PoisonError::into_inner);
        }
        self.written.lock().unwrap_or_else(PoisonError::into_inner).extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn record(n: usize) {
    log::logger().log(
        &Record::builder()
            .args(format_args!("event n={n}"))
            .level(Level::Warn)
            .target("iron_edge::report")
            .module_path(Some("iron_edge::report"))
            .build(),
    );
}

#[test]
fn req_dep_013_a_blocked_output_never_blocks_the_caller_and_the_loss_is_counted() {
    if std::env::var_os(CHILD).is_some() {
        return;
    }
    static GATE: OnceLock<Gate> = OnceLock::new();
    let gate = GATE.get_or_init(|| {
        let gate = Gate::default();
        process_log::install(LevelFilter::Info, Output::Writer(Box::new(gate.clone())), Vec::new()).unwrap();
        gate
    });
    let calls = QUEUE * 3;
    let began = Instant::now();
    for n in 0..calls {
        record(n);
    }
    let took = began.elapsed();
    assert!(took < Duration::from_secs(2), "{calls} log calls against a blocked output took {took:?}");
    gate.open();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !gate.text().contains("dropped=") && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    process_log::flush();
    let text = gate.text();
    let dropped = text.lines().find(|l| l.contains("dropped=")).unwrap_or_else(|| panic!("no dropped line in {} bytes", text.len()));
    assert!(dropped.starts_with("warn runtime: process log output was blocked dropped="), "{dropped}");
    let count: usize = dropped.rsplit('=').next().unwrap().parse().unwrap();
    let kept = text.lines().filter(|l| l.starts_with("warn edge: event n=")).count();
    assert!(count > 0 && kept > 0, "dropped {count}, kept {kept}");
    assert_eq!(count + kept, calls, "every call is either written or counted");
}

#[test]
fn req_dep_015_a_panic_is_written_to_stderr_redacted_even_when_the_log_is_off() {
    if std::env::var_os(CHILD).is_some() {
        process_log::install(LevelFilter::Off, Output::Stderr, vec![SECRET.to_string()]).unwrap();
        panic!("the child panics with {SECRET}");
    }
    let out = Command::new(std::env::current_exe().unwrap())
        .args([OFF_TEST, "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD, "1")
        .env_remove("JOURNAL_STREAM")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "the child panicked: {err}");
    let line = err.lines().find(|l| l.starts_with("error runtime: panic ")).unwrap_or_else(|| panic!("the panic is silent:\n{err}"));
    assert!(line.contains("message=\"the child panics with <secret>\""), "{line}");
    assert!(!err.contains(SECRET), "{err}");
}
