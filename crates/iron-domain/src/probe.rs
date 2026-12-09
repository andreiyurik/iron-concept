use std::collections::{BTreeMap, VecDeque};

use crate::decode::{decode, ByteOrder};
use crate::source::{parse_address, SourceError, Table};
use crate::time::Millis;
use crate::{TagType, Value};

pub const MAX_SPAN: u32 = 256;
pub const MAX_REQUESTS: usize = 64;
pub const MIN_INTERVAL: Millis = Millis::from_ms(100);
pub const REGISTER_BLOCK: u16 = 16;
pub const BIT_BLOCK: u16 = 64;
pub const DEFAULT_RANGE: Range = Range { table: Table::Holding, first: 0, last: 15 };
pub const READ_FUNCTIONS: [u8; 4] = [1, 2, 3, 4];
pub const MATCH_SHARE: f64 = 0.01;
pub const MATCH_FLOOR: f64 = 0.01;
pub const ILLEGAL_FUNCTION: u8 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub host: String,
    pub port: u16,
    pub unit: u8,
    pub interval: Millis,
    pub timeout: Millis,
}

impl Target {
    #[must_use]
    pub fn spacing(&self) -> Millis {
        self.interval.max(MIN_INTERVAL)
    }

    #[must_use]
    pub fn notice(&self) -> String {
        format!(
            "reading from a live device at {}:{}, unit {}: read function codes 1–4 only, at most {MAX_REQUESTS} requests, {} ms apart, \
             at most {MAX_SPAN} addresses per range",
            self.host,
            self.port,
            self.unit,
            self.spacing().as_ms()
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub table: Table,
    pub first: u16,
    pub last: u16,
}

impl Range {
    pub fn parse(table: Table, text: &str) -> Result<Range, String> {
        let (a, b) = text.split_once('-').unwrap_or((text, text));
        let first = address(table, a.trim())?;
        let last = address(table, b.trim())?;
        if last < first {
            return Err(format!("{text}: the range ends before it starts; write FIRST-LAST, such as 0-15"));
        }
        let range = Range { table, first, last };
        if range.span() > MAX_SPAN {
            return Err(format!(
                "{text}: {} addresses; a probe reads at most {MAX_SPAN} in one range — narrow it, or probe the rest in another run",
                range.span()
            ));
        }
        Ok(range)
    }

    #[must_use]
    pub fn span(&self) -> u32 {
        u32::from(self.last) - u32::from(self.first) + 1
    }
}

pub fn address(table: Table, text: &str) -> Result<u16, String> {
    parse_address(table, text).map_err(|e| match e {
        SourceError::DatasheetNotation { suggested } => {
            format!("'{text}' looks like datasheet notation; the protocol address is most likely {suggested} — write that")
        }
        SourceError::Syntax(_) | SourceError::Scheme => {
            format!("'{text}' is not an address in 0–65535 (decimal, or hexadecimal such as 0x10)")
        }
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    pub table: Table,
    pub start: u16,
    pub count: u16,
}

impl Request {
    fn addresses(&self) -> impl Iterator<Item = u16> {
        let start = self.start;
        (0..self.count).map_while(move |i| start.checked_add(i))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Registers(Vec<u16>),
    Bits(Vec<bool>),
    Exception(u8),
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cell {
    Register(u16),
    Bit(bool),
    Exception(u8),
    NotScanned,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Job {
    pub ranges: Vec<Range>,
    pub at: Option<Request>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RangeScan {
    pub range: Range,
    pub cells: Vec<(u16, Cell)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Scan {
    pub at: Option<(Request, Answer)>,
    pub ranges: Vec<RangeScan>,
    pub requests: Vec<Request>,
    pub capped: bool,
    pub stopped: Option<String>,
}

pub struct Scanner {
    job: Job,
    queue: VecDeque<Request>,
    cells: BTreeMap<(Table, u16), Cell>,
    sent: Vec<Request>,
    awaiting_at: bool,
    at: Option<(Request, Answer)>,
    capped: bool,
    stopped: Option<String>,
}

fn blocks(range: &Range) -> impl Iterator<Item = Request> + '_ {
    let size = u32::from(if range.table.is_register() { REGISTER_BLOCK } else { BIT_BLOCK });
    let (first, last) = (u32::from(range.first), u32::from(range.last));
    (first..=last).step_by(size as usize).filter_map(move |start| {
        let count = (last - start + 1).min(size);
        Some(Request { table: range.table, start: u16::try_from(start).ok()?, count: u16::try_from(count).ok()? })
    })
}

impl Scanner {
    #[must_use]
    pub fn new(job: Job) -> Scanner {
        let mut queue: VecDeque<Request> = job.at.into_iter().collect();
        for range in &job.ranges {
            queue.extend(blocks(range));
        }
        let awaiting_at = job.at.is_some();
        Scanner { job, queue, cells: BTreeMap::new(), sent: Vec::new(), awaiting_at, at: None, capped: false, stopped: None }
    }

    pub fn next_request(&mut self) -> Option<Request> {
        if self.stopped.is_some() {
            return None;
        }
        let request = *self.queue.front()?;
        if self.sent.len() >= MAX_REQUESTS {
            self.capped = true;
            return None;
        }
        self.queue.pop_front();
        self.sent.push(request);
        Some(request)
    }

    pub fn answer(&mut self, request: Request, answer: Answer) {
        if let Answer::Failed(why) = &answer {
            self.stopped = Some(why.clone());
        }
        if std::mem::take(&mut self.awaiting_at) {
            self.at = Some((request, answer));
            return;
        }
        let expected = usize::from(request.count);
        match answer {
            Answer::Registers(words) if words.len() == expected => {
                self.fill(request, words.into_iter().map(Cell::Register));
            }
            Answer::Bits(bits) if bits.len() == expected => self.fill(request, bits.into_iter().map(Cell::Bit)),
            Answer::Exception(code) if request.count > 1 && code != ILLEGAL_FUNCTION => {
                let half = request.count / 2;
                let low = Request { count: half, ..request };
                let high = Request { start: request.start + half, count: request.count - half, ..request };
                self.queue.push_front(high);
                self.queue.push_front(low);
            }
            Answer::Exception(code) => self.fill(request, std::iter::repeat(Cell::Exception(code))),
            Answer::Failed(_) => {}
            Answer::Registers(_) | Answer::Bits(_) => {
                self.stopped = Some(format!("the device answered a number of values other than the {expected} asked for"));
            }
        }
    }

    fn fill(&mut self, request: Request, cells: impl Iterator<Item = Cell>) {
        for (address, cell) in request.addresses().zip(cells) {
            self.cells.insert((request.table, address), cell);
        }
    }

    #[must_use]
    pub fn unreached(self, why: String) -> Scan {
        Scanner { stopped: Some(why), ..self }.finish()
    }

    #[must_use]
    pub fn finish(self) -> Scan {
        let ranges = self
            .job
            .ranges
            .iter()
            .map(|range| RangeScan {
                range: *range,
                cells: (range.first..=range.last)
                    .map(|a| (a, self.cells.get(&(range.table, a)).copied().unwrap_or(Cell::NotScanned)))
                    .collect(),
            })
            .collect();
        Scan { at: self.at, ranges, requests: self.sent, capped: self.capped, stopped: self.stopped }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candidate {
    pub ty: TagType,
    pub order: ByteOrder,
    pub value: f64,
}

#[must_use]
pub fn candidates(registers: &[u16], ty: Option<TagType>) -> Vec<Candidate> {
    let types: Vec<TagType> = match (ty, registers.len()) {
        (Some(t), _) => vec![t],
        (None, 2) => vec![TagType::Float32, TagType::Int32],
        (None, 4) => vec![TagType::Float64],
        (None, 1) => vec![TagType::Uint16, TagType::Int16],
        (None, _) => Vec::new(),
    };
    let orders: &[ByteOrder] = if registers.len() == 1 { &[ByteOrder::Abcd, ByteOrder::Badc] } else { &ByteOrder::ALL };
    let mut out = Vec::new();
    for order in orders {
        for t in types.iter().filter(|t| **t != TagType::Bool && t.register_count() == registers.len()) {
            if let Ok(Value::Number(value)) = decode(*t, *order, registers, None) {
                out.push(Candidate { ty: *t, order: *order, value });
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ranked {
    pub candidate: Candidate,
    pub distance: f64,
    pub matches: bool,
}

#[must_use]
pub fn matches(value: f64, expected: f64) -> bool {
    value.is_finite() && (value - expected).abs() <= (expected.abs() * MATCH_SHARE).max(MATCH_FLOOR)
}

#[must_use]
pub fn rank(candidates: &[Candidate], expected: f64) -> Vec<Ranked> {
    let mut ranked: Vec<Ranked> = candidates
        .iter()
        .map(|c| {
            let distance = if c.value.is_finite() { (c.value - expected).abs() } else { f64::INFINITY };
            Ranked { candidate: *c, distance, matches: matches(c.value, expected) }
        })
        .collect();
    ranked.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    ranked
}

#[must_use]
pub fn best(ranked: &[Ranked]) -> Option<Ranked> {
    ranked.first().copied().filter(|r| r.matches)
}

#[must_use]
pub fn shown(ty: TagType, value: f64) -> String {
    let compact = value != 0.0 && value.is_finite() && !(1e-4..1e9).contains(&value.abs());
    match (ty, compact) {
        (TagType::Float32, true) => format!("{:e}", value as f32),
        (TagType::Float32, false) => format!("{}", value as f32),
        (TagType::Float64, true) => format!("{value:e}"),
        _ => format!("{value}"),
    }
}

#[must_use]
pub fn exception_meaning(code: u8) -> &'static str {
    match code {
        1 => "illegal function: the device does not serve this table",
        2 => "illegal data address: nothing at this address",
        3 => "illegal data value",
        4 => "server device failure",
        5 => "acknowledge: the device is busy with a long command",
        6 => "server device busy",
        10 => "gateway path unavailable",
        11 => "gateway target device failed to respond",
        _ => "an exception code the Modbus specification does not define",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(job: Job, mut device: impl FnMut(Request) -> Answer) -> Scan {
        let mut scanner = Scanner::new(job);
        while let Some(request) = scanner.next_request() {
            scanner.answer(request, device(request));
        }
        scanner.finish()
    }

    fn registers(r: Request) -> Answer {
        Answer::Registers((r.start..r.start + r.count).collect())
    }

    #[test]
    fn req_fld_002_a_range_is_bounded_and_written_first_to_last() {
        assert_eq!(Range::parse(Table::Holding, "0-15"), Ok(DEFAULT_RANGE));
        assert_eq!(Range::parse(Table::Coil, "0x10"), Ok(Range { table: Table::Coil, first: 16, last: 16 }));
        assert_eq!(Range::parse(Table::Input, "0-255").map(|r| r.span()), Ok(256));
        assert!(Range::parse(Table::Input, "0-256").unwrap_err().contains("at most 256"));
        assert!(Range::parse(Table::Holding, "9-3").is_err());
        assert!(Range::parse(Table::Holding, "65535-65536").is_err());
        assert!(Range::parse(Table::Holding, "40001-40010").unwrap_err().contains("most likely 0"));
    }

    #[test]
    fn req_fld_003_blocks_are_bounded_and_an_exception_is_halved_down_to_its_address() {
        let job = Job { ranges: vec![Range { table: Table::Holding, first: 0, last: 39 }], at: None };
        let scan = run(job, |r| if (r.start..r.start + r.count).contains(&21) { Answer::Exception(2) } else { registers(r) });
        assert!(scan.requests.iter().all(|r| r.count <= REGISTER_BLOCK));
        let cells = &scan.ranges[0].cells;
        assert_eq!(cells[21], (21, Cell::Exception(2)));
        assert_eq!(cells[20], (20, Cell::Register(20)));
        assert_eq!(cells[22], (22, Cell::Register(22)));
        assert!(cells.iter().all(|(_, c)| *c != Cell::NotScanned));
        assert_eq!(scan.requests.len(), 3 + 2 * 4);
    }

    #[test]
    fn req_fld_002_the_request_cap_leaves_addresses_not_scanned() {
        let job = Job { ranges: vec![Range { table: Table::Holding, first: 0, last: 255 }], at: None };
        let scan = run(job, |_| Answer::Exception(2));
        assert_eq!(scan.requests.len(), MAX_REQUESTS);
        assert!(scan.capped);
        assert!(scan.ranges[0].cells.iter().any(|(_, c)| *c == Cell::NotScanned));
        assert!(scan.ranges[0].cells.iter().any(|(_, c)| *c == Cell::Exception(2)));
    }

    #[test]
    fn an_illegal_function_is_not_halved_and_a_failure_stops_the_scan() {
        let job = Job { ranges: vec![Range { table: Table::Coil, first: 0, last: 99 }], at: None };
        let scan = run(job, |_| Answer::Exception(ILLEGAL_FUNCTION));
        assert_eq!(scan.requests.len(), 2);
        let job = Job { ranges: vec![Range { table: Table::Holding, first: 0, last: 99 }], at: None };
        let scan = run(job, |_| Answer::Failed("no answer within the timeout".into()));
        assert_eq!(scan.requests.len(), 1);
        assert_eq!(scan.stopped.as_deref(), Some("no answer within the timeout"));
    }

    #[test]
    fn the_pair_is_read_first_and_kept_apart_from_the_ranges() {
        let at = Request { table: Table::Input, start: 4, count: 2 };
        let scan = run(Job { ranges: vec![DEFAULT_RANGE], at: Some(at) }, registers);
        assert_eq!(scan.requests[0], at);
        assert_eq!(scan.at, Some((at, Answer::Registers(vec![4, 5]))));
    }

    #[test]
    fn req_fld_004_ranking_finds_the_order_and_calls_only_a_close_value_a_match() {
        let words = [0x41BC, 0x0000];
        let ranked = rank(&candidates(&[words[1], words[0]], None), 23.5);
        let first = best(&ranked).unwrap();
        assert_eq!((first.candidate.ty, first.candidate.order, first.candidate.value), (TagType::Float32, ByteOrder::Cdab, 23.5));
        assert_eq!(ranked.len(), 8);
        assert_eq!(ranked.iter().filter(|r| r.matches).count(), 1);
        assert!(best(&rank(&candidates(&words, None), 30.0)).is_none());
        assert!(matches(100.9, 100.0) && !matches(101.1, 100.0));
        assert!(matches(0.009, 0.0) && !matches(0.011, 0.0));
        assert!(!matches(f64::NAN, 0.0));
        let nan = rank(&[Candidate { ty: TagType::Float32, order: ByteOrder::Abcd, value: f64::NAN }, first.candidate], 0.0);
        assert!(nan[1].candidate.value.is_nan());
    }

    #[test]
    fn a_configured_type_decides_the_candidates() {
        assert_eq!(candidates(&[0, 0, 0, 0], None).len(), 4);
        assert_eq!(
            candidates(&[0, 7], Some(TagType::Uint32)).iter().map(|c| c.value).collect::<Vec<_>>(),
            [7.0, 458_752.0, 1792.0, 117_440_512.0]
        );
        assert_eq!(candidates(&[0x0100], Some(TagType::Uint16)).iter().map(|c| c.value).collect::<Vec<_>>(), [256.0, 1.0]);
        assert!(candidates(&[1], Some(TagType::Float32)).is_empty());
    }

    #[test]
    fn values_are_shown_as_their_type_holds_them() {
        assert_eq!(shown(TagType::Float32, f64::from(23.4f32)), "23.4");
        assert_eq!(shown(TagType::Float32, 1.5e30), "1.5e30");
        assert_eq!(shown(TagType::Int32, -7.0), "-7");
    }
}
