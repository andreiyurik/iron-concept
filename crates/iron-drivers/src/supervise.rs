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
            Ok(End::ConnectFailed) if !outage_reported => {
                outage_reported = true;
                let outcomes = (0..link.points).map(|i| (i, Outcome::Unreachable)).collect();
                if !link.reading(Instant::now(), outcomes).await {
                    return;
                }
            }
            Ok(End::ConnectFailed | End::Failed) => {}
            Err(e) if e.is_panic() => link.health.restarted(),
            Err(_) => return,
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
