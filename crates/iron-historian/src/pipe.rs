use crate::storage::{Error, Storage, Written};
use iron_domain::transport::DataMessage;
use iron_transport::{DataReceiver, Delivery};
use std::time::Duration;

pub const DEFAULT_BATCH: usize = 512;
pub const BUSY_ATTEMPTS: u32 = 8;
const FIRST_BACKOFF: Duration = Duration::from_millis(25);
const LONGEST_BACKOFF: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub struct Persisted<S> {
    pub storage: S,
    pub written: Written,
}

#[derive(Debug)]
pub struct Stopped<S> {
    pub storage: Option<S>,
    pub written: Written,
    pub error: Error,
}

pub fn write_retrying<S: Storage>(storage: &mut S, messages: &[DataMessage]) -> Result<Written, Error> {
    let mut wait = FIRST_BACKOFF;
    let mut attempt = 1;
    loop {
        match storage.write(messages) {
            Err(e) if e.retryable() && attempt < BUSY_ATTEMPTS => {
                std::thread::sleep(wait);
                wait = (wait * 2).min(LONGEST_BACKOFF);
                attempt += 1;
            }
            outcome => return outcome,
        }
    }
}

pub async fn persist<S>(data: &mut DataReceiver, mut storage: S, max_batch: usize) -> Result<Persisted<S>, Stopped<S>>
where
    S: Storage + Send + 'static,
{
    let max_batch = max_batch.max(1);
    let mut total = Written::default();
    while let Some(first) = data.recv().await {
        let mut batch: Vec<Delivery> = vec![first];
        while batch.len() < max_batch {
            match data.try_recv() {
                Some(next) => batch.push(next),
                None => break,
            }
        }
        let messages: Vec<DataMessage> = batch.iter().map(|d| d.message.clone()).collect();
        let joined = tokio::task::spawn_blocking(move || {
            let written = write_retrying(&mut storage, &messages);
            (storage, written)
        })
        .await;
        let (returned, written) = match joined {
            Ok(done) => done,
            Err(e) => {
                let error = Error::Database(format!("the historian writer stopped: {e}"));
                return Err(Stopped { storage: None, written: total, error });
            }
        };
        storage = returned;
        match written {
            Ok(w) => total.add(w),
            Err(error) => return Err(Stopped { storage: Some(storage), written: total, error }),
        }
        for delivery in &batch {
            delivery.ack();
        }
    }
    Ok(Persisted { storage, written: total })
}
