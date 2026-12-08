use std::time::Duration;

use iron_domain::poll::Outcome;
use iron_domain::sim::{seed, Generator};
use iron_domain::{TagType, Value};
use iron_drivers::sim::{spawn, SimPoint, ZeroScanRate, CONNECTION};
use iron_drivers::Event;
use tokio::sync::mpsc;
use tokio::time::Instant;

fn point(generator: &str, ty: TagType, scan_ms: u64, tag: &str) -> SimPoint {
    SimPoint { generator: Generator::parse(generator).unwrap(), ty, scan_rate: Duration::from_millis(scan_ms), seed: seed(tag) }
}

#[tokio::test(start_paused = true)]
async fn req_drv_015_016_017_the_simulator_steps_each_scan_rate_and_hands_off_held_values() {
    let (tx, mut rx) = mpsc::channel(64);
    let start = Instant::now();
    let points = vec![
        point("walk:5:1", TagType::Float64, 1000, "a.t"),
        point("walk:5:1", TagType::Int16, 1000, "a.u"),
        point("cycle:1500ms:false:true", TagType::Bool, 500, "a.b"),
    ];
    let walk = Generator::parse("walk:5:1").unwrap();
    let connection = spawn(points, tx).unwrap();
    assert!(connection.health().online());
    let mut slow = Vec::new();
    let mut fast = Vec::new();
    while slow.len() < 4 || fast.len() < 7 {
        let Some(Event::Reading { connection, at, outcomes }) = rx.recv().await else { panic!("closed") };
        assert_eq!(&*connection, CONNECTION);
        let ms = (at - start).as_millis() as u64;
        if outcomes.len() == 2 {
            slow.push((ms, outcomes));
        } else {
            fast.push((ms, outcomes));
        }
    }
    for (k, (ms, outcomes)) in slow.iter().enumerate() {
        let k = k as u64;
        assert_eq!(*ms, k * 1000);
        assert_eq!(outcomes[0], (0, Outcome::Value(walk.value_at(k * 1000, 1000, seed("a.t")))));
        let held = TagType::Int16.hold(walk.value_at(k * 1000, 1000, seed("a.u")));
        assert_eq!(outcomes[1], (1, Outcome::Value(held)));
    }
    let bools: Vec<(u64, Outcome)> = fast.iter().map(|(ms, o)| (*ms, o[0].1)).collect();
    let want: Vec<(u64, Outcome)> = [false, false, false, true, true, true, false]
        .iter()
        .enumerate()
        .map(|(k, b)| (k as u64 * 500, Outcome::Value(Value::Bool(*b))))
        .collect();
    assert_eq!(bools, want);
}

#[tokio::test(start_paused = true)]
async fn req_drv_015_a_late_simulator_skips_to_the_sample_of_now() {
    let (tx, mut rx) = mpsc::channel(1);
    let start = Instant::now();
    let _connection = spawn(vec![point("step:0:1:3s", TagType::Int32, 1000, "a.s")], tx).unwrap();
    tokio::time::sleep(Duration::from_millis(5500)).await;
    let mut at = Vec::new();
    for _ in 0..4 {
        let Some(Event::Reading { at: when, outcomes, .. }) = rx.recv().await else { panic!("closed") };
        at.push(((when - start).as_millis(), outcomes[0].1));
    }
    let n = |v: f64| Outcome::Value(Value::Number(v));
    assert_eq!(at, [(0, n(0.0)), (1000, n(0.0)), (5000, n(1.0)), (6000, n(1.0))]);
}

#[tokio::test]
async fn a_zero_scan_rate_is_refused() {
    let (tx, _rx) = mpsc::channel(1);
    let refused = spawn(vec![point("sine:0:1:1s", TagType::Float32, 1000, "a.x"), point("sine:0:1:1s", TagType::Float32, 0, "a.y")], tx);
    assert_eq!(refused.err().unwrap(), [ZeroScanRate { point: 1 }]);
}
