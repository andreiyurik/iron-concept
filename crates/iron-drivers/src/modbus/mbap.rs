pub const MBAP_LEN: usize = 7;
pub const MAX_PDU_LEN: usize = 253;

#[must_use]
pub fn wrap(transaction: u16, unit: u8, pdu: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(MBAP_LEN + pdu.len());
    frame.extend(transaction.to_be_bytes());
    frame.extend([0, 0]);
    frame.extend(u16::try_from(pdu.len() + 1).unwrap_or(u16::MAX).to_be_bytes());
    frame.push(unit);
    frame.extend(pdu);
    frame
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub transaction: u16,
    pub unit: u8,
    pub pdu: Vec<u8>,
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

#[cfg(test)]
mod tests {
    use iron_domain::source::Table;

    use super::*;
    use crate::modbus::pdu::read_request;

    fn wrapped(transaction: u16, unit: u8, table: Table, start: u16, count: u16) -> Vec<u8> {
        wrap(transaction, unit, &read_request(table, start, count))
    }

    #[test]
    fn read_request_is_the_mbap_and_pdu_of_the_specification() {
        assert_eq!(wrapped(0x0102, 0x11, Table::Holding, 0x006B, 3), [0x01, 0x02, 0, 0, 0, 6, 0x11, 0x03, 0x00, 0x6B, 0x00, 0x03]);
        assert_eq!(wrapped(7, 1, Table::Coil, 19, 19)[7], 0x01);
        assert_eq!(wrapped(7, 1, Table::Discrete, 196, 22)[7], 0x02);
        assert_eq!(wrapped(7, 1, Table::Input, 8, 1)[7], 0x04);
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
}
