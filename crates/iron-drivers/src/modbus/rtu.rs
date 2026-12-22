use std::time::Duration;

use super::ledger::{Request, EXCEPTION_LEN};
use super::pdu::EXCEPTION_FLAG;

pub const MAX_FRAME_LEN: usize = 256;
const CRC_LEN: usize = 2;
const BITS_PER_CHARACTER: u32 = 11;
const SHORTEST_SILENCE: Duration = Duration::from_micros(1750);

#[must_use]
pub fn crc(bytes: &[u8]) -> u16 {
    bytes
        .iter()
        .fold(0xFFFF, |crc, byte| (0..8).fold(crc ^ u16::from(*byte), |crc, _| if crc & 1 == 1 { crc >> 1 ^ 0xA001 } else { crc >> 1 }))
}

#[must_use]
pub fn wrap(unit: u8, pdu: &[u8]) -> Vec<u8> {
    let mut frame = vec![unit];
    frame.extend(pdu);
    frame.extend(crc(&frame).to_le_bytes());
    frame
}

#[must_use]
pub fn is_whole_frame(bytes: &[u8]) -> bool {
    bytes.len() > CRC_LEN && crc(bytes) == 0
}

#[must_use]
pub fn find_answer(received: &[u8], unit: u8, request: &Request) -> Option<(usize, Vec<u8>)> {
    (0..received.len()).find_map(|at| {
        let rest = &received[at..];
        let [from, code, ..] = *rest else { return None };
        if from != unit {
            return None;
        }
        let len = if code & EXCEPTION_FLAG == 0 { request.answer_len } else { EXCEPTION_LEN };
        let frame = rest.get(..1 + len + CRC_LEN)?;
        let answer = &frame[1..=len];
        (is_whole_frame(frame) && request.could_be_answered_by(answer)).then(|| (at, answer.to_vec()))
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    character: Duration,
    pub silence: Duration,
}

impl Pace {
    #[must_use]
    pub fn of_baud(baud: u32) -> Pace {
        let character = Duration::from_secs(1) * BITS_PER_CHARACTER / baud.max(1);
        Pace { character, silence: (character * 7 / 2).max(SHORTEST_SILENCE) }
    }

    #[must_use]
    pub fn set_by_the_gateway() -> Pace {
        Pace { character: Duration::ZERO, silence: SHORTEST_SILENCE }
    }

    #[must_use]
    pub fn on_the_wire(&self, request: &[u8], answer_len: usize) -> Duration {
        let characters = request.len() + 1 + answer_len + CRC_LEN;
        self.character * u32::try_from(characters).unwrap_or(u32::MAX)
    }
}
