#![no_main]

use iron_config::protocol::{mqtt, s7};
use iron_domain::decode::ByteOrder;
use iron_domain::expr::Type;
use iron_domain::path::{is_path_segment, Alias};
use iron_domain::sim::{parse_sim, seed};
use iron_domain::source::{from_datasheet, parse_modbus, Table};
use iron_domain::time::Millis;
use iron_domain::Value;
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
        assert!(is_path_segment(Alias::of_host(&source.host).as_str()));
    }
    assert!(is_path_segment(Alias::of_host(&src).as_str()), "{:?} is not a path segment", Alias::of_host(&src));
    let _ = from_datasheet(&src);

    if let Ok(address) = s7::parse(&src) {
        let canonical = format!("s7://{}/{}", address.host, address.item);
        assert_eq!(s7::parse(&canonical).as_ref(), Ok(&address), "{canonical} reads differently from {src:?}");
    }

    let _ = mqtt::parse(&src);

    if let Ok(generator) = parse_sim(&src) {
        let expected = generator.kind();
        let seed = seed(&src);
        for (t_ms, scan_ms) in [(0, 1000), (1, 1), (999, 1000), (60_000, 1000), (i64::MAX, i64::MAX), (i64::MAX, 1 << 60)] {
            let value = generator.value_at(Millis::from_ms(t_ms), Millis::from_ms(scan_ms), seed);
            assert_eq!(value.map(kind), expected.filter(|_| !generator.is_process()));
        }
        let mut stepper = generator.stepper(Millis::from_ms(250), seed);
        for sample in [3, 1, 40, 0] {
            if !generator.is_process() {
                assert_eq!(stepper.value(sample, &|_| None).map(kind), expected);
            }
        }
    }

    if let Some(span) = Millis::parse(&src) {
        assert!(span >= Millis::ZERO, "{src:?} is {} ms", span.as_ms());
    }
});
