use std::io;

use iron_domain::probe::{Answer, Job, Scan, Scanner, Target};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::time::Instant;

use crate::modbus::client::Client;
use crate::modbus::frame::Reply;

pub async fn connect(target: &Target) -> io::Result<TcpStream> {
    let address = (target.host.as_str(), target.port);
    match tokio::time::timeout(target.timeout.to_duration(), TcpStream::connect(address)).await {
        Ok(stream) => stream,
        Err(_) => Err(io::Error::new(io::ErrorKind::TimedOut, format!("no connection within {} ms", target.timeout.as_ms()))),
    }
}

pub async fn probe(target: &Target, job: Job) -> Scan {
    match connect(target).await {
        Ok(stream) => scan(stream, target, job).await,
        Err(e) => Scanner::new(job).unreached(format!("cannot connect to {}:{}: {e}", target.host, target.port)),
    }
}

pub async fn scan<S: AsyncRead + AsyncWrite + Unpin>(stream: S, target: &Target, job: Job) -> Scan {
    let mut client = Client::new(stream, target.unit, target.timeout.to_duration(), 0);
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
