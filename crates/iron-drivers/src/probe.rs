use iron_domain::link::Link;
use iron_domain::probe::{Answer, Job, Scan, Scanner, Target};
use tokio::time::Instant;

use crate::modbus::bus::OnBus;
use crate::modbus::client::{Client, Line, Mbap, Medium, OpenError};
use crate::modbus::pdu::Reply;
use crate::modbus::port::{shared_bus, Port};
use crate::modbus::{Connector, Tcp};

pub async fn probe(target: &Target, job: Job) -> Scan {
    let port = match target.link.clone() {
        Link::Tcp { host, port } => return probe_tcp(target, job, &Tcp { host, port }).await,
        Link::RtuOverTcp { host, port } => Port::Gateway(Tcp { host, port }),
        Link::Serial(line) => Port::Serial(line),
    };
    match OnBus(shared_bus(port)).open(target.unit, target.timeout.to_duration()).await {
        Ok(unit) => scan(unit, target, job).await,
        Err(OpenError(reason)) => {
            let reason = reason.map_or_else(String::new, |why| format!(": {why}"));
            Scanner::new(job).unreached(format!("cannot open {}{reason}", target.link))
        }
    }
}

async fn probe_tcp(target: &Target, job: Job, tcp: &Tcp) -> Scan {
    let timeout = target.timeout.to_duration();
    let failure = match tokio::time::timeout(timeout, tcp.connect()).await {
        Ok(Ok(stream)) => return scan(Mbap::new(stream, target.unit, timeout), target, job).await,
        Ok(Err(e)) => e.to_string(),
        Err(_) => format!("no connection within {} ms", target.timeout.as_ms()),
    };
    Scanner::new(job).unreached(format!("cannot connect to {}: {failure}", target.link))
}

pub async fn scan<L: Line>(line: L, target: &Target, job: Job) -> Scan {
    let mut client = Client::new(line, 0);
    let mut scanner = Scanner::new(job);
    let spacing = target.spacing().to_duration();
    let mut previous: Option<Instant> = None;
    while let Some(request) = scanner.next_request() {
        if let Some(at) = previous {
            tokio::time::sleep_until(at + spacing).await;
        }
        previous = Some(Instant::now());
        let answer = match client.read(request.table, request.start, request.count).await {
            Ok(Reply::Registers(words)) => Answer::Registers(words),
            Ok(Reply::Bits(bits)) => Answer::Bits(bits),
            Ok(Reply::Exception(code)) => Answer::Exception(code),
            Err(e) => Answer::Failed(e.to_string()),
        };
        scanner.answer(request, answer);
    }
    scanner.finish()
}
