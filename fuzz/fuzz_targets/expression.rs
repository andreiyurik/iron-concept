#![no_main]

use iron_domain::expr::{expand, parse, Param, Type};
use iron_domain::{Quality, Sample, Value};
use iron_fuzz::{text, Input};
use libfuzzer_sys::fuzz_target;

const VALUES: [Value; 8] = [
    Value::Number(0.0),
    Value::Number(1.5),
    Value::Number(-1.0),
    Value::Number(f64::MAX),
    Value::Number(-0.0),
    Value::Number(f64::NAN),
    Value::Bool(true),
    Value::Bool(false),
];

const QUALITIES: [Quality; 3] = [Quality::Good, Quality::Uncertain, Quality::Bad];

fn slot(name: &str, choices: &[u8]) -> u8 {
    let hash = name.bytes().fold(0usize, |h, b| h.wrapping_mul(31).wrapping_add(usize::from(b)));
    choices.get(hash % choices.len().max(1)).copied().unwrap_or(0)
}

fuzz_target!(|data: &[u8]| {
    let mut input = Input::new(data);
    let choices = input.bytes(8).to_vec();
    let src = text(input.rest());
    let sample = |name: &str| -> Option<Sample> {
        let pick = slot(name, &choices);
        (pick % 16 != 15).then(|| Sample { value: VALUES[usize::from(pick % 8)], quality: QUALITIES[usize::from(pick / 8 % 3)] })
    };

    if let Ok(expr) = parse(&src) {
        let worst = expr.refs().iter().map(|name| sample(name).map_or(Quality::Bad, |s| s.quality)).fold(Quality::Good, Quality::worst);
        let evaluated = expr.evaluate(&sample);
        match evaluated.value {
            Some(Value::Number(n)) => {
                assert!(n.is_finite(), "a non-finite result {n}");
                assert_eq!(evaluated.quality, worst);
            }
            Some(Value::Bool(_)) => assert_eq!(evaluated.quality, worst),
            None => assert_eq!(evaluated.quality, Quality::Bad),
        }
        if expr.suppresses(&sample) {
            assert!(expr.refs().iter().all(|name| sample(name).is_some_and(|s| s.quality == Quality::Good)));
        }
        let _ = expr.check(&|name| {
            sample(name).map(|s| match s.value {
                Value::Number(_) => Type::Number,
                Value::Bool(_) => Type::Bool,
            })
        });
    }

    let expanded = expand(&src, &|name| match slot(name, &choices) % 4 {
        0 => None,
        1 => Some(Param::Text(name.to_uppercase())),
        2 => Some(Param::Number { value: f64::from(slot(name, &choices)), int: true, written: None }),
        _ => Some(Param::Number { value: f64::from(slot(name, &choices)) / 7.0, int: false, written: None }),
    });
    if let Ok(Param::Number { value, .. }) = expanded {
        assert!(value.is_finite(), "a non-finite expansion {value}");
    }
});
