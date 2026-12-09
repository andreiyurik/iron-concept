#![no_main]

use iron_domain::alarm::{AlarmDef, Condition, Detector};
use iron_domain::decode::{decode, ByteOrder};
use iron_domain::scaling::{convert, Scaling};
use iron_domain::time::{Millis, Timestamp};
use iron_domain::{Quality, TagType, Value};
use iron_fuzz::Input;
use libfuzzer_sys::fuzz_target;

const TYPES: [TagType; 7] =
    [TagType::Bool, TagType::Int16, TagType::Int32, TagType::Uint16, TagType::Uint32, TagType::Float32, TagType::Float64];
const ORDERS: [ByteOrder; 4] = [ByteOrder::Abcd, ByteOrder::Cdab, ByteOrder::Badc, ByteOrder::Dcba];
const QUALITIES: [Quality; 3] = [Quality::Good, Quality::Uncertain, Quality::Bad];

fn finite(input: &mut Input<'_>) -> f64 {
    Some(number(input)).filter(|n| n.is_finite()).unwrap_or(0.0)
}

fn number(input: &mut Input<'_>) -> f64 {
    let bytes: [u8; 8] = std::array::from_fn(|_| input.byte());
    f64::from_be_bytes(bytes)
}

fuzz_target!(|data: &[u8]| {
    let mut input = Input::new(data);

    let ty = TYPES[usize::from(input.byte()) % TYPES.len()];
    let order = ORDERS[usize::from(input.byte() % 4)];
    let bit = match input.byte() {
        b if b >= 32 => None,
        b => Some(b),
    };
    let registers: Vec<u16> = (0..usize::from(input.byte() % 6)).map(|_| input.u16()).collect();
    let decoded = decode(ty, order, &registers, bit);
    if decoded.is_ok() {
        assert_eq!(registers.len(), ty.register_count());
        assert!(bit.is_none() || ty == TagType::Bool);
    }

    let raw = match decoded {
        Ok(Value::Number(n)) => n,
        _ => number(&mut input),
    };
    let scaling = Scaling { raw: (finite(&mut input), finite(&mut input)), engineering: (finite(&mut input), finite(&mut input)) };
    let range = (finite(&mut input), finite(&mut input));
    let (_, quality) = convert(raw, Some(scaling), Some(range));
    if !raw.is_finite() {
        assert_eq!(quality, Quality::Bad);
    }
    let (_, quality) = convert(raw, None, Some(range));
    if !raw.is_finite() {
        assert_eq!(quality, Quality::Bad);
    }

    let condition = match input.byte() % 3 {
        0 => Condition::High(finite(&mut input)),
        1 => Condition::Low(finite(&mut input)),
        _ => Condition::State(input.byte().is_multiple_of(2)),
    };
    let def = AlarmDef {
        condition,
        deadband: f64::from(input.u16()) / 16.0,
        on_delay: Millis::from_ms(i64::from(input.u16())),
        off_delay: Millis::from_ms(i64::from(input.u16())),
    };
    let mut detector = Detector::default();
    let mut t = Timestamp::EPOCH;
    let mut last = Timestamp::MIN;
    while !input.is_empty() {
        t = t.saturating_add(Millis::from_ms(i64::from(input.u16())));
        let value =
            if input.byte().is_multiple_of(4) { Value::Bool(input.byte().is_multiple_of(2)) } else { Value::Number(number(&mut input)) };
        let quality = QUALITIES[usize::from(input.byte() % 3)];
        let before = detector.active;
        let mut active = before;
        for transition in detector.update(&def, t, value, quality).into_iter().flatten() {
            assert_ne!(transition.active, active, "a transition that changes nothing");
            let latest = t.max(last.saturating_add(Millis::ONE));
            assert!(transition.at > last && transition.at <= latest, "transition at {:?} outside ({last:?}, {latest:?}]", transition.at);
            active = transition.active;
            last = transition.at;
        }
        assert_eq!(detector.active, active);
    }
});
