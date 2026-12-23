use super::{same_host, Access, Clash, Problem, Section};
use crate::diag;
use crate::model::{Connection, DEFAULT_RETRIES, DEFAULT_TIMEOUT, MAX_PORT, MAX_RETRIES};
use crate::schema::Shape::{Number, Text};
use crate::schema::{field, FieldSpec, EVIDENCE};
use iron_domain::decode::ByteOrder;
use iron_domain::link::{Link, Parity, SerialLine};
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
    field("baud", Number),
    field("parity", Text),
    field("stop_bits", Number),
    field("framing", Text),
    EVIDENCE,
];
pub const DEFAULT_PORT: u16 = 502;
pub const DEFAULT_UNIT: u8 = 1;
pub const DEFAULT_ORDER: ByteOrder = ByteOrder::Abcd;
pub const DEFAULT_MAX_BLOCK: u16 = MAX_REGISTERS;
pub const DEFAULT_MAX_GAP: u16 = 0;
pub const DEFAULT_BAUD: u32 = 9600;
pub const DEFAULT_PARITY: Parity = Parity::None;
pub const DEFAULT_STOP_BITS: u8 = 1;
const BAUD_RANGE: (u32, u32) = (300, 4_000_000);
const MAX_CONCURRENCY: u16 = 64;
const BROADCAST_UNIT: u8 = 0;
const REGISTERS_IN_A_TABLE: usize = 1 << 16;

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub link: Link,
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
    if let Some(ty) = ty {
        problems.extend(outside_the_table(address, ty));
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

fn outside_the_table(address: &Address, ty: TagType) -> Option<Problem> {
    let Address { table, address: first, .. } = address;
    if !table.is_register() {
        let hint = "A coil and a discrete input hold one bit: make the type bool, or read a number from `holding` or `input`.";
        let message = format!("`{}` holds true or false, not a {}", table.name(), ty.name());
        return (ty != TagType::Bool).then(|| Problem::new(diag::BAD_ADDRESS, &message, hint));
    }
    let width = ty.register_count();
    (usize::from(*first) + width > REGISTERS_IN_A_TABLE).then(|| {
        let message = format!("a {} takes {width} registers, and only {} are left from address {first}", ty.name(), REGISTERS_IN_A_TABLE - usize::from(*first));
        Problem::new(diag::BAD_ADDRESS, &message, "The last register is 65535. Correct the address, or the type.")
    })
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
pub fn device(settings: &Settings) -> String {
    let line = match &settings.link {
        Link::Tcp { host, port } | Link::RtuOverTcp { host, port } => format!("{}:{port}", same_host(host)),
        Link::Serial(line) => line.path.trim().to_string(),
    };
    format!("modbus {line} unit {}", settings.unit)
}

#[must_use]
pub fn endpoint(settings: &Settings) -> String {
    match &settings.link {
        Link::Tcp { .. } => settings.link.to_string(),
        Link::RtuOverTcp { .. } | Link::Serial(_) => format!("{} unit {}", settings.link, settings.unit),
    }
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
            link: Link::Tcp { host: host.to_string(), port: DEFAULT_PORT },
            unit: DEFAULT_UNIT,
            order: DEFAULT_ORDER,
            max_block: DEFAULT_MAX_BLOCK,
            max_gap: DEFAULT_MAX_GAP,
        }),
    }
}

fn serial_line(section: &mut Section<'_>) -> SerialLine {
    for field in ["host", "port", "framing"] {
        let message = format!("`{field}` does not apply to a device on a serial port");
        let hint = "Keep `serial` for a port of this machine, or `host` and `port` for a device or gateway on the network.";
        section.problem(field, Problem::new(diag::TRANSPORT_FIELD, &message, hint));
    }
    let path = section.text("serial").unwrap_or_default().to_string();
    if !path.starts_with('/') {
        let hint = "Write the port's path, such as /dev/ttyUSB0. A name from /dev/serial/by-id/ stays the same when adapters are plugged in another order.";
        section.problem("serial", Problem::new(diag::CONNECTION, "`serial` is not the path of a serial port", hint));
    }
    let baud = section.whole("baud", BAUD_RANGE, DEFAULT_BAUD);
    let unknown = Problem::new(diag::CONNECTION, "unknown parity", &format!("Use {}.", Parity::NAMES));
    let parity = section.one_of("parity", Parity::parse, unknown, (DEFAULT_PARITY.name(), DEFAULT_PARITY));
    let stop_bits = section.whole("stop_bits", (1, 2), DEFAULT_STOP_BITS);
    SerialLine { path, baud, parity, stop_bits }
}

