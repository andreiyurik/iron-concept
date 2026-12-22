#![forbid(unsafe_code)]

pub mod device;

use std::borrow::Cow;

pub struct Input<'a> {
    data: &'a [u8],
}

impl<'a> Input<'a> {
    #[must_use]
    pub fn new(data: &'a [u8]) -> Input<'a> {
        Input { data }
    }

    pub fn byte(&mut self) -> u8 {
        let Some((first, rest)) = self.data.split_first() else { return 0 };
        self.data = rest;
        *first
    }

    pub fn u16(&mut self) -> u16 {
        u16::from_be_bytes([self.byte(), self.byte()])
    }

    pub fn bytes(&mut self, n: usize) -> &'a [u8] {
        let (taken, rest) = self.data.split_at(n.min(self.data.len()));
        self.data = rest;
        taken
    }

    pub fn until(&mut self, separator: u8) -> &'a [u8] {
        let end = self.data.iter().position(|b| *b == separator).unwrap_or(self.data.len());
        let taken = &self.data[..end];
        self.data = self.data.get(end + 1..).unwrap_or_default();
        taken
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    #[must_use]
    pub fn rest(self) -> &'a [u8] {
        self.data
    }
}

#[must_use]
pub fn text(bytes: &[u8]) -> Cow<'_, str> {
    String::from_utf8_lossy(bytes)
}
