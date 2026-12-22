use super::{Access, Problem, Section};
use crate::diag;
use crate::model::{Connection, DEFAULT_RETRIES, DEFAULT_TIMEOUT, MAX_PORT, MAX_RETRIES};
use crate::schema::Shape::{Number, Text};
use crate::schema::{field, FieldSpec, EVIDENCE};
use iron_domain::decode::ByteOrder;
use iron_domain::poll::MAX_REGISTERS;
use iron_domain::source::{parse_modbus, SourceError, Table};
use iron_domain::TagType;

pub use iron_domain::source::ModbusSource as Address;

pub const SCHEME: &str = "modbus";
pub const CONNECTION_FIELDS: &[FieldSpec] = &[
    field("host", Text),
    field("port", Number),
    field("unit", Number),
    field("order", Text),
    field("timeout", Text),
    field("retries", Number),
    field("max_block", Number),
    field("max_gap", Number),
    field("concurrency", Number),
    field("serial", Text),
    EVIDENCE,
];
pub const DEFAULT_PORT: u16 = 502;
pub const DEFAULT_UNIT: u8 = 1;
pub const DEFAULT_ORDER: ByteOrder = ByteOrder::Abcd;
pub const DEFAULT_MAX_BLOCK: u16 = MAX_REGISTERS;
pub const DEFAULT_MAX_GAP: u16 = 0;
const MAX_CONCURRENCY: u16 = 64;

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub host: String,
    pub port: u16,
    pub unit: u8,
    pub order: ByteOrder,
    pub max_block: u16,
    pub max_gap: u16,
}

pub fn parse(uri: &str) -> Result<Address, Problem> {
    parse_modbus(uri).map_err(|e| match e {
        SourceError::DatasheetNotation { suggested } => {
            let hint = format!("Source addresses are zero-based protocol addresses. This one is most likely {suggested} (0x{suggested:04X}). If you mean the literal address, write it in hexadecimal.");
            Problem::new(diag::DATASHEET_ADDR, "datasheet address notation is not accepted", &hint)
        }
        SourceError::Syntax(message) => malformed(&message),
        SourceError::Scheme => malformed("not a modbus:// address"),
    })
}

fn malformed(message: &str) -> Problem {
    Problem::new(diag::BAD_ADDRESS, message, "Expected modbus://<host>/<table>/<address>[?bit=<n>][&order=<order>].")
}

#[must_use]
pub fn misuse(address: &Address, ty: Option<TagType>, access: Access) -> Vec<Problem> {
    let mut problems = Vec::new();
    if address.bit.is_some() && ty.is_some_and(|t| t != TagType::Bool) {
        let hint = "Remove `?bit=` or make the tag `type: bool`.";
        problems.push(Problem::new(diag::BAD_ADDRESS, "`bit` applies to bool tags only", hint));
    }
    if access == Access::Read {
        return problems;
    }
    if !matches!(address.table, Table::Coil | Table::Holding) {
        let hint = "A command can write a `coil` or a `holding` register.";
        problems.push(Problem::new(diag::COMMAND, "this Modbus table is read-only", hint));
    }
    if address.bit.is_some() {
        let hint = "Write a coil, or a whole holding register. IRON never read-modify-writes a register, because the device may change the other bits in between.";
        problems.push(Problem::new(diag::COMMAND_TARGET, "a command cannot write one bit of a register", hint));
    }
    problems
}

#[must_use]
pub fn unfit(address: &Address, ty: TagType, settings: &Settings) -> Option<Problem> {
    let width = if address.table.is_register() { ty.register_count() } else { 1 };
    let (host, max_block) = (&address.host, settings.max_block);
    (width > usize::from(max_block)).then(|| {
        let message = format!("this value needs {width} registers in one request, but connection `{host}` has max_block {max_block}");
        let hint = format!("Raise max_block of `{host}` to at least {width}; a value is never split across requests.");
        Problem::new(diag::CONNECTION_BLOCK, &message, &hint)
    })
}

#[must_use]
pub fn endpoint(settings: &Settings) -> String {
    format!("{}:{}", settings.host, settings.port)
}

#[must_use]
pub fn concerns(_: &str, _: &Settings) -> Vec<Problem> {
    Vec::new()
}

#[must_use]
pub fn literal(host: &str) -> Connection {
    Connection {
        timeout: DEFAULT_TIMEOUT,
        retries: DEFAULT_RETRIES,
        settings: super::Settings::Modbus(Settings {
            host: host.to_string(),
            port: DEFAULT_PORT,
            unit: DEFAULT_UNIT,
            order: DEFAULT_ORDER,
            max_block: DEFAULT_MAX_BLOCK,
            max_gap: DEFAULT_MAX_GAP,
        }),
    }
}

pub fn read(section: &mut Section<'_>) -> Connection {
    let host = section.host();
    let port = section.whole("port", (1, MAX_PORT), DEFAULT_PORT);
    let unit = section.whole("unit", (0, u8::MAX), DEFAULT_UNIT);
    let order_problem = Problem::new(diag::CONNECTION, "unknown byte order", &format!("Use {}.", ByteOrder::NAMES));
    let order = section.one_of("order", ByteOrder::parse, order_problem, (DEFAULT_ORDER.name(), DEFAULT_ORDER));
    let timeout = section.positive_duration("timeout", DEFAULT_TIMEOUT);
    let retries = section.whole("retries", (0, MAX_RETRIES), DEFAULT_RETRIES);
    let max_block = section.whole("max_block", (1, MAX_REGISTERS), DEFAULT_MAX_BLOCK);
    let max_gap = section.whole("max_gap", (0, MAX_REGISTERS), DEFAULT_MAX_GAP);
    section.optional_whole("concurrency", (1, MAX_CONCURRENCY));
    Connection { timeout, retries, settings: super::Settings::Modbus(Settings { host, port, unit, order, max_block, max_gap }) }
}
