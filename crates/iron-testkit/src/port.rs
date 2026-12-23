use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicU16, Ordering};

const BELOW_WHAT_THE_SYSTEM_HANDS_OUT: u16 = 20_000;
const PORTS_PER_PROCESS: u16 = 100;

#[must_use]
pub fn free_port() -> u16 {
    static TAKEN: AtomicU16 = AtomicU16::new(0);
    let of_this_process = BELOW_WHAT_THE_SYSTEM_HANDS_OUT + PORTS_PER_PROCESS * u16::try_from(std::process::id() % 100).unwrap();
    let mut ports = (0..PORTS_PER_PROCESS).map(|_| of_this_process + TAKEN.fetch_add(1, Ordering::SeqCst) % PORTS_PER_PROCESS);
    ports.find(|port| std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, *port)).is_ok()).expect("a free port")
}
