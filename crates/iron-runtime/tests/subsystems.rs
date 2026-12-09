mod common;

use std::future::{pending, ready};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use common::{plant, start, Captured};
use iron_runtime::subsystem::{Failure, Outcome, Stop, Subsystem, Subsystems, ENDED_UNASKED};
use tokio::sync::oneshot::error::TryRecvError;
use tokio::sync::{oneshot, watch};

const BOUND: Duration = Duration::from_secs(1);
const NEVER_ENDS: Duration = Duration::from_secs(10);

fn log() -> &'static Captured {
    static LOG: OnceLock<Captured> = OnceLock::new();
    LOG.get_or_init(|| Captured::install(Vec::new()))
}

fn until_stopped(name: &'static str) -> Subsystem {
    Subsystem::spawn(name, BOUND, |stop| async move {
        stop.asked().await;
        Ok(())
    })
}

fn ending<F>(name: &'static str, body: F) -> Subsystem
where
    F: std::future::Future<Output = Outcome> + Send + 'static,
{
    Subsystem::spawn(name, BOUND, |_: Stop| body)
}

async fn run_beside(subsystem: Subsystem) -> Result<(), Failure> {
    let mut subsystems = Subsystems::default();
    subsystems.register(until_stopped("before"));
    subsystems.register(subsystem);
    subsystems.register(until_stopped("after"));
    tokio::time::timeout(NEVER_ENDS, subsystems.run_until(pending())).await.expect("a subsystem that ends unasked stops the site")
}

fn logged(line: &str) {
    let text = log().text();
    assert!(text.contains(line), "expected `{line}` in:\n{text}");
}

#[tokio::test]
async fn req_dep_019_a_subsystem_that_returns_unasked_stops_the_site_and_is_named() {
    log();
    let failure = run_beside(ending("returner", async { Ok(()) })).await.unwrap_err();
    assert_eq!(failure, Failure { subsystem: "returner", reason: ENDED_UNASKED.to_string() });
    logged(&format!("error runtime: subsystem stopped unasked; stopping the site subsystem=returner reason=\"{ENDED_UNASKED}\""));
}

#[tokio::test]
async fn req_dep_019_a_subsystem_that_fails_unasked_stops_the_site_with_its_reason() {
    log();
    let failure = run_beside(ending("failer", async { Err("the transport closed".to_string()) })).await.unwrap_err();
    assert_eq!(failure, Failure { subsystem: "failer", reason: "the transport closed".to_string() });
    logged("error runtime: subsystem stopped unasked; stopping the site subsystem=failer reason=\"the transport closed\"");
}

#[tokio::test]
async fn req_dep_019_a_subsystem_that_panics_stops_the_site_and_is_named() {
    log();
    let failure = run_beside(ending("panicker", async { panic!("boom") })).await.unwrap_err();
    assert_eq!(failure.subsystem, "panicker");
    assert!(failure.reason.contains("panicked with message \"boom\""), "{}", failure.reason);
    logged("error runtime: subsystem stopped unasked; stopping the site subsystem=panicker reason=");
}

#[tokio::test]
async fn req_dep_019_a_subsystem_that_fails_while_stopping_fails_the_site() {
    log();
    let mut subsystems = Subsystems::default();
    subsystems.register(Subsystem::spawn("committer", BOUND, |stop| async move {
        stop.asked().await;
        Err("the last commit failed".to_string())
    }));
    let failure = subsystems.run_until(ready(())).await.unwrap_err();
    assert_eq!(failure, Failure { subsystem: "committer", reason: "the last commit failed".to_string() });
    logged("error runtime: subsystem failed while stopping subsystem=committer reason=\"the last commit failed\"");
}

fn recording(name: &'static str, order: &Arc<Mutex<Vec<String>>>) -> Subsystem {
    let order = order.clone();
    Subsystem::spawn(name, BOUND, move |stop| async move {
        stop.asked().await;
        order.lock().unwrap_or_else(PoisonError::into_inner).push(format!("{name} asked"));
        tokio::time::sleep(Duration::from_millis(20)).await;
        order.lock().unwrap_or_else(PoisonError::into_inner).push(format!("{name} stopped"));
        Ok(())
    })
}

#[tokio::test]
async fn req_dep_018_subsystems_stop_one_at_a_time_in_the_reverse_of_their_registration_order() {
    let order = Arc::new(Mutex::new(Vec::new()));
    let mut subsystems = Subsystems::default();
    for name in ["maintenance", "intake", "edge", "http"] {
        subsystems.register(recording(name, &order));
    }
    subsystems.run_until(ready(())).await.unwrap();
    let order = order.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let expected: Vec<String> = ["http", "edge", "intake", "maintenance"]
        .into_iter()
        .flat_map(|name| [format!("{name} asked"), format!("{name} stopped")])
        .collect();
    assert_eq!(order, expected);
}

#[tokio::test]
async fn req_dep_018_a_subsystem_still_running_after_its_bound_is_cut_off_with_a_warning() {
    log();
    let (held, mut released) = oneshot::channel::<()>();
    let mut subsystems = Subsystems::default();
    subsystems.register(Subsystem::spawn("stubborn", Duration::from_millis(100), move |_: Stop| async move {
        let _held = held;
        pending::<Outcome>().await
    }));
    let stopped = tokio::time::timeout(NEVER_ENDS, subsystems.run_until(ready(()))).await.expect("the bound ends the stop");
    assert_eq!(stopped, Ok(()));
    assert_eq!(released.try_recv(), Err(TryRecvError::Closed), "the cut-off task released what it held before the stop returned");
    logged("warn runtime: subsystem did not stop within its grace and was cut off subsystem=stubborn");
}

fn observing(alive: watch::Receiver<bool>, seen: oneshot::Sender<bool>) -> Subsystem {
    Subsystem::spawn("observer", BOUND, move |stop| async move {
        stop.asked().await;
        let _ = seen.send(*alive.borrow());
        Ok(())
    })
}

#[tokio::test]
async fn req_dep_020_alive_is_false_once_a_subsystem_ends_unasked() {
    let mut subsystems = Subsystems::default();
    let alive = subsystems.alive();
    let (seen, observed) = oneshot::channel();
    subsystems.register(observing(alive.clone(), seen));
    assert!(*alive.borrow(), "every subsystem runs");
    subsystems.register(ending("returner", async { Ok(()) }));
    tokio::time::timeout(NEVER_ENDS, subsystems.run_until(pending())).await.expect("the site stops").unwrap_err();
    assert!(!observed.await.unwrap(), "alive was already false when the others were asked to stop");
}

#[tokio::test(flavor = "multi_thread")]
async fn req_dep_020_a_running_site_is_alive_until_its_stop_begins() {
    let f = plant("alive");
    let site = start(&f).await;
    let alive = site.alive();
    assert!(*alive.borrow());
    site.shutdown().await.unwrap();
    assert!(!*alive.borrow());
}
