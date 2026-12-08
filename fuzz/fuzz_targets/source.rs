#![no_main]

use iron_domain::decode::ByteOrder;
use iron_domain::expr::Type;
use iron_domain::sim::{parse_sim, seed};
use iron_domain::source::{from_datasheet, host_segment, parse_modbus, Table};
use iron_domain::{duration_ms, is_path_segment, Value};
use iron_fuzz::text;
use libfuzzer_sys::fuzz_target;

fn table_name(table: Table) -> &'static str {
    match table {
        Table::Coil => "coil",
        Table::Discrete => "discrete",
        Table::Holding => "holding",
        Table::Input => "input",
    }
}

fn order_name(order: ByteOrder) -> &'static str {
    match order {
        ByteOrder::Abcd => "ABCD",
        ByteOrder::Cdab => "CDAB",
        ByteOrder::Badc => "BADC",
        ByteOrder::Dcba => "DCBA",
    }
}

fn kind(value: Value) -> Type {
    match value {
        Value::Number(n) => {
            assert!(n.is_finite(), "a generator produced {n}");
            Type::Number
        }
        Value::Bool(_) => Type::Bool,
    }
}

fuzz_target!(|data: &[u8]| {
    let src = text(data);

    if let Ok(source) = parse_modbus(&src) {
        let mut canonical = format!("modbus://{}/{}/0x{:04X}", source.host, table_name(source.table), source.address);
        let query: Vec<String> =
            source.bit.map(|b| format!("bit={b}")).into_iter().chain(source.order.map(|o| format!("order={}", order_name(o)))).collect();
        if !query.is_empty() {
            canonical = format!("{canonical}?{}", query.join("&"));
        }
        assert_eq!(parse_modbus(&canonical).as_ref(), Ok(&source), "{canonical} reads differently from {src:?}");
        assert!(is_path_segment(&host_segment(&source.host)));
    }
    assert!(is_path_segment(&host_segment(&src)), "{:?} is not a path segment", host_segment(&src));
    let _ = from_datasheet(&src);

    if let Ok(generator) = parse_sim(&src) {
        let expected = generator.kind();
        let seed = seed(&src);
        for (t_ms, scan_ms) in [(0, 1000), (1, 1), (999, 1000), (60_000, 1000), (u64::MAX, u64::MAX), (u64::MAX, 1 << 60)] {
            assert_eq!(kind(generator.value_at(t_ms, scan_ms, seed)), expected);
        }
        let mut stepper = generator.stepper(250, seed);
        for sample in [3, 1, 40, 0] {
            assert_eq!(kind(stepper.value(sample)), expected);
        }
    }

    if let Some(ms) = duration_ms(&src) {
        assert!(ms >= 0, "{src:?} is {ms} ms");
    }
});
