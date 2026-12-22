use std::sync::Arc;

use iron_domain::command::Execution;
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, Mutex};
use tokio::time::Instant;

pub const WRITE_QUEUE: usize = 16;
pub const WRITES_AHEAD_OF_A_DUE_READ: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotWritten {
    Down,
    Busy,
    LineNoisy,
    Expired,
}

impl From<NotWritten> for Execution {
    fn from(why: NotWritten) -> Execution {
        match why {
            NotWritten::Down => Execution::Down,
            NotWritten::Busy => Execution::Busy,
            NotWritten::LineNoisy => Execution::LineNoisy,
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
    pub fn send(&self, request: R, until: Instant) -> Result<(), NotWritten> {
        self.0.try_send(Queued { request, until }).map_err(|e| match e {
            TrySendError::Full(_) => NotWritten::Busy,
            TrySendError::Closed(_) => NotWritten::Down,
        })
    }
}

#[derive(Debug)]
pub struct Inbox<R> {
    queued: mpsc::Receiver<Queued<R>>,
    ahead_of_the_read: usize,
}

impl<R: Refusable> Inbox<R> {
    pub async fn next(&mut self) -> Option<R> {
        loop {
            let queued = self.queued.recv().await?;
            if let Some(request) = in_time(queued) {
                return Some(request);
            }
        }
    }

    pub async fn before(&mut self, read_is_due: Instant) -> Option<R> {
        if Instant::now() >= read_is_due {
            return None;
        }
        tokio::select! {
            biased;
            Some(request) = self.next() => Some(request),
            () = tokio::time::sleep_until(read_is_due) => None,
        }
    }

    pub fn ahead_of_a_due_read(&mut self) -> Option<R> {
        while self.ahead_of_the_read < WRITES_AHEAD_OF_A_DUE_READ {
            let Ok(queued) = self.queued.try_recv() else { break };
            if let Some(request) = in_time(queued) {
                self.ahead_of_the_read += 1;
                return Some(request);
            }
        }
        self.ahead_of_the_read = 0;
        None
    }

    pub(crate) fn refuse_queued(&mut self) {
        while let Ok(queued) = self.queued.try_recv() {
            queued.request.refuse(NotWritten::Down);
        }
    }

    pub(crate) async fn refuse_while_down(&mut self) {
        while let Some(queued) = self.queued.recv().await {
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
    (Requests(requests), Writes { inbox: Arc::new(Mutex::new(Inbox { queued: inbox, ahead_of_the_read: 0 })) })
}
