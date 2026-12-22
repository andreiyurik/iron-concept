#![no_main]

use std::time::Duration;

use iron_config::protocol::s7::Area;
use iron_drivers::s7::client::Client;
use iron_drivers::s7::frame::{Range, Reply};
use iron_fuzz::device::{runtime, Device};
use iron_fuzz::Input;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let mut input = Input::new(data);
    let chunk = usize::from(input.byte()).max(1);
    let ranges: Vec<Range> =
        (0..=input.byte() % 4).map(|_| Range { area: Area::Marker, start: input.u16(), len: u16::from(input.byte()) + 1 }).collect();
    let device = Device { replies: input.rest(), chunk };
    runtime().block_on(async {
        let Ok(mut client) = Client::open(device, (0, 1), Duration::from_secs(1), 0).await else { return };
        while let Ok(reply) = client.read(&ranges).await {
            let Reply::Done(items) = reply else { continue };
            assert_eq!(items.len(), ranges.len());
            for (item, range) in items.iter().zip(&ranges) {
                assert!(item.as_ref().map_or(true, |bytes| bytes.len() == usize::from(range.len)));
            }
        }
    });
});
