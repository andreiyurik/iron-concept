use std::fmt;
use std::future::{poll_fn, Future};
use std::pin::Pin;
use std::task::Poll;
use std::time::Duration;

use iron_domain::report::quoted;
use tokio::sync::watch;
use tokio::task::{JoinError, JoinHandle};

pub type Outcome = Result<(), String>;

pub struct Stop(watch::Receiver<bool>);

impl Stop {
    pub async fn asked(mut self) {
        let _ = self.0.wait_for(|asked| *asked).await;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub subsystem: &'static str,
    pub reason: String,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.subsystem, self.reason)
    }
}

pub const ENDED_UNASKED: &str = "ended without being asked to stop";

pub struct Subsystem {
    name: &'static str,
    grace: Duration,
    returned_unasked: &'static str,
    stop: watch::Sender<bool>,
    task: JoinHandle<Outcome>,
}

impl Subsystem {
    pub fn spawn<R, F>(name: &'static str, grace: Duration, run: R) -> Subsystem
    where
        R: FnOnce(Stop) -> F,
        F: Future<Output = Outcome> + Send + 'static,
    {
        let (stop, asked) = watch::channel(false);
        Subsystem { name, grace, returned_unasked: ENDED_UNASKED, stop, task: tokio::spawn(run(Stop(asked))) }
    }

    #[must_use]
    pub fn returning_unasked_means(mut self, reason: &'static str) -> Subsystem {
        self.returned_unasked = reason;
        self
    }

    async fn stop(mut self) -> Option<Failure> {
        self.stop.send_replace(true);
        match tokio::time::timeout(self.grace, &mut self.task).await {
            Ok(ended) => failed_reason(ended).map(|reason| Failure { subsystem: self.name, reason }),
            Err(_) => {
                self.task.abort();
                let _ = self.task.await;
                cut_off(self.name, self.grace);
                None
            }
        }
    }
}

pub fn cut_off(subsystem: &str, grace: Duration) {
    log::warn!("subsystem did not stop within its grace and was cut off subsystem={subsystem} grace_ms={}", grace.as_millis());
}

fn failed_reason(ended: Result<Outcome, JoinError>) -> Option<String> {
    match ended {
        Ok(Ok(())) => None,
        Ok(Err(reason)) => Some(reason),
        Err(e) => Some(e.to_string()),
    }
}

fn unasked_reason(ended: Result<Outcome, JoinError>, returned: &str) -> String {
    failed_reason(ended).unwrap_or_else(|| returned.to_string())
}

pub struct Subsystems {
    started: Vec<Subsystem>,
    alive: watch::Sender<bool>,
}

impl Default for Subsystems {
    fn default() -> Self {
        Subsystems { started: Vec::new(), alive: watch::channel(true).0 }
    }
}

impl Subsystems {
    pub fn start(&mut self, subsystem: Subsystem) {
        self.started.push(subsystem);
    }

    #[must_use]
    pub fn alive(&self) -> watch::Receiver<bool> {
        self.alive.subscribe()
    }

    pub async fn run_until<F: Future<Output = ()>>(mut self, stop: F) -> Result<(), Failure> {
        let unasked = tokio::select! {
            () = stop => None,
            failure = self.ended_unasked() => Some(failure),
        };
        let failures = self.stop().await;
        unasked.into_iter().chain(failures).next().map_or(Ok(()), Err)
    }

    async fn ended_unasked(&mut self) -> Failure {
        let (index, ended) = poll_fn(|cx| {
            let ready = self.started.iter_mut().enumerate().find_map(|(index, s)| match Pin::new(&mut s.task).poll(cx) {
                Poll::Ready(ended) => Some((index, ended)),
                Poll::Pending => None,
            });
            ready.map_or(Poll::Pending, Poll::Ready)
        })
        .await;
        let ended_one = self.started.remove(index);
        let failure = Failure { subsystem: ended_one.name, reason: unasked_reason(ended, ended_one.returned_unasked) };
        log::error!("subsystem stopped unasked; stopping the site subsystem={} reason={}", failure.subsystem, quoted(&failure.reason));
        failure
    }

    async fn stop(self) -> Vec<Failure> {
        self.alive.send_replace(false);
        let mut failures = Vec::new();
        for subsystem in self.started.into_iter().rev() {
            if let Some(failure) = subsystem.stop().await {
                log::error!("subsystem failed while stopping subsystem={} reason={}", failure.subsystem, quoted(&failure.reason));
                failures.push(failure);
            }
        }
        failures
    }
}
