use crate::decode::ByteOrder;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Table {
    Coil,
    Discrete,
    Holding,
    Input,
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
    let table = match table {
        "coil" => Table::Coil,
        "discrete" => Table::Discrete,
        "holding" => Table::Holding,
        "input" => Table::Input,
        other => return Err(SourceError::Syntax(format!("unknown table '{other}': expected coil, discrete, holding, or input"))),
    };
    let address = parse_address(table, address)?;
    let (mut bit, mut order) = (None, None);
    for pair in query.into_iter().flat_map(|q| q.split('&')) {
        let syntax = |m: &str| SourceError::Syntax(m.into());
        match pair.split_once('=') {
            Some(("bit", v)) if bit.is_none() => {
                let b = v.parse::<u8>().ok().filter(|b| *b <= 15 && v.bytes().all(|c| c.is_ascii_digit()));
                if !matches!(table, Table::Holding | Table::Input) {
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

fn parse_address(table: Table, text: &str) -> Result<u16, SourceError> {
    let bad = || SourceError::Syntax(format!("address '{text}' is not an integer in 0–65535"));
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    if let Some(hex) = text.strip_prefix("0x") {
        let valid = hex.bytes().all(|b| b.is_ascii_hexdigit());
        return u16::from_str_radix(hex, 16).ok().filter(|_| valid).ok_or_else(bad);
    }
    if let Some((_, suggested)) = from_datasheet(text).filter(|(t, _)| *t == table && matches!(t, Table::Holding | Table::Input)) {
        return Err(SourceError::DatasheetNotation { suggested });
    }
    if !digits(text) {
        return Err(bad());
    }
    let n: u32 = text.parse().map_err(|_| bad())?;
    u16::try_from(n).map_err(|_| bad())
}

#[must_use]
pub fn host_segment(host: &str) -> String {
    let bare = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(host);
    let body: String = bare
        .chars()
        .map(|c| c.to_ascii_lowercase())
        .map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' { c } else { '_' })
        .collect();
    if bare.parse::<std::net::IpAddr>().is_ok() {
        format!("ip_{body}")
    } else if body.starts_with(|c: char| c.is_ascii_digit() || c == '_') || body.is_empty() {
        format!("h_{body}")
    } else {
        body
    }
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
}
