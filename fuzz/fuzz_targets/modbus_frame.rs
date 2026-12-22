#![no_main]

use iron_domain::source::Table;
use iron_drivers::modbus::mbap::{take_frame, Frame, MAX_PDU_LEN};
use iron_drivers::modbus::pdu::{parse_reply, Reply};
use iron_fuzz::Input;
use libfuzzer_sys::fuzz_target;

const TABLES: [Table; 4] = [Table::Coil, Table::Discrete, Table::Holding, Table::Input];

fn drain(buffer: &mut Vec<u8>, frames: &mut Vec<Frame>) -> Result<(), String> {
    while let Some(frame) = take_frame(buffer)? {
        frames.push(frame);
    }
    Ok(())
}

fuzz_target!(|data: &[u8]| {
    let mut input = Input::new(data);
    let table = TABLES[usize::from(input.byte() % 4)];
    let count = input.u16();
    let chunk = usize::from(input.byte()).max(1);
    let stream = input.rest();

    let mut whole = stream.to_vec();
    let mut at_once = Vec::new();
    let once = drain(&mut whole, &mut at_once);

    let mut buffer = Vec::new();
    let mut chunked = Vec::new();
    let mut reassembled = Ok(());
    for piece in stream.chunks(chunk) {
        buffer.extend_from_slice(piece);
        reassembled = drain(&mut buffer, &mut chunked);
        if reassembled.is_err() {
            break;
        }
    }
    assert_eq!(chunked, at_once, "frames depend on how the stream was split");
    assert_eq!(reassembled.is_err(), once.is_err(), "the verdict depends on how the stream was split");
    if once.is_ok() {
        assert_eq!(buffer, whole, "the remainder depends on how the stream was split");
    }

    for frame in &at_once {
        assert!((1..=MAX_PDU_LEN).contains(&frame.pdu.len()), "a PDU of {} bytes", frame.pdu.len());
        match parse_reply(&frame.pdu, table, count) {
            Ok(Reply::Registers(words)) => {
                assert!(matches!(table, Table::Holding | Table::Input));
                assert_eq!(words.len(), usize::from(count));
            }
            Ok(Reply::Bits(bits)) => {
                assert!(matches!(table, Table::Coil | Table::Discrete));
                assert_eq!(bits.len(), usize::from(count));
            }
            Ok(Reply::Exception(_)) | Err(_) => {}
        }
    }
});
