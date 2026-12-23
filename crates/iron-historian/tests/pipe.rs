mod common;

use common::{alarm, forever, gap, open, sample, At, TempDir};
use iron_domain::history::{Bucket, Item, Keep, Retention, Width};
use iron_domain::path::{AreaName, EdgeId, TagPath};
use iron_domain::time::{Millis, Timestamp};
use iron_domain::transport::Ownership;
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage, GapMarker};
use iron_historian::{persist, Error, Maintained, Storage, Written, BUSY_ATTEMPTS};
use iron_transport::{in_process, Bus, Config, EdgeConnector, EdgeSession, Hello, Lane, ManualClock, PROTOCOL_VERSION};
use std::collections::HashSet;
use std::future::Future;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

const T0: i64 = 1_750_000_000_000;

fn bus() -> Bus {
    let config =
        Config::new("site", "h1", vec![Ownership { edge: EdgeId::parse("edge_01").unwrap(), areas: vec![AreaName::parse("a").unwrap()] }]);
    in_process(config, Arc::new(ManualClock::new(Timestamp::from_epoch_ms(T0)))).unwrap()
}

fn connect(edges: &EdgeConnector) -> EdgeSession {
    edges.connect(Hello { edge: EdgeId::parse("edge_01").unwrap(), protocol_version: PROTOCOL_VERSION, config_hash: "h1".into() }).unwrap()
}

async fn within<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(20), work).await.expect("the test finished in time")
}

async fn acks(edge: &mut EdgeSession, n: usize) -> HashSet<u64> {
    let mut got = HashSet::new();
    while got.len() < n {
        got.insert(edge.data.next_ack().await.unwrap());
    }
    got
}

#[tokio::test]
async fn req_trn_008_his_007_stored_data_is_acknowledged_and_durable() {
    within(async {
        let dir = TempDir::new("pipe");
        let Bus { mut data, commands, edges, sessions } = bus();
        let mut edge = connect(&edges);
        let mut sent = HashSet::new();
        for m in [
            sample("a.x", T0, 1.0),
            sample("a.x", T0 + 1000, 2.0),
            alarm("a.x", T0 + 1000, AlarmTransition::Active),
            gap(&["a"], T0 + 5, T0 + 6),
        ] {
            sent.insert(edge.data.send(Lane::Live, m).await.unwrap());
        }
        for m in [sample("a.x", T0 - 1000, 0.5), sample("a.x", T0, 1.0)] {
            sent.insert(edge.data.send(Lane::Replay, m).await.unwrap());
        }
        let storage = open(&dir, forever());
        let writer = tokio::spawn(async move { persist(&mut data, storage, 2).await });
        assert_eq!(acks(&mut edge, sent.len()).await, sent);

        drop((edge, commands, edges, sessions));
        let done = writer.await.unwrap().unwrap_or_else(|s| panic!("{}", s.error));
        assert_eq!((done.written.accepted, done.written.stored, done.written.duplicates), (6, 5, 1));
        let items = done.storage.raw_at("a.x", T0 - 1000, T0 + 2000).unwrap();
        assert_eq!(items.iter().filter(|i| matches!(i, Item::Value { .. })).count(), 3);
        assert!(items.iter().any(|i| matches!(i, Item::Gap(_))));
        drop(done);
        let reopened = open(&dir, forever());
        assert_eq!(reopened.raw_at("a.x", T0 - 1000, T0 + 2000).unwrap(), items);
        assert_eq!(reopened.alarm_events_at(T0, T0 + 2000).unwrap().len(), 1);
    })
    .await;
}

#[tokio::test]
async fn req_his_016_discarded_messages_are_acknowledged_and_counted() {
    within(async {
        let dir = TempDir::new("pipe-discard");
        let mut storage = open(&dir, Retention { raw: Keep::For(Millis::from_days(1)), ..forever() });
        storage.maintain_at(T0).unwrap();
        let Bus { mut data, edges, .. } = bus();
        let mut edge = connect(&edges);
        let old = edge.data.send(Lane::Replay, sample("a.x", T0 - 2 * 86_400_000, 1.0)).await.unwrap();
        let writer = tokio::spawn(async move { persist(&mut data, storage, 8).await });
        assert_eq!(acks(&mut edge, 1).await, HashSet::from([old]));
        drop((edge, edges));
        let done = writer.await.unwrap().unwrap_or_else(|s| panic!("{}", s.error));
        assert_eq!((done.written.accepted, done.written.discarded), (1, 1));
    })
    .await;
}

struct Gate {
    entered: mpsc::Sender<()>,
    answers: mpsc::Receiver<Result<(), Error>>,
}

