use crate::storage::{Error, Storage};
use iron_transport::{DataReceiver, Delivery};

pub const DEFAULT_BATCH: usize = 512;

pub async fn persist<S>(data: &mut DataReceiver, mut storage: S, max_batch: usize) -> Result<S, Error>
where
    S: Storage + Send + 'static,
{
    let max_batch = max_batch.max(1);
    while let Some(first) = data.recv().await {
        let mut batch: Vec<Delivery> = vec![first];
        while batch.len() < max_batch {
            match data.try_recv() {
                Some(next) => batch.push(next),
                None => break,
            }
        }
        let messages: Vec<_> = batch.iter().map(|d| d.message.clone()).collect();
        let (returned, written) = tokio::task::spawn_blocking(move || {
            let written = storage.write(&messages);
            (storage, written)
        })
        .await
        .map_err(|e| Error::Database(format!("the historian writer stopped: {e}")))?;
        storage = returned;
        written?;
        for delivery in &batch {
            delivery.ack();
        }
    }
    Ok(storage)
}
