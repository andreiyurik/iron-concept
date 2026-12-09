use crate::{TagType, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ByteOrder {
    #[default]
    Abcd,
    Cdab,
    Badc,
    Dcba,
}

impl ByteOrder {
    pub const NAMES: &str = "ABCD, CDAB, BADC, or DCBA";

    #[must_use]
    pub fn parse(s: &str) -> Option<ByteOrder> {
        Some(match s {
            "ABCD" => ByteOrder::Abcd,
            "CDAB" => ByteOrder::Cdab,
            "BADC" => ByteOrder::Badc,
            "DCBA" => ByteOrder::Dcba,
            _ => return None,
        })
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            ByteOrder::Abcd => "ABCD",
            ByteOrder::Cdab => "CDAB",
            ByteOrder::Badc => "BADC",
            ByteOrder::Dcba => "DCBA",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    RegisterCount { expected: usize, got: usize },
    Bit,
}

pub fn decode(ty: TagType, order: ByteOrder, registers: &[u16], bit: Option<u8>) -> Result<Value, DecodeError> {
    let expected = ty.register_count();
    if registers.len() != expected {
        return Err(DecodeError::RegisterCount { expected, got: registers.len() });
    }
    if ty == TagType::Bool {
        return match bit {
            Some(b) if b > 15 => Err(DecodeError::Bit),
            Some(b) => Ok(Value::Bool(registers[0] >> b & 1 == 1)),
            None => Ok(Value::Bool(registers[0] != 0)),
        };
    }
    if bit.is_some() {
        return Err(DecodeError::Bit);
    }
    let mut words: Vec<u16> = registers.to_vec();
    if matches!(order, ByteOrder::Cdab | ByteOrder::Dcba) {
        words.reverse();
    }
    if matches!(order, ByteOrder::Badc | ByteOrder::Dcba) {
        for w in &mut words {
            *w = w.swap_bytes();
        }
    }
    let mut bytes = [0u8; 8];
    for (i, w) in words.iter().enumerate() {
        bytes[i * 2..i * 2 + 2].copy_from_slice(&w.to_be_bytes());
    }
    let b2 = [bytes[0], bytes[1]];
    let b4 = [bytes[0], bytes[1], bytes[2], bytes[3]];
    Ok(Value::Number(match ty {
        TagType::Int16 => f64::from(i16::from_be_bytes(b2)),
        TagType::Uint16 => f64::from(u16::from_be_bytes(b2)),
        TagType::Int32 => f64::from(i32::from_be_bytes(b4)),
        TagType::Uint32 => f64::from(u32::from_be_bytes(b4)),
        TagType::Float32 => f64::from(f32::from_be_bytes(b4)),
        TagType::Float64 => f64::from_be_bytes(bytes),
        TagType::Bool => unreachable!("handled above"),
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncodeError {
    Kind,
    NotFinite,
    OutOfRange,
    NotWhole,
}

pub fn encode(ty: TagType, order: ByteOrder, value: Value) -> Result<Vec<u16>, EncodeError> {
    let n = match (ty, value) {
        (TagType::Bool, Value::Bool(b)) => return Ok(vec![u16::from(b)]),
        (TagType::Bool, Value::Number(_)) | (_, Value::Bool(_)) => return Err(EncodeError::Kind),
        (_, Value::Number(n)) => n,
    };
    if !n.is_finite() {
        return Err(EncodeError::NotFinite);
    }
    let whole = |low: f64, high: f64| -> Result<f64, EncodeError> {
        if n.fract() != 0.0 {
            return Err(EncodeError::NotWhole);
        }
        if n < low || n > high {
            return Err(EncodeError::OutOfRange);
        }
        Ok(n)
    };
    let bytes: Vec<u8> = match ty {
        TagType::Int16 => (whole(f64::from(i16::MIN), f64::from(i16::MAX))? as i16).to_be_bytes().to_vec(),
        TagType::Uint16 => (whole(0.0, f64::from(u16::MAX))? as u16).to_be_bytes().to_vec(),
        TagType::Int32 => (whole(f64::from(i32::MIN), f64::from(i32::MAX))? as i32).to_be_bytes().to_vec(),
        TagType::Uint32 => (whole(0.0, f64::from(u32::MAX))? as u32).to_be_bytes().to_vec(),
        TagType::Float32 => {
            if n.abs() > f64::from(f32::MAX) {
                return Err(EncodeError::OutOfRange);
            }
            (n as f32).to_be_bytes().to_vec()
        }
        TagType::Float64 => n.to_be_bytes().to_vec(),
        TagType::Bool => return Err(EncodeError::Kind),
    };
    let mut words: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|w| u16::from_be_bytes(*w)).collect();
    if matches!(order, ByteOrder::Badc | ByteOrder::Dcba) {
        for w in &mut words {
            *w = w.swap_bytes();
        }
    }
    if matches!(order, ByteOrder::Cdab | ByteOrder::Dcba) {
        words.reverse();
    }
    Ok(words)
}
