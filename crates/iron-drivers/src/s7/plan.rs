use super::frame::{Range, ITEMS_AT_MOST, REPLY_HEADER, REPLY_ITEM, REQUEST_HEADER, REQUEST_ITEM};

const GAP_READ_ACROSS: u32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wanted {
    pub range: Range,
    pub alone: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub range: Range,
    pub points: Vec<usize>,
    alone: bool,
}

impl Block {
    #[must_use]
    pub fn of_one(point: usize, range: Range) -> Block {
        Block { range, points: vec![point], alone: true }
    }

    fn end(&self) -> u32 {
        u32::from(self.range.start) + u32::from(self.range.len)
    }
}

#[must_use]
pub fn blocks(wanted: &[(usize, Wanted)], pdu: u16) -> Vec<Block> {
    let longest = u32::from(pdu) - (REPLY_HEADER + REPLY_ITEM) as u32;
    let mut order: Vec<&(usize, Wanted)> = wanted.iter().collect();
    order.sort_by_key(|(point, w)| (w.range.area, w.range.start, *point));
    let mut blocks: Vec<Block> = Vec::new();
    for (point, Wanted { range, alone }) in order {
        let start = u32::from(range.start);
        let joined = blocks.last_mut().filter(|b| !b.alone && !alone && b.range.area == range.area).and_then(|block| {
            let len = block.end().max(start + u32::from(range.len)) - u32::from(block.range.start);
            (start <= block.end() + GAP_READ_ACROSS && len <= longest).then_some((block, len))
        });
        match joined {
            Some((block, len)) => {
                block.range.len = u16::try_from(len).unwrap_or(u16::MAX);
                block.points.push(*point);
            }
            None => blocks.push(Block { range: *range, points: vec![*point], alone: *alone }),
        }
    }
    blocks
}

#[must_use]
pub fn requests(blocks: Vec<Block>, pdu: u16) -> Vec<Vec<Block>> {
    let answer_len = |b: &Block| REPLY_ITEM + usize::from(b.range.len).next_multiple_of(2);
    let mut requests: Vec<Vec<Block>> = Vec::new();
    let mut answered = 0;
    for block in blocks {
        let len = answer_len(&block);
        match requests.last_mut() {
            Some(request)
                if request.len() < ITEMS_AT_MOST
                    && REQUEST_HEADER + (request.len() + 1) * REQUEST_ITEM <= usize::from(pdu)
                    && answered + len <= usize::from(pdu) =>
            {
                answered += len;
                request.push(block);
            }
            _ => {
                answered = REPLY_HEADER + len;
                requests.push(vec![block]);
            }
        }
    }
    requests
}
