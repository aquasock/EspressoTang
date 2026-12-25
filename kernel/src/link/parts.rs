//! Ethernet frames in messages. bl616/src/parts.h says how, and is the other
//! end's; tests/link compares the two.

use super::frame::DATA_MAX;

const FIRST: u8 = 0x80;
const LAST: u8 = 0x40;
const COUNT: u8 = 0x3f;
const PART: usize = DATA_MAX - 1;
pub const ETHERNET_MAX: usize = 1514;

/// Gives `send` each part of `frame`. `count` runs on to the next frame.
pub fn split(frame: &[u8], count: &mut u8, mut send: impl FnMut(&[u8])) {
    let mut message = [0; DATA_MAX];
    let parts = frame.len().div_ceil(PART);
    for (i, part) in frame.chunks(PART).enumerate() {
        let first = if i == 0 { FIRST } else { 0 };
        let last = if i + 1 == parts { LAST } else { 0 };
        message[0] = first | last | *count & COUNT;
        message[1..1 + part.len()].copy_from_slice(part);
        *count = count.wrapping_add(1);
        send(&message[..1 + part.len()]);
    }
}

pub struct Joiner {
    frame: [u8; ETHERNET_MAX],
    /// 0 while waiting for a first part.
    len: usize,
    count: u8,
}

impl Joiner {
    pub const fn new() -> Self {
        Self { frame: [0; ETHERNET_MAX], len: 0, count: 0 }
    }

    /// The frame that this part ends. One with a part missing is dropped.
    pub fn take(&mut self, message: &[u8]) -> Option<&[u8]> {
        let (&head, part) = message.split_first()?;
        let first = head & FIRST != 0;
        let next = self.len != 0 && head & COUNT == self.count.wrapping_add(1) & COUNT;
        let from = if first { 0 } else { self.len };
        self.len = 0;
        if part.is_empty() || !first && !next || from + part.len() > ETHERNET_MAX {
            return None;
        }
        let to = from + part.len();
        self.frame[from..to].copy_from_slice(part);
        self.count = head & COUNT;
        if head & LAST != 0 {
            return Some(&self.frame[..to]);
        }
        self.len = to;
        None
    }
}
