#![no_main]

use std::time::Duration;

use iron_domain::source::Table;
use iron_drivers::modbus::client::{Client, Mbap};
use iron_drivers::modbus::pdu::Reply;
use iron_fuzz::device::{runtime, Device};
use iron_fuzz::Input;
use libfuzzer_sys::fuzz_target;

const TABLES: [Table; 4] = [Table::Coil, Table::Discrete, Table::Holding, Table::Input];

fuzz_target!(|data: &[u8]| {
    let mut input = Input::new(data);
    let unit = input.byte();
    let chunk = usize::from(input.byte()).max(1);
    let reads: Vec<(Table, u16, u16)> = (0..2).map(|_| (TABLES[usize::from(input.byte() % 4)], input.u16(), input.u16())).collect();
    let device = Device { replies: input.rest(), chunk };
    let mut client = Client::new(Mbap::new(device, unit, Duration::from_secs(1)), 0);
    runtime().block_on(async {
        for (table, start, count) in reads {
            match client.read(table, start, count).await {
                Ok(Reply::Registers(words)) => {
                    assert!(matches!(table, Table::Holding | Table::Input));
                    assert_eq!(words.len(), usize::from(count));
                }
                Ok(Reply::Bits(bits)) => {
                    assert!(matches!(table, Table::Coil | Table::Discrete));
                    assert_eq!(bits.len(), usize::from(count));
                }
                Ok(Reply::Exception(_)) => {}
                Err(_) => break,
            }
            let _ = client.take_unit_mismatch();
        }
    });
});
