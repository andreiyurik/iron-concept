pub mod alarm;
pub mod alarm_state;
pub mod decode;
pub mod expr;
pub mod history;
pub mod poll;
pub mod publish;
pub mod scaling;
pub mod sim;
pub mod source;
pub mod transport;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Quality {
    Good,
    Uncertain,
    Bad,
}

impl Quality {
    #[must_use]
    pub fn worst(self, other: Quality) -> Quality {
        self.max(other)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    Number(f64),
    Bool(bool),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    pub value: Value,
    pub quality: Quality,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TagType {
    Bool,
    Int16,
    Int32,
    Uint16,
    Uint32,
    Float32,
    Float64,
}

impl TagType {
    pub const NAMES: &str = "bool, int16, int32, uint16, uint32, float32, or float64";

    #[must_use]
    pub fn expr_type(self) -> expr::Type {
        if self == TagType::Bool {
            expr::Type::Bool
        } else {
            expr::Type::Number
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<TagType> {
        Some(match s {
            "bool" => TagType::Bool,
            "int16" => TagType::Int16,
            "int32" => TagType::Int32,
            "uint16" => TagType::Uint16,
            "uint32" => TagType::Uint32,
            "float32" => TagType::Float32,
            "float64" => TagType::Float64,
            _ => return None,
        })
    }

    #[must_use]
    pub fn hold(self, value: Value) -> Value {
        let Value::Number(n) = value else { return value };
        let bounds = match self {
            TagType::Bool | TagType::Float64 => return value,
            TagType::Float32 => return Value::Number(f64::from(n as f32)),
            TagType::Int16 => (f64::from(i16::MIN), f64::from(i16::MAX)),
            TagType::Uint16 => (0.0, f64::from(u16::MAX)),
            TagType::Int32 => (f64::from(i32::MIN), f64::from(i32::MAX)),
            TagType::Uint32 => (0.0, f64::from(u32::MAX)),
        };
        Value::Number(n.round().clamp(bounds.0, bounds.1))
    }

    #[must_use]
    pub fn register_count(self) -> usize {
        match self {
            TagType::Bool | TagType::Int16 | TagType::Uint16 => 1,
            TagType::Int32 | TagType::Uint32 | TagType::Float32 => 2,
            TagType::Float64 => 4,
        }
    }
}

#[must_use]
pub fn is_path_segment(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase()) && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

#[must_use]
pub fn duration_ms(text: &str) -> Option<i64> {
    let split = text.find(|c: char| !c.is_ascii_digit() && c != '.')?;
    let (number, unit) = text.split_at(split);
    let scale: u64 = match unit {
        "ms" => 1,
        "s" => 1_000,
        "m" => 60_000,
        "h" => 3_600_000,
        "d" => 86_400_000,
        _ => return None,
    };
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    if !digits(whole) || (number.contains('.') && !digits(fraction)) {
        return None;
    }
    let mut product: Vec<u64> = Vec::new();
    let mut carry = 0u64;
    for digit in whole.bytes().chain(fraction.bytes()).rev() {
        let n = u64::from(digit - b'0') * scale + carry;
        product.push(n % 10);
        carry = n / 10;
    }
    while carry > 0 {
        product.push(carry % 10);
        carry /= 10;
    }
    product.iter().skip(fraction.len()).rev().try_fold(0i64, |ms, d| ms.checked_mul(10)?.checked_add(i64::try_from(*d).ok()?))
}

#[must_use]
pub fn duration_text(ms: i64) -> String {
    let units = [("d", 86_400_000), ("h", 3_600_000), ("m", 60_000), ("s", 1_000)];
    if ms == 0 {
        return "0s".to_string();
    }
    match units.iter().find(|(_, scale)| ms % scale == 0) {
        Some((unit, scale)) => format!("{}{unit}", ms / scale),
        None => format!("{ms}ms"),
    }
}
