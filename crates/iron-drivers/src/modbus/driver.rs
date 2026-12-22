use iron_config::model::Connection as Declared;
use iron_config::protocol::modbus::Settings;
use iron_config::protocol::Address;
use iron_domain::command::Execution;
use iron_domain::decode::{decode, encode, ByteOrder};
use iron_domain::path::Alias;
use iron_domain::poll::Limits;
use iron_domain::source::Table;
use iron_domain::{TagType, Value};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::frame::Reply;
use super::{spawn_writable, write_channel, ConnectionConfig, Connector, PointConfig, WriteData, WriteOutcome, Writer, Writes};
use crate::backoff::Backoff;
use crate::driver::{refusal, Connection, Driver, Event, Executing, Point, Target, WriteHandle};

pub struct ModbusDriver<C> {
    config: ConnectionConfig,
    points: Vec<Point>,
    connector: C,
    writer: Writer,
    writes: Writes,
}

impl<C: Connector + Clone> ModbusDriver<C> {
    #[must_use]
    pub fn new(alias: &Alias, connection: &Declared, settings: &Settings, points: &[Point], connector: C) -> ModbusDriver<C> {
        let config = ConnectionConfig {
            alias: alias.clone(),
            unit: settings.unit,
            order: settings.order,
            timeout: connection.timeout.to_duration(),
            retries: connection.retries,
            limits: Limits { max_block: settings.max_block, max_gap: settings.max_gap },
        };
        let (writer, writes) = write_channel();
        ModbusDriver { config, points: points.to_vec(), connector, writer, writes }
    }
}

fn point(p: &Point) -> Result<PointConfig, String> {
    let m = p.address.modbus().ok_or_else(|| format!("{:?} is not a modbus:// address", p.address))?;
    Ok(PointConfig { table: m.table, address: m.address, bit: m.bit, ty: p.ty, order: m.order, scan_rate: p.scan_rate })
}

impl<C: Connector + Clone> Driver for ModbusDriver<C> {
    fn start(&self, events: mpsc::Sender<Event>) -> Result<Connection, String> {
        let points = self.points.iter().map(point).collect::<Result<Vec<_>, _>>()?;
        let backoff = Backoff::for_connection(&self.config.alias);
        spawn_writable(self.config.clone(), points, self.connector.clone(), events, backoff, self.writes.clone()).map_err(refusal)
    }

    fn write_handle(&self) -> Box<dyn WriteHandle> {
        Box::new(ModbusWrites { writer: self.writer.clone(), order: self.config.order })
    }
}

struct ModbusWrites {
    writer: Writer,
    order: ByteOrder,
}

impl WriteHandle for ModbusWrites {
    fn target(&self, address: &Address, ty: TagType) -> Result<Box<dyn Target>, String> {
        let m = address.modbus().ok_or("not a modbus:// target")?;
        let encoding = match m.table {
            Table::Coil => Encoding::Coil,
            Table::Holding => Encoding::Registers { ty, order: m.order.unwrap_or(self.order) },
            Table::Discrete | Table::Input => return Err("a discrete input or input register cannot be written".to_string()),
        };
        Ok(Box::new(ModbusTarget { writer: self.writer.clone(), address: m.address, encoding }))
    }
}

enum Encoding {
    Coil,
    Registers { ty: TagType, order: ByteOrder },
}

struct ModbusTarget {
    writer: Writer,
    address: u16,
    encoding: Encoding,
}

impl Target for ModbusTarget {
    fn write(&self, value: Value, until: Instant) -> Executing<'_> {
        Box::pin(self.execute(value, until))
    }
}

impl ModbusTarget {
    async fn execute(&self, value: Value, until: Instant) -> Execution {
        let data = match (&self.encoding, value) {
            (Encoding::Coil, Value::Bool(on)) => WriteData::Coil(on),
            (Encoding::Registers { ty, order }, v) => match encode(*ty, *order, v) {
                Ok(words) => WriteData::Registers(words),
                Err(_) => return Execution::Unencodable,
            },
            (Encoding::Coil, Value::Number(_)) => return Execution::Unencodable,
        };
        match self.writer.write(self.address, data.clone(), until).await {
            WriteOutcome::ReadBack(reply) => self.observed(&data, &reply),
            WriteOutcome::ReadBackFailed => Execution::ReadBackFailed,
            WriteOutcome::Exception(code) => Execution::Exception(code),
            WriteOutcome::NotWritten(why) => why.into(),
            WriteOutcome::Unknown => Execution::Unknown,
        }
    }

    fn observed(&self, written: &WriteData, reply: &Reply) -> Execution {
        match (written, reply, &self.encoding) {
            (WriteData::Coil(on), Reply::Bits(bits), _) => bits
                .first()
                .map_or(Execution::ReadBackFailed, |got| Execution::ReadBack { observed: Value::Bool(*got), matches: on == got }),
            (WriteData::Registers(sent), Reply::Registers(words), Encoding::Registers { ty, order }) => decode(*ty, *order, words, None)
                .map_or(Execution::ReadBackFailed, |observed| Execution::ReadBack { observed, matches: words == sent }),
            _ => Execution::ReadBackFailed,
        }
    }
}
