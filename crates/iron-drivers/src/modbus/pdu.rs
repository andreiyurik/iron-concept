use iron_domain::source::Table;

pub const EXCEPTION_FLAG: u8 = 0x80;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Registers(Vec<u16>),
    Bits(Vec<bool>),
    Exception(u8),
}

#[must_use]
pub fn read_request(table: Table, start: u16, count: u16) -> [u8; 5] {
    let [s0, s1] = start.to_be_bytes();
    let [c0, c1] = count.to_be_bytes();
    [table.read_function(), s0, s1, c0, c1]
}

#[must_use]
pub fn read_answer_len(table: Table, count: u16) -> usize {
    2 + data_len(table, count)
}

fn data_len(table: Table, count: u16) -> usize {
    if table.is_register() {
        usize::from(count) * 2
    } else {
        usize::from(count).div_ceil(8)
    }
}

pub fn parse_reply(pdu: &[u8], table: Table, count: u16) -> Result<Reply, String> {
    let function = table.read_function();
    if pdu[0] == function | EXCEPTION_FLAG {
        return match pdu[1..] {
            [code] => Ok(Reply::Exception(code)),
            _ => Err(format!("exception response of {} bytes, expected 2", pdu.len())),
        };
    }
    if pdu[0] != function {
        return Err(format!("function code {} answered a request with function code {function}", pdu[0]));
    }
    let expected = data_len(table, count);
    let data = &pdu[2.min(pdu.len())..];
    if pdu.len() < 2 || usize::from(pdu[1]) != expected || data.len() != expected {
        let declared = pdu.get(1).map_or_else(|| "no byte count".to_string(), |n| format!("byte count {n}"));
        return Err(format!("response declares {declared} and carries {} data bytes, expected {expected} for {count} values", data.len()));
    }
    if !table.is_register() {
        Ok(Reply::Bits((0..usize::from(count)).map(|i| data[i / 8] >> (i % 8) & 1 == 1).collect()))
    } else {
        Ok(Reply::Registers(data.as_chunks::<2>().0.iter().map(|w| u16::from_be_bytes(*w)).collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_reply_decodes_the_specification_examples() {
        assert_eq!(parse_reply(&[3, 6, 0x02, 0x2B, 0, 0, 0, 0x64], Table::Holding, 3), Ok(Reply::Registers(vec![0x022B, 0, 0x64])));
        let coils = parse_reply(&[1, 3, 0xCD, 0x6B, 0x05], Table::Coil, 19).unwrap();
        let want: Vec<bool> = [1, 0, 1, 1, 0, 0, 1, 1, 1, 1, 0, 1, 0, 1, 1, 0, 1, 0, 1].iter().map(|b| *b == 1).collect();
        assert_eq!(coils, Reply::Bits(want));
        assert_eq!(parse_reply(&[0x84, 2], Table::Input, 1), Ok(Reply::Exception(2)));
    }

    #[test]
    fn req_drv_018_a_mismatched_reply_is_never_data() {
        assert!(parse_reply(&[4, 2, 0, 1], Table::Holding, 1).is_err());
        assert!(parse_reply(&[0x83, 2], Table::Input, 1).is_err());
        assert!(parse_reply(&[3, 2, 0, 1], Table::Holding, 2).is_err());
        assert!(parse_reply(&[3, 4, 0, 1], Table::Holding, 2).is_err());
        assert!(parse_reply(&[3, 4, 0, 1, 0, 2, 0, 3], Table::Holding, 2).is_err());
        assert!(parse_reply(&[1, 2, 0xFF, 0x01], Table::Coil, 8).is_err());
        assert!(parse_reply(&[0x83, 2, 0], Table::Holding, 1).is_err());
    }

    #[test]
    fn a_byte_count_mismatch_names_both_numbers() {
        let message = parse_reply(&[3, 4, 0, 1], Table::Holding, 2).unwrap_err();
        assert!(message.contains("byte count 4") && message.contains("2 data bytes") && message.contains("expected 4"), "{message}");
    }
}
