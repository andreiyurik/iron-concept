use std::time::Duration;

use crate::source::Table;
use crate::{Quality, Value};

pub const MAX_REGISTERS: u16 = 125;
pub const MAX_BITS: u16 = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Point {
    pub table: Table,
    pub address: u16,
    pub width: u16,
    pub alone: bool,
}

impl Point {
    fn end(&self) -> u32 {
        u32::from(self.address) + u32::from(self.width)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_block: u16,
    pub max_gap: u16,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { max_block: MAX_REGISTERS, max_gap: 0 }
    }
}

impl Limits {
    #[must_use]
    pub fn block_limit(self, table: Table) -> u16 {
        match table {
            Table::Coil | Table::Discrete => MAX_BITS,
            Table::Holding | Table::Input => self.max_block.min(MAX_REGISTERS),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub table: Table,
    pub start: u16,
    pub count: u16,
    pub points: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanError {
    WiderThanBlock { point: usize, width: u16, limit: u16 },
    PastAddressSpace { point: usize },
}

pub fn plan(points: &[Point], limits: Limits) -> Result<Vec<Block>, Vec<PlanError>> {
    let errors: Vec<PlanError> = points
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let limit = limits.block_limit(p.table);
            if p.width == 0 || p.width > limit {
                Some(PlanError::WiderThanBlock { point: i, width: p.width, limit })
            } else if p.end() > 0x1_0000 {
                Some(PlanError::PastAddressSpace { point: i })
            } else {
                None
            }
        })
        .collect();
    if !errors.is_empty() {
        return Err(errors);
    }
    let mut order: Vec<usize> = (0..points.len()).collect();
    order.sort_by_key(|&i| (points[i].table, points[i].address, i));
    let mut blocks: Vec<Block> = Vec::new();
    let mut open: Option<(Block, u32, bool)> = None;
    for i in order {
        let p = points[i];
        let limit = u32::from(limits.block_limit(p.table));
        if let Some((block, end, alone)) = &mut open {
            let start = u32::from(block.start);
            let joins = block.table == p.table
                && !*alone
                && !p.alone
                && u32::from(p.address) <= *end + u32::from(limits.max_gap)
                && (*end).max(p.end()) - start <= limit;
            if joins {
                *end = (*end).max(p.end());
                block.count = u16::try_from(*end - start).unwrap_or(u16::MAX);
                block.points.push(i);
                continue;
            }
        }
        if let Some((block, _, _)) = open.take() {
            blocks.push(block);
        }
        open = Some((Block { table: p.table, start: p.address, count: p.width, points: vec![i] }, p.end(), p.alone));
    }
    blocks.extend(open.map(|(block, _, _)| block));
    Ok(blocks)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Next {
    pub due: Duration,
    pub skipped: u32,
}

#[must_use]
pub fn next_due(due: Duration, period: Duration, finished: Duration) -> Next {
    let candidate = due + period;
    if finished <= candidate || period.is_zero() {
        return Next { due: candidate, skipped: 0 };
    }
    let behind = finished - due;
    let periods = behind.as_nanos().div_ceil(period.as_nanos());
    let skipped = u32::try_from(periods - 1).unwrap_or(u32::MAX);
    Next { due: due + period * u32::try_from(periods).unwrap_or(u32::MAX), skipped }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Outcome {
    Value(Value),
    Exception(u8),
    Timeout,
    Unreachable,
}

pub const BAD_AFTER_MISSED: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QualityTracker {
    missed: u32,
    bad_after: u32,
}

impl Default for QualityTracker {
    fn default() -> Self {
        QualityTracker::new(BAD_AFTER_MISSED)
    }
}

impl QualityTracker {
    #[must_use]
    pub fn new(bad_after: u32) -> QualityTracker {
        QualityTracker { missed: 0, bad_after: bad_after.max(1) }
    }

    pub fn observe(&mut self, outcome: &Outcome) -> Quality {
        match outcome {
            Outcome::Value(_) => {
                self.missed = 0;
                Quality::Good
            }
            Outcome::Timeout => {
                self.missed = self.missed.saturating_add(1);
                if self.missed >= self.bad_after {
                    Quality::Bad
                } else {
                    Quality::Uncertain
                }
            }
            Outcome::Exception(_) | Outcome::Unreachable => {
                self.missed = self.bad_after;
                Quality::Bad
            }
        }
    }
}
