use std::fmt;

use super::{same_host, Access, Clash, Problem, Section};
use crate::diag;
use crate::model::{Connection, DEFAULT_RETRIES, DEFAULT_TIMEOUT, MAX_PORT, MAX_RETRIES};
use crate::schema::Shape::{Number, Text};
use crate::schema::{field, FieldSpec, EVIDENCE};
use iron_domain::TagType;

pub const SCHEME: &str = "s7";
pub const CONNECTION_FIELDS: &[FieldSpec] = &[
    field("host", Text),
    field("port", Number),
    field("cpu", Text),
    field("rack", Number),
    field("slot", Number),
    field("timeout", Text),
    field("retries", Number),
    EVIDENCE,
];
pub const DEFAULT_PORT: u16 = 102;
pub const DEFAULT_RACK: u8 = 0;
const MAX_RACK: u8 = 7;
const MAX_SLOT: u8 = 31;
const GRAMMAR: &str = "Expected s7://<host>/<address>, where <address> is DB10.DBX0.1, DB10.DBB0, DB10.DBW2, or DB10.DBD4 in a data block (DB1–DB65535), or M0.1, MB1, MW2, MD4 and the same with I and Q; a byte is 0–65535, a bit 0–7.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Area {
    Input,
    Output,
    Marker,
    Block(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Bit(u8),
    Byte,
    Word,
    DoubleWord,
}

impl Size {
    #[must_use]
    pub fn bytes(self) -> u16 {
        match self {
            Size::Bit(_) | Size::Byte => 1,
            Size::Word => 2,
            Size::DoubleWord => 4,
        }
    }

