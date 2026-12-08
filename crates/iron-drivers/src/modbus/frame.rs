use iron_domain::source::Table;

pub const MBAP_LEN: usize = 7;
pub const MAX_PDU_LEN: usize = 253;
pub const EXCEPTION_FLAG: u8 = 0x80;

#[must_use]
pub fn function_code(table: Table) -> u8 {
    match table {
        Table::Coil => 0x01,
        Table::Discrete => 0x02,
        Table::Holding => 0x03,
        Table::Input => 0x04,
    }
}

#[must_use]
pub fn read_request(transaction: u16, unit: u8, table: Table, start: u16, count: u16) -> [u8; 12] {
    let [t0, t1] = transaction.to_be_bytes();
    let [s0, s1] = start.to_be_bytes();
    let [c0, c1] = count.to_be_bytes();
    [t0, t1, 0, 0, 0, 6, unit, function_code(table), s0, s1, c0, c1]
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub transaction: u16,
    pub unit: u8,
    pub pdu: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Registers(Vec<u16>),
    Bits(Vec<bool>),
    Exception(u8),
}

pub fn take_frame(buffer: &mut Vec<u8>) -> Result<Option<Frame>, String> {
    if buffer.len() < MBAP_LEN {
        return Ok(None);
    }
    let protocol = u16::from_be_bytes([buffer[2], buffer[3]]);
    if protocol != 0 {
        return Err(format!("protocol identifier {protocol}, expected 0"));
    }
    let length = usize::from(u16::from_be_bytes([buffer[4], buffer[5]]));
    if !(2..=MAX_PDU_LEN + 1).contains(&length) {
        return Err(format!("MBAP length {length} outside 2–{}", MAX_PDU_LEN + 1));
    }
    if buffer.len() < 6 + length {
        return Ok(None);
    }
    let frame: Vec<u8> = buffer.drain(..6 + length).collect();
    Ok(Some(Frame { transaction: u16::from_be_bytes([frame[0], frame[1]]), unit: frame[6], pdu: frame[MBAP_LEN..].to_vec() }))
}

pub fn parse_reply(frame: &Frame, table: Table, count: u16) -> Result<Reply, String> {
    let function = function_code(table);
    let pdu = &frame.pdu;
    if pdu[0] == function | EXCEPTION_FLAG {
        return match pdu[1..] {
            [code] => Ok(Reply::Exception(code)),
            _ => Err(format!("exception response of {} bytes, expected 2", pdu.len())),
        };
    }
    if pdu[0] != function {
        return Err(format!("function code {} answered a request with function code {function}", pdu[0]));
    }
    let bits = matches!(table, Table::Coil | Table::Discrete);
    let expected = if bits { usize::from(count).div_ceil(8) } else { usize::from(count) * 2 };
    let data = &pdu[2.min(pdu.len())..];
    if pdu.len() < 2 || usize::from(pdu[1]) != expected || data.len() != expected {
        let declared = pdu.get(1).map_or_else(|| "no byte count".to_string(), |n| format!("byte count {n}"));
        return Err(format!("response declares {declared} and carries {} data bytes, expected {expected} for {count} values", data.len()));
    }
    if bits {
        Ok(Reply::Bits((0..usize::from(count)).map(|i| data[i / 8] >> (i % 8) & 1 == 1).collect()))
    } else {
        Ok(Reply::Registers(data.chunks_exact(2).map(|w| u16::from_be_bytes([w[0], w[1]])).collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(pdu: &[u8]) -> Frame {
        Frame { transaction: 1, unit: 1, pdu: pdu.to_vec() }
    }

    #[test]
    fn read_request_is_the_mbap_and_pdu_of_the_specification() {
        assert_eq!(read_request(0x0102, 0x11, Table::Holding, 0x006B, 3), [0x01, 0x02, 0, 0, 0, 6, 0x11, 0x03, 0x00, 0x6B, 0x00, 0x03]);
        assert_eq!(read_request(7, 1, Table::Coil, 19, 19)[7], 0x01);
        assert_eq!(read_request(7, 1, Table::Discrete, 196, 22)[7], 0x02);
        assert_eq!(read_request(7, 1, Table::Input, 8, 1)[7], 0x04);
    }

    #[test]
    fn take_frame_waits_for_a_whole_frame_and_leaves_the_rest() {
        let mut buffer = vec![0, 9, 0, 0, 0, 5, 1, 3, 2, 0x12];
        assert_eq!(take_frame(&mut buffer), Ok(None));
        buffer.extend([0x34, 0, 10]);
        let got = take_frame(&mut buffer).unwrap().unwrap();
        assert_eq!(got, Frame { transaction: 9, unit: 1, pdu: vec![3, 2, 0x12, 0x34] });
        assert_eq!(buffer, vec![0, 10]);
    }

    #[test]
    fn take_frame_rejects_a_foreign_protocol_or_impossible_length() {
        assert!(take_frame(&mut vec![0, 1, 0, 1, 0, 3, 1, 3, 0]).is_err());
        assert!(take_frame(&mut vec![0, 1, 0, 0, 0, 1, 1]).is_err());
        assert!(take_frame(&mut vec![0, 1, 0, 0, 1, 0, 1]).is_err());
    }

    #[test]
    fn parse_reply_decodes_the_specification_examples() {
        assert_eq!(parse_reply(&frame(&[3, 6, 0x02, 0x2B, 0, 0, 0, 0x64]), Table::Holding, 3), Ok(Reply::Registers(vec![0x022B, 0, 0x64])));
        let coils = parse_reply(&frame(&[1, 3, 0xCD, 0x6B, 0x05]), Table::Coil, 19).unwrap();
        let want: Vec<bool> = [1, 0, 1, 1, 0, 0, 1, 1, 1, 1, 0, 1, 0, 1, 1, 0, 1, 0, 1].iter().map(|b| *b == 1).collect();
        assert_eq!(coils, Reply::Bits(want));
        assert_eq!(parse_reply(&frame(&[0x84, 2]), Table::Input, 1), Ok(Reply::Exception(2)));
    }

    #[test]
    fn req_drv_018_a_mismatched_reply_is_never_data() {
        assert!(parse_reply(&frame(&[4, 2, 0, 1]), Table::Holding, 1).is_err());
        assert!(parse_reply(&frame(&[0x83, 2]), Table::Input, 1).is_err());
        assert!(parse_reply(&frame(&[3, 2, 0, 1]), Table::Holding, 2).is_err());
        assert!(parse_reply(&frame(&[3, 4, 0, 1]), Table::Holding, 2).is_err());
        assert!(parse_reply(&frame(&[3, 4, 0, 1, 0, 2, 0, 3]), Table::Holding, 2).is_err());
        assert!(parse_reply(&frame(&[1, 2, 0xFF, 0x01]), Table::Coil, 8).is_err());
        assert!(parse_reply(&frame(&[0x83, 2, 0]), Table::Holding, 1).is_err());
    }

    #[test]
    fn a_byte_count_mismatch_names_both_numbers() {
        let message = parse_reply(&frame(&[3, 4, 0, 1]), Table::Holding, 2).unwrap_err();
        assert!(message.contains("byte count 4") && message.contains("2 data bytes") && message.contains("expected 4"), "{message}");
    }
}
