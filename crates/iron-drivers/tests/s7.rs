mod s7_common;

use std::time::Duration;

use iron_config::protocol::s7;
use iron_domain::command::Execution;
use iron_domain::poll::Outcome;
use iron_domain::{TagType, Value};
use iron_drivers::s7::client::Client;
use iron_drivers::s7::frame::{Range, Reply};
use iron_drivers::s7::plan::{blocks, requests, Wanted};
use iron_drivers::s7::value::{decode, encode};
use iron_drivers::s7::{ADDRESS_REFUSED, CONNECTION_REFUSED};
use iron_testkit::repo;
use iron_testkit::s7::{block, listen, plc, serve, Shared, DOES_NOT_EXIST, MARKERS, OUTPUTS, OUT_OF_RANGE};
use s7_common::{address, good, item, start, Running};

async fn run(plc: &Shared, points: &[(&str, TagType)]) -> Running {
    start(listen(plc.clone()).await, points)
}

fn area_name(area: s7::Area) -> String {
    match area {
        s7::Area::Input => "I".to_string(),
        s7::Area::Output => "Q".to_string(),
        s7::Area::Marker => "M".to_string(),
        s7::Area::Block(n) => format!("DB{n}"),
    }
}

#[test]
fn req_drv_061_s7_values_are_big_endian_and_a_byte_is_signed_by_the_tag_type() {
    for case in repo::vector("s7.yaml")["values"].as_array().unwrap() {
        let size = item(case["text"].as_str().unwrap()).size;
        let ty = TagType::parse(case["type"].as_str().unwrap()).unwrap();
        let bytes: Vec<u8> = case["bytes"].as_array().unwrap().iter().map(|b| u8::try_from(b.as_u64().unwrap()).unwrap()).collect();
        let value = case["value"].as_bool().map_or_else(|| Value::Number(case["value"].as_f64().unwrap()), Value::Bool);
        assert_eq!(decode(size, ty, &bytes), Some(value), "{case}");
        if case["read_only"].is_null() {
            assert_eq!(encode(size, ty, value), Some(bytes), "{case}");
        }
    }
    assert_eq!(encode(s7::Size::Byte, TagType::Uint16, Value::Number(256.0)), None, "a byte is never written truncated");
    assert_eq!(encode(s7::Size::Byte, TagType::Int16, Value::Number(200.0)), None);
}

#[test]
fn req_drv_063_reads_are_grouped_within_the_pdu_and_never_split_a_value() {
    for case in repo::vector("s7.yaml")["grouping"].as_array().unwrap() {
        let pdu = u16::try_from(case["pdu"].as_u64().unwrap()).unwrap();
        let wanted: Vec<(usize, Wanted)> = case["points"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| item(p.as_str().unwrap()))
            .map(|i| Wanted { range: Range { area: i.area, start: i.byte, len: i.size.bytes() }, alone: false })
            .enumerate()
            .collect();
        let shown = |r: Range| serde_json::json!([area_name(r.area), r.start, r.len]);
        let got: Vec<Vec<_>> =
            requests(blocks(&wanted, pdu), pdu).iter().map(|blocks| blocks.iter().map(|b| shown(b.range)).collect()).collect();
        assert_eq!(serde_json::json!(got), case["requests"], "{}", case["name"]);
    }
}

#[tokio::test]
async fn req_drv_063_a_scan_reads_every_area_within_the_negotiated_pdu() {
    let mut data = vec![0u8; 1000];
    data[4..8].copy_from_slice(&12.5f32.to_be_bytes());
    data[996..].copy_from_slice(&(-7i32).to_be_bytes());
    let plc = plc([(block(10), data), (MARKERS, vec![0x02, 0, 0x6C, 0])]);
    let mut points =
        vec![("DB10.DBD4", TagType::Float32), ("DB10.DBD996", TagType::Int32), ("M0.1", TagType::Bool), ("MW2", TagType::Int16)];
    let names: Vec<String> = (2..240).map(|i| format!("DB10.DBD{}", i * 4)).collect();
    points.extend(names.iter().map(|n| (n.as_str(), TagType::Float32)));
    let mut running = run(&plc, &points).await;
    let seen = running.latest(points.len()).await;
    assert_eq!([seen[&0], seen[&1], seen[&2], seen[&3]], [good(12.5), good(-7.0), Outcome::Value(Value::Bool(true)), good(27648.0)]);
    assert!(running.connection.health().online());
    let longest = plc.lock().unwrap().longest_answer;
    assert!((200..=240).contains(&longest), "the longest answer had {longest} bytes");
}