fn network(section: &mut Section<'_>) -> Link {
    for field in ["baud", "parity", "stop_bits"] {
        let message = format!("`{field}` needs `serial`, the port it describes");
        let hint = "Add, for example, `serial: /dev/ttyUSB0`. The line behind a network gateway is set in the gateway itself.";
        section.problem(field, Problem::new(diag::TRANSPORT_FIELD, &message, hint));
    }
    let host = section.host();
    let rtu = section.has("framing") && {
        let unknown = Problem::new(diag::CONNECTION, "unknown framing", "Use tcp (Modbus TCP, the default) or rtu (RTU frames over TCP).");
        section.one_of("framing", |text| [("tcp", false), ("rtu", true)].into_iter().find(|(name, _)| *name == text).map(|(_, rtu)| rtu), unknown, ("tcp", false))
    };
    if rtu {
        let hint = "Gateways have no common port for RTU over TCP. Read it in the gateway's settings and add, for example, `port: 4001`.";
        section.require("port", "framing", Problem::new(diag::TRANSPORT_FIELD, "RTU over TCP needs the gateway's `port`", hint));
    }
    let port = section.whole("port", (1, MAX_PORT), DEFAULT_PORT);
    if rtu {
        Link::RtuOverTcp { host, port }
    } else {
        Link::Tcp { host, port }
    }
}

#[must_use]
pub fn clash(settings: &Settings, other: &Settings, other_name: &str) -> Option<Clash> {
    let differs = |field: &'static str, line: &str, mine: String, theirs: String| {
        let message = format!("`{field}` is {mine} here and {theirs} in `{other_name}`, on the same {line}");
        let hint = format!("Every device on one line shares its settings. Write the same `{field}` in both; {mine} and {theirs} cannot both be right.");
        Some(Clash { field, problem: Problem::new(diag::LINE_SETTINGS, &message, &hint) })
    };
    let line = match (&settings.link, &other.link) {
        (Link::Serial(a), Link::Serial(b)) if a.path == b.path => {
            if a.baud != b.baud {
                return differs("baud", &a.path, a.baud.to_string(), b.baud.to_string());
            }
            if a.parity != b.parity {
                return differs("parity", &a.path, a.parity.name().to_string(), b.parity.name().to_string());
            }
            if a.stop_bits != b.stop_bits {
                return differs("stop_bits", &a.path, a.stop_bits.to_string(), b.stop_bits.to_string());
            }
            a.path.clone()
        }
        (Link::RtuOverTcp { host, port }, Link::RtuOverTcp { host: h, port: p }) if (host, port) == (h, p) => format!("{host}:{port}"),
        (Link::RtuOverTcp { host, port }, Link::Tcp { host: h, port: p }) if (host, port) == (h, p) => {
            return differs("framing", &format!("{host}:{port}"), "rtu".into(), "tcp".into());
        }
        (Link::Tcp { host, port }, Link::RtuOverTcp { host: h, port: p }) if (host, port) == (h, p) => {
            return differs("framing", &format!("{host}:{port}"), "tcp".into(), "rtu".into());
        }
        _ => return None,
    };
    (settings.unit == other.unit).then(|| {
        let message = format!("unit {} on {line} is already `{other_name}`", settings.unit);
        let hint = format!("Each device on a line has its own unit id. Write this device's `unit`, or use `{other_name}` in the addresses if it is the same device.");
        Clash { field: "unit", problem: Problem::new(diag::DUPLICATE_UNIT, &message, &hint) }
    })
}

pub fn read(section: &mut Section<'_>) -> Connection {
    let link = if section.has("serial") { Link::Serial(serial_line(section)) } else { network(section) };
    let first_unit = if matches!(link, Link::Tcp { .. }) { BROADCAST_UNIT } else { BROADCAST_UNIT + 1 };
    let unit = section.whole("unit", (first_unit, u8::MAX), DEFAULT_UNIT);
    let order_problem = Problem::new(diag::CONNECTION, "unknown byte order", &format!("Use {}.", ByteOrder::NAMES));
    let order = section.one_of("order", ByteOrder::parse, order_problem, (DEFAULT_ORDER.name(), DEFAULT_ORDER));
    let timeout = section.positive_duration("timeout", DEFAULT_TIMEOUT);
    let retries = section.whole("retries", (0, MAX_RETRIES), DEFAULT_RETRIES);
    let max_block = section.whole("max_block", (1, MAX_REGISTERS), DEFAULT_MAX_BLOCK);
    let max_gap = section.whole("max_gap", (0, MAX_REGISTERS), DEFAULT_MAX_GAP);
    section.optional_whole("concurrency", (1, MAX_CONCURRENCY));
    Connection { timeout, retries, settings: super::Settings::Modbus(Settings { link, unit, order, max_block, max_gap }) }
}
