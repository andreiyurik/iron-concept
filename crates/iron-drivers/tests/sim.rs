use std::time::Duration;

use iron_domain::poll::Outcome;
use iron_domain::sim::{seed, Generator};
use iron_domain::time::Millis;
use iron_domain::{TagType, Value};
use iron_drivers::sim::{rank, spawn, SimPoint, ZeroScanRate, CONNECTION};
use iron_drivers::Event;
use tokio::sync::mpsc;
use tokio::time::Instant;

fn span(ms: u64) -> Millis {
    Millis::from_ms(i64::try_from(ms).unwrap())
}

fn point(generator: &str, ty: TagType, scan_ms: u64, tag: &str) -> SimPoint {
    SimPoint {
        generator: Generator::parse(generator).unwrap(),
        ty,
        scan_rate: Duration::from_millis(scan_ms),
        seed: seed(tag),
        path: tag.into(),
        rank: 0,
    }
}

#[tokio::test(start_paused = true)]
async fn req_drv_015_016_017_edg_014_the_simulator_steps_each_scan_rate_and_hands_off_held_values() {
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
    let mut readings = Vec::new();
    for _ in 0..7 {
        let reading = tokio::time::timeout(Duration::from_secs(60), rx.recv()).await.expect("a reading").expect("open");
        let Event::Reading { connection, at, outcomes, .. } = reading else { panic!("not a reading") };
        assert_eq!(&*connection, CONNECTION);
        readings.push(((at - start).as_millis() as u64, outcomes));
    }
    let shape: Vec<(u64, usize)> = readings.iter().map(|(ms, o)| (*ms, o.len())).collect();
    assert_eq!(
        shape,
        [(0, 3), (500, 1), (1000, 3), (1500, 1), (2000, 3), (2500, 1), (3000, 3)],
        "groups due at one instant form one batch"
    );
    let at = |point: usize| -> Vec<(u64, Outcome)> {
        readings.iter().flat_map(|(ms, o)| o.iter().filter(|(i, _)| *i == point).map(move |(_, v)| (*ms, *v))).collect()
    };
    for (k, (ms, outcome)) in at(0).into_iter().enumerate() {
        let k = k as u64;
        assert_eq!((ms, outcome), (k * 1000, Outcome::Value(walk.value_at(span(k * 1000), span(1000), seed("a.t")).unwrap())));
    }
    for (k, (_, outcome)) in at(1).into_iter().enumerate() {
        let held = TagType::Int16.hold(walk.value_at(span(k as u64 * 1000), span(1000), seed("a.u")).unwrap());
        assert_eq!(outcome, Outcome::Value(held));
    }
    let want: Vec<(u64, Outcome)> = [false, false, false, true, true, true, false]
        .iter()
        .enumerate()
        .map(|(k, b)| (k as u64 * 500, Outcome::Value(Value::Bool(*b))))
        .collect();
    assert_eq!(at(2), want);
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
async fn req_drv_029_a_zero_scan_rate_is_refused() {
    let (tx, _rx) = mpsc::channel(1);
    let refused = spawn(vec![point("sine:0:1:1s", TagType::Float32, 1000, "a.x"), point("sine:0:1:1s", TagType::Float32, 0, "a.y")], tx);
    assert_eq!(refused.err().unwrap(), [ZeroScanRate { point: 1 }]);
}

#[tokio::test(start_paused = true)]
async fn req_drv_035_a_process_generator_is_evaluated_after_the_tags_it_reads_in_the_same_wake_up() {
    let (tx, mut rx) = mpsc::channel(8);
    let mut points = vec![
        point("follow:a.source * 2:10s", TagType::Float64, 1000, "a.lag"),
        point("step:7:7:0s", TagType::Float64, 1000, "a.source"),
        point("calc:a.missing > 1", TagType::Bool, 1000, "a.gone"),
    ];
    rank(&mut points).unwrap();
    let _connection = spawn(points, tx).unwrap();
    let Some(Event::Reading { outcomes, .. }) = rx.recv().await else { panic!("closed") };
    let first: Vec<Outcome> = outcomes.iter().map(|(_, outcome)| *outcome).collect();
    assert_eq!(first, [Outcome::Value(Value::Number(7.0)), Outcome::Undecodable, Outcome::Value(Value::Number(14.0))]);
    assert_eq!(outcomes.iter().map(|(point, _)| *point).collect::<Vec<_>>(), [1, 2, 0]);
}

#[test]
fn req_drv_038_ranking_refuses_points_that_read_each_other() {
    let mut points = vec![
        point("follow:a.y:5s", TagType::Float64, 1000, "a.x"),
        point("follow:a.x:5s", TagType::Float64, 1000, "a.y"),
        point("step:1:1:0s", TagType::Float64, 1000, "a.z"),
    ];
    assert_eq!(rank(&mut points), Err(vec![0, 1]));
}
