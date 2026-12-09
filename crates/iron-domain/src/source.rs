use crate::decode::ByteOrder;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Table {
    Coil,
    Discrete,
    Holding,
    Input,
}

impl Table {
    pub const ALL: [Table; 4] = [Table::Coil, Table::Discrete, Table::Holding, Table::Input];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Table::Coil => "coil",
            Table::Discrete => "discrete",
            Table::Holding => "holding",
            Table::Input => "input",
        }
    }

    #[must_use]
    pub fn parse(name: &str) -> Option<Table> {
        Table::ALL.into_iter().find(|t| t.name() == name)
    }

    #[must_use]
    pub fn is_register(self) -> bool {
        matches!(self, Table::Holding | Table::Input)
    }

    #[must_use]
    pub fn read_function(self) -> u8 {
        match self {
            Table::Coil => 1,
            Table::Discrete => 2,
            Table::Holding => 3,
            Table::Input => 4,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModbusSource {
    pub host: String,
    pub table: Table,
    pub address: u16,
    pub bit: Option<u8>,
    pub order: Option<ByteOrder>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceError {
    Scheme,
    Syntax(String),
    DatasheetNotation { suggested: u16 },
}

pub fn parse_modbus(uri: &str) -> Result<ModbusSource, SourceError> {
    let rest = uri.strip_prefix("modbus://").ok_or(SourceError::Scheme)?;
    let (path, query) = match rest.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (rest, None),
    };
    let parts: Vec<&str> = path.split('/').collect();
    let [host, table, address] = parts[..] else {
        return Err(SourceError::Syntax("expected modbus://<host>/<table>/<address>".into()));
    };
    if host.is_empty() {
        return Err(SourceError::Syntax("missing host".into()));
    }
    let table = Table::parse(table)
        .ok_or_else(|| SourceError::Syntax(format!("unknown table '{table}': expected coil, discrete, holding, or input")))?;
    let address = parse_address(table, address)?;
    let (mut bit, mut order) = (None, None);
    for pair in query.into_iter().flat_map(|q| q.split('&')) {
        let syntax = |m: &str| SourceError::Syntax(m.into());
        match pair.split_once('=') {
            Some(("bit", v)) if bit.is_none() => {
                let b = v.parse::<u8>().ok().filter(|b| *b <= 15 && v.bytes().all(|c| c.is_ascii_digit()));
                if !table.is_register() {
                    return Err(syntax("bit applies to holding or input registers"));
                }
                bit = Some(b.ok_or_else(|| syntax("bit must be 0–15"))?);
            }
            Some(("order", v)) if order.is_none() => {
                order = Some(ByteOrder::parse(v).ok_or_else(|| SourceError::Syntax(format!("order must be {}", ByteOrder::NAMES)))?);
            }
            _ => return Err(SourceError::Syntax(format!("unknown or repeated parameter '{pair}'"))),
        }
    }
    Ok(ModbusSource { host: host.to_string(), table, address, bit, order })
}

pub fn parse_address(table: Table, text: &str) -> Result<u16, SourceError> {
    let bad = || SourceError::Syntax(format!("address '{text}' is not an integer in 0–65535"));
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    if let Some(hex) = text.strip_prefix("0x") {
        let valid = hex.bytes().all(|b| b.is_ascii_hexdigit());
        return u16::from_str_radix(hex, 16).ok().filter(|_| valid).ok_or_else(bad);
    }
    if let Some((_, suggested)) = from_datasheet(text).filter(|(t, _)| *t == table && t.is_register()) {
        return Err(SourceError::DatasheetNotation { suggested });
    }
    if !digits(text) {
        return Err(bad());
    }
    let n: u32 = text.parse().map_err(|_| bad())?;
    u16::try_from(n).map_err(|_| bad())
}

#[must_use]
pub fn with_order(uri: &str, order: ByteOrder) -> String {
    let (path, query) = uri.split_once('?').unwrap_or((uri, ""));
    let kept = query.split('&').filter(|p| !p.is_empty() && !p.starts_with("order="));
    let params: Vec<String> = kept.map(str::to_string).chain([format!("order={}", order.name())]).collect();
    format!("{path}?{}", params.join("&"))
}

#[must_use]
pub fn from_datasheet(text: &str) -> Option<(Table, u16)> {
    if !text.is_ascii() {
        return None;
    }
    let (digit, number) = match text.split_once(['x', 'X']) {
        Some(("0", _)) => return None,
        Some(split) => split,
        None if matches!(text.len(), 5 | 6) => text.split_at(1),
        None => return None,
    };
    let table = match digit {
        "0" => Table::Coil,
        "1" => Table::Discrete,
        "3" => Table::Input,
        "4" => Table::Holding,
        _ => return None,
    };
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let address = number.parse::<u32>().ok()?.checked_sub(1)?;
    Some((table, u16::try_from(address).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn req_drv_009_datasheet_notation() {
        assert_eq!(from_datasheet("40001"), Some((Table::Holding, 0)));
        assert_eq!(from_datasheet("465536"), Some((Table::Holding, 65535)));
        assert_eq!(from_datasheet("4x0003"), Some((Table::Holding, 2)));
        assert_eq!(from_datasheet("00017"), Some((Table::Coil, 16)));
        for text in ["40000", "0x0010", "é1234", "°0001", "4x", "1234", "50001"] {
            assert_eq!(from_datasheet(text), None, "{text}");
        }
    }

    #[test]
    fn req_fld_005_an_order_replaces_the_one_a_source_carries_and_keeps_the_rest() {
        assert_eq!(with_order("modbus://n/holding/0x000A", ByteOrder::Cdab), "modbus://n/holding/0x000A?order=CDAB");
        assert_eq!(with_order("modbus://n/holding/4?order=ABCD", ByteOrder::Dcba), "modbus://n/holding/4?order=DCBA");
        let uri = with_order("modbus://n/input/4?bit=3&order=ABCD", ByteOrder::Badc);
        assert_eq!(uri, "modbus://n/input/4?bit=3&order=BADC");
        assert_eq!(parse_modbus(&uri).map(|s| s.order), Ok(Some(ByteOrder::Badc)));
    }

    #[test]
    fn a_table_name_round_trips() {
        for table in Table::ALL {
            assert_eq!(Table::parse(table.name()), Some(table));
        }
        assert_eq!(Table::parse("holdings"), None);
    }
}
