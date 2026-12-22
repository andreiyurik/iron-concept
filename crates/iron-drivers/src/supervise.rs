use std::future::Future;
use std::sync::Arc;

use iron_domain::poll::Outcome;
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::backoff::Backoff;
use crate::driver::Event;
use crate::health::Health;
use crate::writes::{refuse_queued, refuse_while_down, Refusable, Writes};

pub(crate) enum End {
    ConnectFailed,
    Failed,
    Closed,
}

pub(crate) struct Link<R> {
    pub alias: Arc<str>,
    pub points: usize,
    pub health: Arc<Health>,
    pub events: mpsc::Sender<Event>,
    pub writes: Writes<R>,
}

impl<R> Link<R> {
    pub async fn emit(&self, event: Event) -> bool {
        self.events.send(event).await.is_ok()
    }

    pub async fn reading(&self, at: Instant, outcomes: Vec<(usize, Outcome)>) -> bool {
        self.emit(Event::Reading { connection: Arc::clone(&self.alias), at, outcomes }).await
    }

    pub async fn notice(&self, what: &'static str, detail: String) -> bool {
        self.emit(Event::Notice { connection: Arc::clone(&self.alias), what, detail }).await
    }
}

pub(crate) trait Session: Send + Sync + 'static {
    type Write: Refusable;
    const HOLDS_VALUES: bool;
    fn link(&self) -> &Link<Self::Write>;
    fn run(self: Arc<Self>) -> impl Future<Output = End> + Send;
}

struct AbortOnDrop(tokio::task::AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(crate) async fn supervise<S: Session>(session: Arc<S>, mut backoff: Backoff) {
    let link = session.link();
    let mut outage_reported = false;
    while !link.events.is_closed() {
        let running = tokio::spawn(Arc::clone(&session).run());
        let guard = AbortOnDrop(running.abort_handle());
        let end = running.await;
        drop(guard);
        if link.health.went_down() {
            backoff.reset();
            outage_reported = false;
        }
        match end {
            Ok(End::Closed) => return,
            Ok(End::ConnectFailed | End::Failed) => {}
            Err(ref e) if e.is_panic() => link.health.restarted(),
            Err(_) => return,
        }
        if S::HOLDS_VALUES || (matches!(end, Ok(End::ConnectFailed)) && !outage_reported) {
            outage_reported = true;
            let outcomes = (0..link.points).map(|i| (i, Outcome::Unreachable)).collect();
            if !link.reading(Instant::now(), outcomes).await {
                return;
            }
        }
        let mut inbox = link.writes.requests.lock().await;
        refuse_queued(&mut inbox);
        tokio::select! {
            () = link.events.closed() => return,
            () = tokio::time::sleep(backoff.next_delay()) => {}
            () = refuse_while_down(&mut inbox) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::*;

    struct NoWrite;

    impl Refusable for NoWrite {
        fn refuse(self) {}
    }

    struct Scripted<const HOLDS: bool> {
        link: Link<NoWrite>,
        runs: AtomicUsize,
        answers: bool,
    }

    impl<const HOLDS: bool> Session for Scripted<HOLDS> {
        type Write = NoWrite;
        const HOLDS_VALUES: bool = HOLDS;

        fn link(&self) -> &Link<NoWrite> {
            &self.link
        }

        async fn run(self: Arc<Self>) -> End {
            if self.answers {
                self.link.health.answered();
            }
            match self.runs.fetch_add(1, Ordering::SeqCst) {
                0 => End::Failed,
                1 => panic!("a driver's bug"),
                _ => End::Closed,
            }
        }
    }

    async fn readings<const HOLDS: bool>(answers: bool) -> Vec<Vec<(usize, Outcome)>> {
        let (events, mut seen) = mpsc::channel(16);
        let health = Arc::new(Health::default());
        let link = Link { alias: Arc::from("plc"), points: 2, health, events, writes: Writes::none() };
        let session = Arc::new(Scripted::<HOLDS> { link, runs: AtomicUsize::new(0), answers });
        supervise(session, Backoff::new(Duration::from_millis(1), Duration::from_millis(1), 1)).await;
        let mut readings = Vec::new();
        while let Ok(Event::Reading { outcomes, .. }) = seen.try_recv() {
            readings.push(outcomes);
        }
        readings
    }

    #[tokio::test]
    async fn req_drv_040_a_session_that_holds_values_leaves_none_behind_when_it_fails_or_panics() {
        let lost = vec![(0, Outcome::Unreachable), (1, Outcome::Unreachable)];
        for answers in [true, false] {
            assert_eq!(readings::<true>(answers).await, [lost.clone(), lost.clone()], "both outages, answered or not");
        }
        assert!(readings::<false>(true).await.is_empty(), "a polled point is reported by the scan that failed");
    }
}
