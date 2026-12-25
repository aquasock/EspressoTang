//! Messages on the UART, between text: 0x00, COBS(type, data, CRC-16), 0x00.
//! bl616/src/frame.c is the other end's; tests/link compares the two.

pub const DATA_MAX: usize = 240;
const BODY: usize = DATA_MAX + 3;
/// COBS needs one byte more, since a body is shorter than 254; and the zeros.
pub const WIRE: usize = BODY + 3;

pub enum Event {
    None,
    Text,
    /// Its type; the data is `Decoder::data`.
    Message(u8),
    Bad,
}

/// CRC-16/CCITT-FALSE.
fn crc16(bytes: impl Iterator<Item = u8>) -> u16 {
    bytes.fold(0xffff, |crc, byte| {
        (0..8).fold(crc ^ (byte as u16) << 8, |c, _| {
            if c & 0x8000 != 0 { c << 1 ^ 0x1021 } else { c << 1 }
        })
    })
}

/// Returns the length written. At most `DATA_MAX` bytes of `data` are taken.
pub fn encode(kind: u8, data: &[u8], out: &mut [u8; WIRE]) -> usize {
    let data = &data[..data.len().min(DATA_MAX)];
    let body = || core::iter::once(kind).chain(data.iter().copied());
    let crc = crc16(body()).to_le_bytes();
    out[0] = 0;
    let (mut code_at, mut at) = (1, 2);
    for byte in body().chain(crc) {
        if byte == 0 {
            out[code_at] = (at - code_at) as u8;
            code_at = at;
        } else {
            out[at] = byte;
        }
        at += 1;
    }
    out[code_at] = (at - code_at) as u8;
    out[at] = 0;
    at + 1
}

pub struct Decoder {
    hold: [u8; BODY + 1],
    len: usize,
    data_len: usize,
    open: bool,
}

impl Decoder {
    pub const fn new() -> Self {
        Self { hold: [0; BODY + 1], len: 0, data_len: 0, open: false }
    }

    /// The last message's, until the next byte.
    pub fn data(&self) -> &[u8] {
        &self.hold[1..1 + self.data_len]
    }

    pub fn feed(&mut self, byte: u8) -> Event {
        if !self.open {
            if byte != 0 {
                return Event::Text;
            }
            self.open = true;
            self.len = 0;
            return Event::None;
        }
        if byte != 0 {
            if self.len == self.hold.len() {
                self.open = false;
                return Event::Bad;
            }
            self.hold[self.len] = byte;
            self.len += 1;
            return Event::None;
        }
        if self.len == 0 {
            return Event::None;
        }
        let good = self.decode();
        self.len = 0;
        // The zero that ends what is no message may start one.
        self.open = !good;
        if good { Event::Message(self.hold[0]) } else { Event::Bad }
    }

    /// In place: the first code byte goes, and each later one was a zero.
    fn decode(&mut self) -> bool {
        let mut next = self.hold[0] as usize;
        for at in 1..self.len {
            let byte = self.hold[at];
            self.hold[at - 1] = if at == next { next += byte as usize; 0 } else { byte };
        }
        let body = self.len - 1;
        if next != self.len || body < 3 {
            return false;
        }
        let crc = u16::from_le_bytes([self.hold[body - 2], self.hold[body - 1]]);
        self.data_len = body - 3;
        crc == crc16(self.hold[..body - 2].iter().copied())
    }
}