    #[must_use]
    pub fn types(self) -> &'static [TagType] {
        match self {
            Size::Bit(_) => &[TagType::Bool],
            Size::Byte => &[TagType::Uint16, TagType::Int16],
            Size::Word => &[TagType::Int16, TagType::Uint16],
            Size::DoubleWord => &[TagType::Float32, TagType::Int32, TagType::Uint32],
        }
    }

    fn of(ty: TagType) -> Option<Size> {
        [Size::Bit(0), Size::Word, Size::DoubleWord].into_iter().find(|s| s.types().contains(&ty))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Item {
    pub area: Area,
    pub byte: u16,
    pub size: Size,
}

impl fmt::Display for Item {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (area, bit) = match self.area {
            Area::Input => ("I", ""),
            Area::Output => ("Q", ""),
            Area::Marker => ("M", ""),
            Area::Block(number) => {
                write!(f, "DB{number}.")?;
                ("DB", "X")
            }
        };
        match self.size {
            Size::Bit(n) => write!(f, "{area}{bit}{}.{n}", self.byte),
            Size::Byte => write!(f, "{area}B{}", self.byte),
            Size::Word => write!(f, "{area}W{}", self.byte),
            Size::DoubleWord => write!(f, "{area}D{}", self.byte),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub host: String,
    pub item: Item,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub host: String,
    pub port: u16,
    pub rack: u8,
    pub slot: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cpu {
    S7300,
    S7400,
    S71200,
    S71500,
}

impl Cpu {
    const NAMES: &str = "s7-300, s7-400, s7-1200, or s7-1500";

    fn parse(name: &str) -> Option<Cpu> {
        match name {
            "s7-300" => Some(Cpu::S7300),
            "s7-400" => Some(Cpu::S7400),
            "s7-1200" => Some(Cpu::S71200),
            "s7-1500" => Some(Cpu::S71500),
            _ => None,
        }
    }

    fn slot(self) -> u8 {
        match self {
            Cpu::S7300 => 2,
            Cpu::S7400 => 3,
            Cpu::S71200 | Cpu::S71500 => 1,
        }
    }
}

fn number(text: &str) -> Option<u16> {
    text.parse().ok().filter(|_| text.bytes().all(|b| b.is_ascii_digit()))
}

fn parse_item(text: &str) -> Option<Item> {
    let (area, rest) = if let Some(block) = text.strip_prefix("DB") {
        let (block, rest) = block.split_once(".DB")?;
        (Area::Block(number(block).filter(|n| *n > 0)?), rest)
    } else if let Some(rest) = text.strip_prefix('I') {
        (Area::Input, rest)
    } else if let Some(rest) = text.strip_prefix('Q') {
        (Area::Output, rest)
    } else {
        (Area::Marker, text.strip_prefix('M')?)
    };
    let wide = [("B", Size::Byte), ("W", Size::Word), ("D", Size::DoubleWord)];
    let (byte, size) = if let Some((byte, size)) = wide.into_iter().find_map(|(letter, size)| Some((rest.strip_prefix(letter)?, size))) {
        (byte, size)
    } else {
        let rest = if matches!(area, Area::Block(_)) { rest.strip_prefix('X')? } else { rest };
        let (byte, bit) = rest.split_once('.')?;
        (byte, Size::Bit(u8::try_from(number(bit)?).ok().filter(|b| *b <= 7)?))
    };
    let byte = number(byte)?;
    byte.checked_add(size.bytes() - 1)?;
    Some(Item { area, byte, size })
}

fn as_written_elsewhere(text: &str) -> String {
    let upper = text.trim_start_matches('%').to_ascii_uppercase();
    let (area, rest) = [("E", "I"), ("A", "Q"), ("I", "I"), ("Q", "Q"), ("M", "M")]
        .into_iter()
        .find_map(|(written, area)| Some((area, upper.strip_prefix(written)?)))
        .unwrap_or(("", &upper));
    let rest = if area.is_empty() { rest } else { rest.strip_prefix('X').unwrap_or(rest) };
    format!("{area}{rest}")
}

fn correction(host: &str, text: &str) -> String {
    let meant = as_written_elsewhere(text);
    if parse_item(&meant).is_some() {
        return format!("Write s7://{host}/{meant}.");
    }
    if parse_item(&format!("{meant}.0")).is_some() {
        return format!("A bit is a byte and a bit number, 0–7: s7://{host}/{meant}.0.");
    }
    if let Some(whole) = meant.rsplit_once('.').and_then(|(whole, _)| parse_item(whole)) {
        let bit = Item { size: Size::Bit(0), ..whole };
        return format!("Only a bit has a second number. Write s7://{host}/{whole} for the whole value, or a bit such as s7://{host}/{bit}.");
    }
    if ["T", "C", "Z"].iter().any(|t| meant.strip_prefix(t).and_then(number).is_some()) {
        return "Timers and counters are not read. Let the PLC program copy the value into a data block and read it there.".to_string();
    }
    GRAMMAR.to_string()
}

pub fn parse(uri: &str) -> Result<Address, Problem> {
    let malformed = |message: &str, hint: &str| Problem::new(diag::BAD_ADDRESS, message, hint);
    let (host, text) = uri
        .strip_prefix("s7://")
        .and_then(|rest| rest.split_once('/'))
        .filter(|(host, _)| !host.is_empty())
        .ok_or_else(|| malformed("expected s7://<host>/<address>", GRAMMAR))?;
    let item = parse_item(text).ok_or_else(|| malformed(&format!("`{text}` is not an S7 address"), &correction(host, text)))?;
    Ok(Address { host: host.to_string(), item })
}

#[must_use]
pub fn misuse(address: &Address, ty: Option<TagType>, access: Access) -> Vec<Problem> {
    let mut problems = Vec::new();
    let Address { host, item } = address;
    if let Some(ty) = ty.filter(|ty| !item.size.types().contains(ty)) {
        let types: Vec<&str> = item.size.types().iter().map(|t| t.name()).collect();
        let types = types.join(" or ");
        let hint = match Size::of(ty) {
            Some(size) => {
                format!("If the PLC holds a {} there, write s7://{host}/{}. {item} takes `type: {types}`.", ty.name(), Item { size, ..*item })
            }
            None => format!("S7 values of 64 bits (LREAL, LINT) are not read. {item} takes `type: {types}`."),
        };
        problems.push(Problem::new(diag::BAD_ADDRESS, &format!("{item} does not hold a {}", ty.name()), &hint));
    }
    if access == Access::Write && item.area == Area::Input {
        let hint = "A command can write a data block (DB), a marker (M), or an output (Q).";
        problems.push(Problem::new(diag::COMMAND, "an S7 input is read-only", hint));
    }
    problems
}

#[must_use]
pub fn unfit(_: &Address, _: TagType, _: &Settings) -> Option<Problem> {
    None
}

#[must_use]
pub fn concerns(_: &str, _: &Settings) -> Vec<Problem> {
    Vec::new()
}

#[must_use]
pub fn clash(_: &Settings, _: &Settings, _: &str) -> Option<Clash> {
    None
}

#[must_use]
pub fn device(settings: &Settings) -> String {
    format!("s7 {}:{} rack {} slot {}", same_host(&settings.host), settings.port, settings.rack, settings.slot)
}

#[must_use]
pub fn endpoint(settings: &Settings) -> String {
    format!("{}:{}", settings.host, settings.port)
}

#[must_use]
pub fn literal(host: &str) -> Connection {
    let settings = Settings { host: host.to_string(), port: DEFAULT_PORT, rack: DEFAULT_RACK, slot: Cpu::S71500.slot() };
    Connection { timeout: DEFAULT_TIMEOUT, retries: DEFAULT_RETRIES, settings: super::Settings::S7(settings) }
}

pub fn read(section: &mut Section<'_>) -> Connection {
    let host = section.host();
    let port = section.whole("port", (1, MAX_PORT), DEFAULT_PORT);
    let unknown = Problem::new(diag::CONNECTION, "unknown S7 CPU family", &format!("Use {}.", Cpu::NAMES));
    let cpu = section.one_of("cpu", Cpu::parse, unknown, ("s7-1500", Cpu::S71500));
    let rack = section.whole("rack", (0, MAX_RACK), DEFAULT_RACK);
    if cpu == Cpu::S7400 {
        let hint = "The slot of an S7-400 CPU depends on the width of its power supply. Read it in the hardware configuration and add, for example, `slot: 3`.";
        section.require("slot", "cpu", Problem::new(diag::CONNECTION, "an S7-400 needs its `slot`", hint));
    }
    let slot = section.whole("slot", (0, MAX_SLOT), cpu.slot());
    let timeout = section.positive_duration("timeout", DEFAULT_TIMEOUT);
    let retries = section.whole("retries", (0, MAX_RETRIES), DEFAULT_RETRIES);
    Connection { timeout, retries, settings: super::Settings::S7(Settings { host, port, rack, slot }) }
}