impl Storage for Gate {
    fn write(&mut self, batch: &[DataMessage]) -> Result<Written, Error> {
        let _ = self.entered.send(());
        self.answers.recv().unwrap_or_else(|_| Err(Error::Database("released without an answer".into())))?;
        Ok(Written { accepted: batch.len(), stored: batch.len(), ..Written::default() })
    }

    fn raw(&self, _: &TagPath, _: Timestamp, _: Timestamp) -> Result<Vec<Item>, Error> {
        Ok(Vec::new())
    }

    fn rollups(&self, _: &TagPath, _: Width, _: Timestamp, _: Timestamp) -> Result<Vec<Bucket>, Error> {
        Ok(Vec::new())
    }

    fn alarm_events(&self, _: Timestamp, _: Timestamp) -> Result<Vec<AlarmEvent>, Error> {
        Ok(Vec::new())
    }

    fn open_gaps(&self) -> Result<Vec<GapMarker>, Error> {
        Ok(Vec::new())
    }

    fn maintain(&mut self, _: Timestamp) -> Result<Maintained, Error> {
        Ok(Maintained::default())
    }
}

fn gate() -> (Gate, mpsc::Receiver<()>, mpsc::Sender<Result<(), Error>>) {
    let (entered_tx, entered_rx) = mpsc::channel();
    let (answer_tx, answer_rx) = mpsc::channel();
    (Gate { entered: entered_tx, answers: answer_rx }, entered_rx, answer_tx)
}

async fn entered(signal: mpsc::Receiver<()>) {
    tokio::task::spawn_blocking(move || signal.recv_timeout(Duration::from_secs(10)).expect("the write started")).await.unwrap();
}

#[tokio::test]
async fn req_trn_008_his_007_nothing_is_acknowledged_while_the_write_is_in_progress() {
    within(async {
        let Bus { mut data, edges, .. } = bus();
        let mut edge = connect(&edges);
        let seq = edge.data.send(Lane::Live, sample("a.x", T0, 1.0)).await.unwrap();
        let (storage, started, answers) = gate();
        let writer = tokio::spawn(async move { persist(&mut data, storage, 8).await.map(|_| ()).map_err(|s| s.error) });
        entered(started).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(edge.data.try_ack(), None, "acknowledged before the write finished");
        answers.send(Ok(())).unwrap();
        assert_eq!(acks(&mut edge, 1).await, HashSet::from([seq]));
        writer.abort();
    })
    .await;
}

#[tokio::test]
async fn req_trn_008_his_007_a_failed_write_acknowledges_nothing_and_stops() {
    within(async {
        let Bus { mut data, edges, .. } = bus();
        let mut edge = connect(&edges);
        edge.data.send(Lane::Live, sample("a.x", T0, 1.0)).await.unwrap();
        edge.data.send(Lane::Live, sample("a.x", T0 + 1, 2.0)).await.unwrap();
        let (storage, started, answers) = gate();
        answers.send(Err(Error::Database("disk full".into()))).unwrap();
        let outcome = tokio::spawn(async move { persist(&mut data, storage, 8).await.map(|_| ()).map_err(|s| s.error) }).await.unwrap();
        entered(started).await;
        assert_eq!(outcome, Err(Error::Database("disk full".into())));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(edge.data.try_ack(), None);
    })
    .await;
}

#[tokio::test]
async fn req_his_007_a_busy_database_is_retried_not_fatal() {
    within(async {
        let Bus { mut data, edges, .. } = bus();
        let mut edge = connect(&edges);
        let seq = edge.data.send(Lane::Live, sample("a.x", T0, 1.0)).await.unwrap();
        let (storage, _started, answers) = gate();
        for _ in 0..BUSY_ATTEMPTS - 1 {
            answers.send(Err(Error::Busy("database is locked".into()))).unwrap();
        }
        answers.send(Ok(())).unwrap();
        let writer = tokio::spawn(async move { persist(&mut data, storage, 8).await.map(|_| ()).map_err(|s| s.error) });
        assert_eq!(acks(&mut edge, 1).await, HashSet::from([seq]));
        writer.abort();
    })
    .await;
}

#[tokio::test]
async fn req_his_007_a_database_that_stays_busy_stops_the_consumer_unacknowledged() {
    within(async {
        let Bus { mut data, edges, .. } = bus();
        let mut edge = connect(&edges);
        edge.data.send(Lane::Live, sample("a.x", T0, 1.0)).await.unwrap();
        let (storage, _started, answers) = gate();
        for _ in 0..BUSY_ATTEMPTS {
            answers.send(Err(Error::Busy("database is locked".into()))).unwrap();
        }
        let outcome = tokio::spawn(async move { persist(&mut data, storage, 8).await.map(|_| ()).map_err(|s| s.error) }).await.unwrap();
        assert!(matches!(outcome, Err(Error::Busy(_))), "{outcome:?}");
        assert_eq!(edge.data.try_ack(), None);
    })
    .await;
}
