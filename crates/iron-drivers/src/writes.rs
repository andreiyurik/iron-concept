use std::sync::Arc;

use tokio::sync::{mpsc, Mutex};

pub const WRITE_QUEUE: usize = 16;

pub trait Refusable: Send + 'static {
    fn refuse(self);
}

#[derive(Debug)]
pub struct Writes<R> {
    pub(crate) requests: Arc<Mutex<mpsc::Receiver<R>>>,
}

impl<R> Clone for Writes<R> {
    fn clone(&self) -> Self {
        Writes { requests: Arc::clone(&self.requests) }
    }
}

impl<R> Writes<R> {
    pub(crate) fn none() -> Writes<R> {
        queue().1
    }
}

#[must_use]
pub fn queue<R>() -> (mpsc::Sender<R>, Writes<R>) {
    let (requests, inbox) = mpsc::channel(WRITE_QUEUE);
    (requests, Writes { requests: Arc::new(Mutex::new(inbox)) })
}

pub(crate) async fn refuse_while_down<R: Refusable>(inbox: &mut mpsc::Receiver<R>) {
    while let Some(request) = inbox.recv().await {
        request.refuse();
    }
    std::future::pending::<()>().await;
}

pub(crate) fn refuse_queued<R: Refusable>(inbox: &mut mpsc::Receiver<R>) {
    while let Ok(request) = inbox.try_recv() {
        request.refuse();
    }
}