#[tokio::test]
async fn req_drv_064_a_bad_address_turns_only_its_own_tag_bad_in_the_same_scan() {
    let plc = plc([(block(10), vec![0x41, 0x48, 0, 0, 0, 0])]);
    let points =
        [("DB10.DBD0", TagType::Float32), ("DB10.DBW4", TagType::Int16), ("DB10.DBD6", TagType::Float32), ("DB11.DBW0", TagType::Int16)];
    let mut running = run(&plc, &points).await;
    for _ in 0..40 {
        let seen = running.latest(points.len()).await;
        let want = [good(12.5), good(0.0), Outcome::Exception(OUT_OF_RANGE), Outcome::Exception(DOES_NOT_EXIST)];
        assert_eq!(seen.into_values().collect::<Vec<_>>(), want);
    }
    let sizes: Vec<u16> = plc.lock().unwrap().reads.iter().flatten().map(|asked| asked.count).collect();
    assert_eq!(sizes.iter().filter(|n| **n == 10).count(), 1, "the refused address stays out of the block");
    assert!(sizes.contains(&6), "its neighbours are read together again");
}

#[tokio::test]
async fn req_drv_065_refusals_name_the_address_and_the_usual_cause() {
    let points = [("DB10.DBD0", TagType::Float32), ("DB10.DBD100", TagType::Float32)];
    let short = plc([(block(10), vec![0; 4])]);
    let (what, detail) = run(&short, &points).await.notice().await;
    assert_eq!(what, ADDRESS_REFUSED);
    assert!(detail.starts_with("address=DB10.DBD100 code=0x05 points=1") && detail.contains("Optimized block access"), "{detail}");

    let closed = plc([(block(10), vec![0; 200])]);
    closed.lock().unwrap().access_denied = true;
    let mut running = run(&closed, &points).await;
    let (what, detail) = running.notice().await;
    assert_eq!(what, ADDRESS_REFUSED);
    assert!(detail.contains("code=0x8104 points=2") && detail.contains("PUT/GET"), "{detail}");
    assert!(running.latest(2).await.values().all(|o| *o == Outcome::Exception(0x81)));

    let elsewhere = plc([(block(10), vec![0; 200])]);
    elsewhere.lock().unwrap().slot = 2;
    let mut running = run(&elsewhere, &points).await;
    let (what, detail) = running.notice().await;
    assert_eq!(what, CONNECTION_REFUSED);
    assert!(detail.starts_with("rack=0 slot=1") && detail.contains("slot 2 for an S7-300"), "{detail}");
    assert!(running.latest(2).await.values().all(|o| *o == Outcome::Unreachable));
}

#[tokio::test]
async fn req_drv_025_026_an_s7_read_is_retried_once_then_the_connection_is_opened_again() {
    let plc = plc([(MARKERS, vec![1])]);
    plc.lock().unwrap().ignore_reads = 1;
    let mut running = run(&plc, &[("M0.0", TagType::Bool)]).await;
    assert_eq!(running.latest(1).await[&0], Outcome::Value(Value::Bool(true)), "the second attempt was answered");
    plc.lock().unwrap().ignore_reads = 2;
    while running.latest(1).await[&0] != Outcome::Timeout {}
    while running.latest(1).await[&0] != Outcome::Value(Value::Bool(true)) {}
    assert!(running.connection.health().online());
}

#[tokio::test]
async fn req_drv_066_a_write_is_one_element_read_back_and_a_bit_leaves_its_neighbours() {
    let plc = plc([(block(10), vec![0b1010_0101; 12]), (OUTPUTS, vec![0])]);
    let mut running = run(&plc, &[("DB10.DBX0.0", TagType::Bool)]).await;
    running.latest(1).await;
    let done = |value: Value| Execution::ReadBack { observed: value, matches: true };
    assert_eq!(running.write("DB10.DBX0.1", TagType::Bool, Value::Bool(true)).await, done(Value::Bool(true)));
    assert_eq!(running.write("DB10.DBX0.7", TagType::Bool, Value::Bool(false)).await, done(Value::Bool(false)));
    assert_eq!(running.write("DB10.DBD4", TagType::Float32, Value::Number(40.0)).await, done(Value::Number(40.0)));
    assert_eq!(running.write("DB10.DBW8", TagType::Int16, Value::Number(-2.0)).await, done(Value::Number(-2.0)));
    assert_eq!(running.write("DB10.DBB11", TagType::Uint16, Value::Number(9.0)).await, done(Value::Number(9.0)));
    let memory = plc.lock().unwrap().memory[&block(10)].clone();
    assert_eq!(memory, [0b0010_0111, 0xA5, 0xA5, 0xA5, 0x42, 0x20, 0, 0, 0xFF, 0xFE, 0xA5, 9]);
    let sent: Vec<(u8, u16, u32)> = plc.lock().unwrap().writes.iter().map(|(w, _)| (w.transport_size, w.count, w.bit_address)).collect();
    assert_eq!(sent, [(1, 1, 1), (1, 1, 7), (6, 1, 32), (4, 1, 64), (2, 1, 88)], "a bit goes as a bit, every value as one element");
    assert_eq!(running.write("DB10.DBB11", TagType::Uint16, Value::Number(300.0)).await, Execution::Unencodable);
    assert!(running.driver.write_handle().target(&address("I0.0"), TagType::Bool).is_err());
}

