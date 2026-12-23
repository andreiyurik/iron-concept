use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use iron_domain::poll::Outcome;
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::backoff::Backoff;
use crate::driver::Event;
use crate::health::Health;
use crate::writes::{Inbox, Refusable, Writes};

pub(crate) enum End {
    Failed,
    Closed,
}

pub(crate) struct Link {
    pub alias: Arc<str>,
    pub points: usize,
    pub health: Arc<Health>,
    pub events: mpsc::Sender<Event>,
}

impl Link {
    pub async fn emit(&self, event: Event) -> bool {
        self.events.send(event).await.is_ok()
    }

    pub async fn reading(&self, at: Instant, outcomes: Vec<(usize, Outcome)>) -> bool {
        self.sampled(at, Some(at), outcomes).await
    }

    pub async fn unchanged(&self, at: Instant, outcomes: Vec<(usize, Outcome)>) -> bool {
        self.sampled(at, None, outcomes).await
    }

    pub async fn sampled(&self, at: Instant, sampled: Option<Instant>, outcomes: Vec<(usize, Outcome)>) -> bool {
        self.emit(Event::Reading { connection: Arc::clone(&self.alias), at, sampled, outcomes }).await
    }

    pub async fn notice(&self, what: &'static str, detail: String) -> bool {
        self.tell(what, detail, None, 0).await
    }

    pub async fn tell(&self, what: &'static str, detail: String, payload: Option<String>, repeats: u32) -> bool {
        self.emit(Event::Notice { connection: Arc::clone(&self.alias), what, detail, payload, repeats }).await
    }
}

pub(crate) trait Session: Send + Sync + 'static {
    type Write: Refusable;
    type Open: Send;
    const HOLDS_VALUES: bool;
    fn link(&self) -> &Link;
    fn connect(&self) -> impl Future<Output = Option<Self::Open>> + Send;
    fn serve(&self, open: Self::Open, writes: &mut Inbox<Self::Write>) -> impl Future<Output = End> + Send;
}

