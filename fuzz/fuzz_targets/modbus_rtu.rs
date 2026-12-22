#![no_main]

use iron_domain::source::Table;
use iron_drivers::modbus::ledger::Request;
use iron_drivers::modbus::pdu::{parse_reply, read_answer_len, read_request};
use iron_drivers::modbus::rtu::{crc, find_answer, wrap};
use iron_fuzz::Input;
use libfuzzer_sys::fuzz_target;

const TABLES: [Table; 4] = [Table::Coil, Table::Discrete, Table::Holding, Table::Input];
const LONGEST_KEPT: usize = 768;

fuzz_target!(|data: &[u8]| {
    let mut input = Input::new(data);
    let unit = input.byte();
    let table = TABLES[usize::from(input.byte() % 4)];
    let count = input.u16();
    let received = input.rest();
    let received = &received[..received.len().min(LONGEST_KEPT)];
    let function = table.read_function();
    let len = read_answer_len(table, count);
    let request = Request { pdu: read_request(table, 0, count).to_vec(), answer_len: len };
    let Some((at, answer)) = find_answer(received, unit, &request) else { return };
    assert!(answer.len() == len && answer[0] == function || answer.len() == 2 && answer[0] == function | 0x80);
    let frame = wrap(unit, &answer);
    assert_eq!(crc(&frame), 0);
    assert!(received[at..].starts_with(&frame), "an answer that did not arrive");
    assert!(parse_reply(&answer, table, count).is_ok(), "an accepted answer that does not fit the request");
});