#[tokio::test]
async fn req_drv_066_a_refused_write_is_refused_and_an_unanswered_one_is_unknown_and_sent_once() {
    let plc = plc([(MARKERS, vec![0; 4])]);
    let mut running = run(&plc, &[("M0.0", TagType::Bool)]).await;
    running.latest(1).await;
    let on = Value::Bool(true);
    let refused = running.write("DB9.DBX0.0", TagType::Bool, on).await;
    assert_eq!((refused.reason().as_deref(), refused.observed()), (Some("refused_address_out_of_range"), None));
    plc.lock().unwrap().write_code = Some(0x01);
    assert_eq!(
        running.write("M0.0", TagType::Bool, on).await,
        Execution::Unknown,
        "a hardware fault does not say the write did not happen"
    );
    plc.lock().unwrap().write_code = None;
    plc.lock().unwrap().discard_writes = true;
    assert_eq!(running.write("M0.0", TagType::Bool, on).await, Execution::ReadBack { observed: Value::Bool(false), matches: false });
    plc.lock().unwrap().close_on_write = true;
    let before = plc.lock().unwrap().writes.len();
    assert_eq!(running.write("M0.0", TagType::Bool, on).await, Execution::Unknown);
    assert_eq!(running.write("M0.0", TagType::Bool, on).await, Execution::Down, "nothing is held for the reconnect");
    assert_eq!(plc.lock().unwrap().writes.len(), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn req_drv_008_a_nonstop_stream_of_commands_leaves_s7_polling_its_share() {
    let plc = plc([(block(10), vec![0; 40])]);
    let mut running = run(&plc, &[("DB10.DBW0", TagType::Int16)]).await;
    running.latest(1).await;
    running.polls_go_on_under_nonstop_commands().await;
}

#[tokio::test]
async fn req_cmd_033_an_s7_value_is_stamped_when_it_arrives_and_is_as_old_as_its_request() {
    let plc = plc([(block(1), vec![0, 0])]);
    plc.lock().unwrap().answer_delays = vec![Duration::from_millis(200); 20].into();
    let mut running = run(&plc, &[("DB1.DBW0", TagType::Int16)]).await;
    let age = running.lag_of_the_next_reading().await;
    assert!(age >= Duration::from_millis(200), "{age:?}");
}

#[tokio::test(start_paused = true)]
async fn req_drv_082_a_late_or_fragmented_s7_answer_is_never_taken_for_the_answer_to_another_read() {
    let blocks = 1..=4u8;
    for bytes_per_fragment in [usize::MAX, 11] {
        let plc = plc(blocks.clone().map(|n| (block(u16::from(n)), vec![n; 2])));
        {
            let mut plc = plc.lock().unwrap();
            plc.bytes_per_fragment = bytes_per_fragment;
            plc.answer_delays = [400, 0, 0, 250, 400, 0, 0].into_iter().cycle().take(70).map(Duration::from_millis).collect();
        }
        let (ours, theirs) = tokio::io::duplex(4096);
        tokio::spawn(serve(theirs, plc.clone()));
        let mut client = Client::open(ours, (0, 1), Duration::from_millis(300), 1).await.unwrap();
        for n in blocks.clone().cycle().take(40) {
            let range = Range { area: s7::Area::Block(u16::from(n)), start: 0, len: 2 };
            let answer = client.read(&[range]).await.unwrap_or_else(|e| panic!("{bytes_per_fragment} bytes per fragment: {e}"));
            let Reply::Done(items) = answer else { panic!("refused") };
            assert_eq!(items, [Ok(vec![n; 2])], "{bytes_per_fragment} bytes per fragment");
        }
        assert!(plc.lock().unwrap().reads.len() > 45, "some answers came after the timeout and were asked for again");
    }
}