struct AbortOnDrop(tokio::task::AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn attempt<S: Session>(session: Arc<S>, writes: Writes<S::Write>, opened: Arc<AtomicBool>) -> End {
    let mut inbox = writes.inbox.lock().await;
    inbox.refuse_queued();
    let open = tokio::select! {
        open = session.connect() => open,
        () = inbox.refuse_while_down() => None,
    };
    let Some(open) = open else { return End::Failed };
    inbox.refuse_queued();
    opened.store(true, Ordering::SeqCst);
    session.serve(open, &mut inbox).await
}

pub(crate) async fn supervise<S: Session>(session: Arc<S>, writes: Writes<S::Write>, mut backoff: Backoff) {
    let link = session.link();
    let mut outage_reported = false;
    while !link.events.is_closed() {
        let opened = Arc::new(AtomicBool::new(false));
        let running = tokio::spawn(attempt(Arc::clone(&session), writes.clone(), Arc::clone(&opened)));
        let guard = AbortOnDrop(running.abort_handle());
        let end = running.await;
        drop(guard);
        if link.health.went_down() {
            backoff.reset();
            outage_reported = false;
        }
        match end {
            Ok(End::Closed) => return,
            Ok(End::Failed) => {}
            Err(ref e) if e.is_panic() => link.health.restarted(),
            Err(_) => return,
        }
        let opened = opened.load(Ordering::SeqCst);
        let panicked = end.is_err();
        let refused = !opened && !panicked;
        if panicked || (opened && S::HOLDS_VALUES) || (refused && !outage_reported) {
            outage_reported = true;
            let outcomes = (0..link.points).map(|i| (i, Outcome::Unreachable)).collect();
            if !link.reading(Instant::now(), outcomes).await {
                return;
            }
        }
        let mut inbox = writes.inbox.lock().await;
        inbox.refuse_queued();
        tokio::select! {
            () = link.events.closed() => return,
            () = tokio::time::sleep(backoff.next_delay()) => {}
            () = inbox.refuse_while_down() => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use super::*;
    use crate::writes::{queue, NotWritten, Requests};

    const SECOND: Duration = Duration::from_secs(1);

    #[derive(Clone, Copy)]
    enum Attempt {
        Refused,
        Fails,
        Panics,
        ServesAfter(Duration),
    }

    type Answers = mpsc::UnboundedSender<Result<Instant, NotWritten>>;

    struct Request(Answers);

    impl Refusable for Request {
        fn refuse(self, why: NotWritten) {
            let _ = self.0.send(Err(why));
        }
    }

    struct Scripted<const HOLDS: bool> {
        link: Link,
        script: Mutex<Vec<Attempt>>,
        answers: bool,
    }

    impl<const HOLDS: bool> Session for Scripted<HOLDS> {
        type Write = Request;
        type Open = Attempt;
        const HOLDS_VALUES: bool = HOLDS;

        fn link(&self) -> &Link {
            &self.link
        }

        async fn connect(&self) -> Option<Attempt> {
            let next = self.script.lock().unwrap().pop().unwrap_or(Attempt::Refused);
            match next {
                Attempt::Refused => return None,
                Attempt::ServesAfter(connecting) => tokio::time::sleep(connecting).await,
                Attempt::Fails | Attempt::Panics => {}
            }
            Some(next)
        }

        async fn serve(&self, open: Attempt, writes: &mut Inbox<Request>) -> End {
            if self.answers {
                self.link.health.answered();
            }
            match open {
                Attempt::Panics => panic!("a driver's bug"),
                Attempt::ServesAfter(_) => {
                    tokio::time::sleep(SECOND).await;
                    while let Some(request) = writes.next().await {
                        let _ = request.0.send(Ok(Instant::now()));
                    }
                    End::Closed
                }
                Attempt::Refused | Attempt::Fails => End::Failed,
            }
        }
    }

    fn scripted<const HOLDS: bool>(
        script: &[Attempt],
        answers: bool,
    ) -> (mpsc::Receiver<Event>, Requests<Request>, tokio::task::JoinHandle<()>) {
        let (events, seen) = mpsc::channel(64);
        let link = Link { alias: Arc::from("plc"), points: 2, health: Arc::new(Health::default()), events };
        let session = Scripted::<HOLDS> { link, script: Mutex::new(script.iter().rev().copied().collect()), answers };
        let (requests, writes) = queue();
        let backoff = Backoff::new(Duration::from_millis(1), Duration::from_millis(1), 1);
        (seen, requests, tokio::spawn(supervise(Arc::new(session), writes, backoff)))
    }

    async fn outages<const HOLDS: bool>(script: &[Attempt], answers: bool) -> usize {
        let (mut seen, _requests, _task) = scripted::<HOLDS>(script, answers);
        tokio::time::sleep(SECOND / 2).await;
        let lost = vec![(0, Outcome::Unreachable), (1, Outcome::Unreachable)];
        let mut count = 0;
        while let Ok(Event::Reading { outcomes, .. }) = seen.try_recv() {
            assert_eq!(outcomes, lost);
            count += 1;
        }
        count
    }

    #[tokio::test(start_paused = true)]
    async fn req_drv_040_a_session_that_holds_values_leaves_none_behind_when_it_fails_or_panics() {
        let serving = Attempt::ServesAfter(Duration::ZERO);
        for answers in [true, false] {
            assert_eq!(outages::<true>(&[Attempt::Fails, Attempt::Panics, serving], answers).await, 2, "both outages, answered or not");
        }
        assert_eq!(outages::<false>(&[Attempt::Fails, serving], true).await, 0, "a polled point is reported by the scan that failed");
        assert_eq!(outages::<false>(&[Attempt::Panics, serving], true).await, 1, "a scan that panicked reported nothing");
    }

    #[tokio::test(start_paused = true)]
    async fn req_drv_026_an_outage_is_reported_once_however_many_attempts_fail() {
        let script = [Attempt::Fails, Attempt::Refused, Attempt::Refused, Attempt::Refused];
        assert_eq!(outages::<true>(&script, true).await, 1);
        assert_eq!(outages::<false>(&script, true).await, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn req_drv_033_a_write_during_a_connection_attempt_is_refused_at_once_and_never_held() {
        let (_seen, requests, _task) = scripted::<true>(&[Attempt::ServesAfter(12 * SECOND)], true);
        tokio::time::sleep(SECOND).await;
        let (answers, mut answered) = mpsc::unbounded_channel();
        requests.send(Request(answers), Instant::now() + 60 * SECOND).unwrap();
        let answer = tokio::time::timeout(SECOND, answered.recv()).await.expect("the write is held for the connection");
        assert_eq!(answer, Some(Err(NotWritten::Down)));
    }

    #[tokio::test(start_paused = true)]
    async fn req_drv_033_a_write_that_waited_past_its_deadline_is_refused_as_expired() {
        let (_seen, requests, _task) = scripted::<true>(&[Attempt::ServesAfter(Duration::ZERO)], true);
        tokio::time::sleep(SECOND / 10).await;
        let (answers, mut answered) = mpsc::unbounded_channel();
        requests.send(Request(answers.clone()), Instant::now() + SECOND / 10).unwrap();
        requests.send(Request(answers), Instant::now() + 5 * SECOND).unwrap();
        assert_eq!(answered.recv().await, Some(Err(NotWritten::Expired)));
        assert!(matches!(answered.recv().await, Some(Ok(_))), "the one still in time is written");
    }
}
