use iron_domain::command::hold_value;
use iron_domain::poll::Outcome;
use iron_domain::{TagType, Value};
use opcua_types::{DataValue, StatusCode, Variant};

#[must_use]
pub fn outcome(ty: TagType, data: &DataValue) -> Outcome {
    let status = data.status.unwrap_or(StatusCode::Good);
    if status.is_bad() {
        return Outcome::Refused;
    }
    match data.value.as_ref().and_then(|v| decode(ty, v)) {
        Some(value) if status.is_uncertain() => Outcome::Uncertain(value),
        Some(value) => Outcome::Value(value),
        None => Outcome::Undecodable,
    }
}

#[must_use]
pub fn decode(ty: TagType, value: &Variant) -> Option<Value> {
    let number = match value {
        Variant::Boolean(b) => return hold_value(ty, Value::Bool(*b)).ok(),
        Variant::SByte(n) => f64::from(*n),
        Variant::Byte(n) => f64::from(*n),
        Variant::Int16(n) => f64::from(*n),
        Variant::UInt16(n) => f64::from(*n),
        Variant::Int32(n) => f64::from(*n),
        Variant::UInt32(n) => f64::from(*n),
        Variant::Int64(n) => *n as f64,
        Variant::UInt64(n) => *n as f64,
        Variant::Float(n) => f64::from(*n),
        Variant::Double(n) => *n,
        _ => return None,
    };
    hold_value(ty, Value::Number(number)).ok()
}

#[must_use]
pub fn encode(ty: TagType, value: Value) -> Option<Variant> {
    Some(match (ty, hold_value(ty, value).ok()?) {
        (_, Value::Bool(b)) => Variant::Boolean(b),
        (TagType::Int16, Value::Number(n)) => Variant::Int16(n as i16),
        (TagType::Uint16, Value::Number(n)) => Variant::UInt16(n as u16),
        (TagType::Int32, Value::Number(n)) => Variant::Int32(n as i32),
        (TagType::Uint32, Value::Number(n)) => Variant::UInt32(n as u32),
        (TagType::Float32, Value::Number(n)) => Variant::Float(n as f32),
        (TagType::Float64, Value::Number(n)) => Variant::Double(n),
        (TagType::Bool, Value::Number(_)) => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(ty: TagType, value: Variant, status: StatusCode) -> Outcome {
        outcome(ty, &DataValue { value: Some(value), status: Some(status), ..Default::default() })
    }

    #[test]
    fn req_drv_047_a_status_code_decides_the_outcome_before_the_value_does() {
        let seven = Value::Number(7.0);
        assert_eq!(read(TagType::Int16, Variant::Int32(7), StatusCode::Good), Outcome::Value(seven));
        assert_eq!(read(TagType::Int16, Variant::Int32(7), StatusCode::UncertainLastUsableValue), Outcome::Uncertain(seven));
        assert_eq!(read(TagType::Int16, Variant::Int32(7), StatusCode::BadSensorFailure), Outcome::Refused);
    }

    #[test]
    fn req_drv_047_a_value_the_tag_type_cannot_hold_is_undecodable_never_converted() {
        for (ty, value) in [
            (TagType::Int16, Variant::Int32(40_000)),
            (TagType::Int16, Variant::Double(1.5)),
            (TagType::Uint16, Variant::Int16(-1)),
            (TagType::Bool, Variant::Int16(1)),
            (TagType::Int16, Variant::Boolean(true)),
            (TagType::Float32, Variant::Double(f64::NAN)),
            (TagType::Float64, Variant::String("7".into())),
        ] {
            assert_eq!(read(ty, value, StatusCode::Good), Outcome::Undecodable, "{ty:?}");
        }
        assert_eq!(outcome(TagType::Bool, &DataValue::default()), Outcome::Undecodable, "good, but with no value");
    }

    #[test]
    fn req_drv_048_a_command_value_is_sent_in_the_declared_type() {
        assert_eq!(encode(TagType::Int16, Value::Number(-3.0)), Some(Variant::Int16(-3)));
        assert_eq!(encode(TagType::Uint32, Value::Number(4e9)), Some(Variant::UInt32(4_000_000_000)));
        assert_eq!(encode(TagType::Float32, Value::Number(0.5)), Some(Variant::Float(0.5)));
        assert_eq!(encode(TagType::Bool, Value::Bool(true)), Some(Variant::Boolean(true)));
        assert_eq!(encode(TagType::Uint16, Value::Number(-1.0)), None);
        assert_eq!(encode(TagType::Bool, Value::Number(1.0)), None);
    }
}
