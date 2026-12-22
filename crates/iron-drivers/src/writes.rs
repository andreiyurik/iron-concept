use std::sync::Arc;

use iron_domain::command::Execution;
use tokio::sync::{mpsc, Mutex};
use tokio::time::Instant;

pub const WRITE_QUEUE: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotWritten {
    Down,
    Expired,
}

impl From<NotWritten> for Execution {
    fn from(why: NotWritten) -> Execution {
        match why {
            NotWritten::Down => Execution::Down,
            NotWritten::Expired => Execution::Expired,
        }
    }
}

pub trait Refusable: Send + 'static {
    fn refuse(self, why: NotWritten);
}

#[derive(Debug)]
struct Queued<R> {
    request: R,
    until: Instant,
}

#[derive(Debug)]
pub struct Requests<R>(mpsc::Sender<Queued<R>>);

impl<R> Clone for Requests<R> {
    fn clone(&self) -> Self {
        Requests(self.0.clone())
    }
}

impl<R> Requests<R> {
    #[must_use]
    pub fn send(&self, request: R, until: Instant) -> bool {
        self.0.try_send(Queued { request, until }).is_ok()
    }
}

#[derive(Debug)]
pub struct Inbox<R>(mpsc::Receiver<Queued<R>>);

impl<R: Refusable> Inbox<R> {
    pub async fn next(&mut self) -> Option<R> {
        loop {
            let queued = self.0.recv().await?;
            if let Some(request) = in_time(queued) {
                return Some(request);
            }
        }
    }

    pub fn waiting(&mut self) -> Option<R> {
        loop {
            let queued = self.0.try_recv().ok()?;
            if let Some(request) = in_time(queued) {
                return Some(request);
            }
        }
    }

    pub(crate) fn refuse_queued(&mut self) {
        while let Ok(queued) = self.0.try_recv() {
            queued.request.refuse(NotWritten::Down);
        }
    }

    pub(crate) async fn refuse_while_down(&mut self) {
        while let Some(queued) = self.0.recv().await {
            queued.request.refuse(NotWritten::Down);
        }
        std::future::pending::<()>().await;
    }
}

fn in_time<R: Refusable>(queued: Queued<R>) -> Option<R> {
    if Instant::now() <= queued.until {
        return Some(queued.request);
    }
    queued.request.refuse(NotWritten::Expired);
    None
}

#[derive(Debug)]
pub struct Writes<R> {
    pub(crate) inbox: Arc<Mutex<Inbox<R>>>,
}

impl<R> Clone for Writes<R> {
    fn clone(&self) -> Self {
        Writes { inbox: Arc::clone(&self.inbox) }
    }
}

impl<R> Writes<R> {
    pub(crate) fn none() -> Writes<R> {
        queue().1
    }
}

#[must_use]
pub fn queue<R>() -> (Requests<R>, Writes<R>) {
    let (requests, inbox) = mpsc::channel(WRITE_QUEUE);
    (Requests(requests), Writes { inbox: Arc::new(Mutex::new(Inbox(inbox))) })
}
