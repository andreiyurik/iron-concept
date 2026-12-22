use iron_config::protocol::s7::{Area, Item, Size};
use iron_config::protocol::Address;
use iron_domain::command::Execution;
use iron_domain::{TagType, Value};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::oneshot;
use tokio::time::Instant;

use super::client::Client;
use super::frame::{Range, Reply};
use super::refusal::{of_item, of_job};
use super::value::{decode, encode};
use crate::driver::{Executing, Target, WriteHandle};
use crate::writes::{NotWritten, Refusable, Requests};

#[derive(Debug, Clone, Copy)]
struct Destination {
    item: Item,
    ty: TagType,
}

#[derive(Debug)]
pub struct WriteRequest {
    to: Destination,
    bytes: Vec<u8>,
    answer: oneshot::Sender<Execution>,
}

impl Refusable for WriteRequest {
    fn refuse(self, why: NotWritten) {
        let _ = self.answer.send(why.into());
    }
}

pub(super) struct S7Writes(pub Requests<WriteRequest>);

impl WriteHandle for S7Writes {
    fn target(&self, address: &Address, ty: TagType) -> Result<Box<dyn Target>, String> {
        let item = address.s7().ok_or("not an s7:// target")?.item;
        if item.area == Area::Input {
            return Err(format!("{item} is an input and cannot be written"));
        }
        if !item.size.types().contains(&ty) {
            return Err(format!("{item} does not hold a {}", ty.name()));
        }
        Ok(Box::new(S7Target { requests: self.0.clone(), to: Destination { item, ty } }))
    }
}

struct S7Target {
    requests: Requests<WriteRequest>,
    to: Destination,
}

impl Target for S7Target {
    fn write(&self, value: Value, until: Instant) -> Executing<'_> {
        Box::pin(async move {
            let Some(bytes) = encode(self.to.item.size, self.to.ty, value) else { return Execution::Unencodable };
            let (answer, answered) = oneshot::channel();
            if let Err(why) = self.requests.send(WriteRequest { to: self.to, bytes, answer }, until) {
                return why.into();
            }
            answered.await.unwrap_or(Execution::Unknown)
        })
    }
}

pub(super) async fn serve_write<S: AsyncRead + AsyncWrite + Unpin>(client: &mut Client<S>, request: WriteRequest) -> bool {
    let WriteRequest { to, bytes, answer } = request;
    let (execution, usable) = match client.write(&to.item, &bytes).await {
        Ok(Reply::Done(Ok(()))) => read_back(client, to, &bytes).await,
        Ok(refused) => {
            let refusal = match refused {
                Reply::Refused { class, code } => of_job(class, code),
                Reply::Done(done) => done.err().and_then(of_item),
            };
            (refusal.map_or(Execution::Unknown, |r| Execution::Refused(r.status)), true)
        }
        Err(_) => (Execution::Unknown, false),
    };
    let _ = answer.send(execution);
    usable
}

async fn read_back<S: AsyncRead + AsyncWrite + Unpin>(client: &mut Client<S>, to: Destination, written: &[u8]) -> (Execution, bool) {
    let Destination { item, ty } = to;
    let range = Range { area: item.area, start: item.byte, len: item.size.bytes() };
    let Ok(reply) = client.read(&[range]).await else { return (Execution::ReadBackFailed, false) };
    let Reply::Done(items) = reply else { return (Execution::ReadBackFailed, true) };
    let Some(Ok(bytes)) = items.first() else { return (Execution::ReadBackFailed, true) };
    let matches = match item.size {
        Size::Bit(bit) => [bytes[0] >> bit & 1] == written,
        _ => bytes == written,
    };
    (decode(item.size, ty, bytes).map_or(Execution::ReadBackFailed, |observed| Execution::ReadBack { observed, matches }), true)
}
