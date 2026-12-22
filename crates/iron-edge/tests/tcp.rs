mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{areas, edge_id, modbus_over, project};
use iron_domain::transport::DataMessage;
use iron_domain::transport::Ownership;
use iron_domain::{Quality, Value};
use iron_drivers::modbus::Tcp;
use iron_edge::{ConnectionPlan, EdgeConfig, Plan};
use iron_testkit::modbus::{device, listen};
use iron_transport::{in_process, Bus, Clock, Config, SystemClock};

#[tokio::test]
async fn req_edg_013_a_modbus_tcp_device_feeds_the_server_over_a_real_socket() {
    let plc = device();
    plc.lock().unwrap().holding[0] = 4242;
    let address = listen(plc.clone()).await;
    assert!(address.ip().is_loopback());
    let files = [
        (
            "config/tags/a.yaml",
            "a:\n  count:\n    source: modbus://plc_01/holding/0\n    type: uint16\n    unit: \"1\"\n    range: [0, 65535]\n",
        ),
        ("config/connections.yaml", "plc_01:\n  host: 127.0.0.1\n"),
    ];
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let Bus { mut data, edges, .. } =
        in_process(Config::new("site", "h", vec![Ownership { edge: edge_id(), areas: areas(&["a".to_string()]) }]), clock.clone()).unwrap();
    let config = EdgeConfig::new(&edge_id(), areas(&["a".to_string()]), "h");
    let plan = Plan::new(&project(&files), &config).unwrap();
    let port = address.port();
    let dial = move |m: &ConnectionPlan| modbus_over(m, Tcp { host: "127.0.0.1".to_string(), port });
    let before = clock.now();
    let _edge = iron_edge::start(plan, config, clock.clone(), dial, edges, None).unwrap();
    let sample = tokio::time::timeout(Duration::from_secs(10), async {
        let (mut online, mut count) = (false, None);
        while !online || count.is_none() {
            let delivery = data.recv().await.expect("the bus is open");
            delivery.ack();
            match delivery.message {
                DataMessage::Sample(s) if s.tag == "a.count" => count = count.or(Some(s)),
                DataMessage::Sample(s) if s.tag == "_iron.edge_01.connections.plc_01.online" => online = s.value == Some(Value::Bool(true)),
                _ => {}
            }
        }
        count.unwrap()
    })
    .await
    .expect("the value and the connection's system tag, in either order, within 10 s");
    assert_eq!((sample.value, sample.quality), (Some(Value::Number(4242.0)), Quality::Good));
    assert!(sample.ts >= before && sample.ts <= clock.now());
}
