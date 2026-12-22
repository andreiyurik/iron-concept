mod common;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use common::{areas, edge_id, modbus_over, project, InMemory};
use iron_domain::source::Table;
use iron_domain::transport::Ownership;
use iron_edge::{ConnectionPlan, EdgeConfig, Plan};
use iron_testkit::modbus::device;
use iron_transport::{in_process, Bus, Clock, Config, SystemClock};
use log::{LevelFilter, Log, Metadata, Record};

struct Capture {
    lines: Mutex<Vec<String>>,
}

impl Log for Capture {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.target().starts_with("iron_")
    }

    fn log(&self, record: &Record<'_>) {
        if self.enabled(record.metadata()) {
            let line = format!("{} {}", record.level().as_str().to_ascii_lowercase(), record.args());
            self.lines.lock().unwrap_or_else(PoisonError::into_inner).push(line);
        }
    }

    fn flush(&self) {}
}

static CAPTURE: Capture = Capture { lines: Mutex::new(Vec::new()) };

fn lines(containing: &str) -> Vec<String> {
    CAPTURE.lines.lock().unwrap_or_else(PoisonError::into_inner).iter().filter(|l| l.contains(containing)).cloned().collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn req_dep_015_req_dep_016_an_unreachable_device_is_one_line_however_many_retries_and_its_return_is_another() {
    log::set_logger(&CAPTURE).unwrap();
    log::set_max_level(LevelFilter::Trace);
    let plc = device();
    {
        let mut d = plc.lock().unwrap();
        d.refuse_connects = 3;
        d.exceptions.push((Table::Holding, 10));
    }
    let files = [
        (
            "config/tags/a.yaml",
            "a:\n  count:\n    source: modbus://plc_01/holding/0\n    type: uint16\n    unit: \"1\"\n    range: [0, 65535]\n    scan_rate: 100ms\n  missing:\n    source: modbus://plc_01/holding/10\n    type: uint16\n    unit: \"1\"\n    range: [0, 65535]\n    scan_rate: 100ms\n",
        ),
        ("config/connections.yaml", "plc_01:\n  host: 127.0.0.1\n  timeout: 200ms\n"),
    ];
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let ownership = Ownership { edge: edge_id(), areas: areas(&["a".to_string()]) };
    let Bus { mut data, edges, .. } = in_process(Config::new("site", "h", vec![ownership]), clock.clone()).unwrap();
    tokio::spawn(async move {
        while let Some(delivery) = data.recv().await {
            delivery.ack();
        }
    });
    let config = EdgeConfig::new(&edge_id(), areas(&["a".to_string()]), "h");
    let plan = Plan::new(&project(&files), &config).unwrap();
    let dial = {
        let plc = plc.clone();
        move |m: &ConnectionPlan| modbus_over(m, InMemory(plc.clone()))
    };
    let edge = iron_edge::start(plan, config, clock, dial, edges, None).unwrap();
    tokio::time::timeout(Duration::from_secs(15), async {
        while lines("connection up").is_empty() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the connection comes up once the device accepts");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    edge.shutdown().await;
    let refused = plc.lock().unwrap().connects.len();
    assert!(refused >= 4, "the device was dialled {refused} times");
    assert_eq!(lines("connection down"), ["warn connection down alias=plc_01 target=127.0.0.1:502 cause=unreachable"]);
    assert_eq!(lines("connection up"), ["info connection up alias=plc_01 target=127.0.0.1:502"]);
    let exceptions = lines("device exception");
    assert_eq!(exceptions, ["warn device exception alias=plc_01 table=holding start=10 count=1 code=2"], "{exceptions:?}");
}
