pub mod alarm;
pub mod decode;
pub mod expr;
pub mod publish;
pub mod scaling;
pub mod sim;
pub mod source;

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
pub fn duration_ms(text: &str) -> Option<i64> {
    let split = text.find(|c: char| !c.is_ascii_digit() && c != '.')?;
    let (number, unit) = text.split_at(split);
    let scale = match unit {
        "ms" => 1.0,
        "s" => 1_000.0,
        "m" => 60_000.0,
        "h" => 3_600_000.0,
        _ => return None,
    };
    let value: f64 = number.parse().ok()?;
    value.is_finite().then_some((value * scale) as i64)
}
