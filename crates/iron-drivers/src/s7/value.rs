use iron_config::protocol::s7::Size;
use iron_domain::decode::{self, ByteOrder};
use iron_domain::{TagType, Value};

#[must_use]
pub fn decode(size: Size, ty: TagType, bytes: &[u8]) -> Option<Value> {
    match (size, ty, bytes) {
        (Size::Bit(bit), TagType::Bool, [byte]) => Some(Value::Bool(byte >> bit & 1 == 1)),
        (Size::Byte, TagType::Uint16, [byte]) => Some(Value::Number(f64::from(*byte))),
        (Size::Byte, TagType::Int16, [byte]) => Some(Value::Number(f64::from(byte.cast_signed()))),
        (Size::Word | Size::DoubleWord, _, _) if size.types().contains(&ty) => {
            let words: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|w| u16::from_be_bytes(*w)).collect();
            decode::decode(ty, ByteOrder::Abcd, &words, None).ok()
        }
        _ => None,
    }
}

#[must_use]
pub fn encode(size: Size, ty: TagType, value: Value) -> Option<Vec<u8>> {
    if !size.types().contains(&ty) {
        return None;
    }
    if let Value::Bool(on) = value {
        return (ty == TagType::Bool).then(|| vec![u8::from(on)]);
    }
    let bytes: Vec<u8> = decode::encode(ty, ByteOrder::Abcd, value).ok()?.into_iter().flat_map(u16::to_be_bytes).collect();
    match (size, &bytes[..]) {
        (Size::Byte, [_, low]) => (decode(size, ty, &[*low]) == Some(value)).then(|| vec![*low]),
        _ => Some(bytes),
    }
}
