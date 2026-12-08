mod common;

use common::{alarm, forever, gap, open, sample, TempDir};
use iron_domain::history::{Bucket, Item, Width};
use iron_domain::transport::{AlarmEvent, AlarmTransition, DataMessage};
use iron_historian::{persist, Error, Maintained, Storage, Written};
use iron_transport::{in_process, Bus, Config, EdgeConnector, EdgeSession, Hello, Lane, ManualClock, PROTOCOL_VERSION};
use std::collections::HashSet;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

const T0: i64 = 1_750_000_000_000;

fn bus() -> Bus {
    let config = Config::new("site", "h1", vec![("edge-01".to_string(), vec!["a".to_string()])]);
    in_process(config, Arc::new(ManualClock::new(T0))).unwrap()
}

fn connect(edges: &EdgeConnector) -> EdgeSession {
    edges.connect(Hello { edge: "edge-01".into(), protocol_version: PROTOCOL_VERSION, config_hash: "h1".into() }).unwrap()
}

async fn acks(edge: &mut EdgeSession, n: usize) -> HashSet<u64> {
    let mut got = HashSet::new();
    while got.len() < n {
        let seq = tokio::time::timeout(Duration::from_secs(10), edge.data.next_ack()).await.expect("acknowledgement in time").unwrap();
        got.insert(seq);
    }
    got
}

#[tokio::test]
async fn req_trn_008_his_007_stored_data_is_acknowledged_and_durable() {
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
    let storage = writer.await.unwrap().unwrap();
    let items = storage.raw("a.x", T0 - 1000, T0 + 2000).unwrap();
    assert_eq!(items.iter().filter(|i| matches!(i, Item::Value { .. })).count(), 3);
    assert!(items.iter().any(|i| matches!(i, Item::Gap(_))));
    drop(storage);
    let reopened = open(&dir, forever());
    assert_eq!(reopened.raw("a.x", T0 - 1000, T0 + 2000).unwrap(), items);
    assert_eq!(reopened.alarm_events(T0, T0 + 2000).unwrap().len(), 1);
}

struct Gate {
    entered: mpsc::Sender<()>,
    release: mpsc::Receiver<Result<(), Error>>,
}

impl Storage for Gate {
    fn write(&mut self, batch: &[DataMessage]) -> Result<Written, Error> {
        let _ = self.entered.send(());
        self.release.recv().unwrap_or_else(|_| Err(Error::Database("released without an answer".into())))?;
        Ok(Written { accepted: batch.len(), stored: batch.len(), ..Written::default() })
    }

    fn raw(&self, _: &str, _: i64, _: i64) -> Result<Vec<Item>, Error> {
        Ok(Vec::new())
    }

    fn rollups(&self, _: &str, _: Width, _: i64, _: i64) -> Result<Vec<Bucket>, Error> {
        Ok(Vec::new())
    }

    fn alarm_events(&self, _: i64, _: i64) -> Result<Vec<AlarmEvent>, Error> {
        Ok(Vec::new())
    }

    fn maintain(&mut self, _: i64) -> Result<Maintained, Error> {
        Ok(Maintained::default())
    }
}

fn gate() -> (Gate, mpsc::Receiver<()>, mpsc::Sender<Result<(), Error>>) {
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    (Gate { entered: entered_tx, release: release_rx }, entered_rx, release_tx)
}

async fn entered(signal: mpsc::Receiver<()>) {
    tokio::task::spawn_blocking(move || signal.recv_timeout(Duration::from_secs(10)).expect("the write started")).await.unwrap();
}

#[tokio::test]
async fn req_trn_008_his_007_nothing_is_acknowledged_while_the_write_is_in_progress() {
    let Bus { mut data, edges, .. } = bus();
    let mut edge = connect(&edges);
    let seq = edge.data.send(Lane::Live, sample("a.x", T0, 1.0)).await.unwrap();
    let (storage, started, release) = gate();
    let writer = tokio::spawn(async move { persist(&mut data, storage, 8).await.map(|_| ()) });
    entered(started).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(edge.data.try_ack(), None, "acknowledged before the write finished");
    release.send(Ok(())).unwrap();
    assert_eq!(acks(&mut edge, 1).await, HashSet::from([seq]));
    writer.abort();
}

#[tokio::test]
async fn req_trn_008_his_007_a_failed_write_acknowledges_nothing_and_stops() {
    let Bus { mut data, edges, .. } = bus();
    let mut edge = connect(&edges);
    edge.data.send(Lane::Live, sample("a.x", T0, 1.0)).await.unwrap();
    edge.data.send(Lane::Live, sample("a.x", T0 + 1, 2.0)).await.unwrap();
    let (storage, started, release) = gate();
    release.send(Err(Error::Database("disk full".into()))).unwrap();
    let outcome = tokio::spawn(async move { persist(&mut data, storage, 8).await.map(|_| ()) }).await.unwrap();
    entered(started).await;
    assert_eq!(outcome, Err(Error::Database("disk full".into())));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(edge.data.try_ack(), None);
}
