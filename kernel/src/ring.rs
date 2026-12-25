// SPDX-License-Identifier: GPL-3.0-or-later
//! The last bytes written, for a reader that may come late or be slow.

pub struct Ring<const N: usize> {
    bytes: [u8; N],
    /// Of all written so far. A place in the output is such a count.
    total: u64,
}

impl<const N: usize> Ring<N> {
    pub const fn new() -> Self {
        Self { bytes: [0; N], total: 0 }
    }

    pub fn total(&self) -> u64 {
        self.total
    }

    pub fn write(&mut self, data: &[u8]) {
        for &byte in data {
            self.bytes[(self.total % N as u64) as usize] = byte;
            self.total += 1;
        }
    }

    fn at(&self, place: u64) -> u8 {
        self.bytes[(place % N as u64) as usize]
    }

    /// Where the last `most` bytes start, but for the line that is cut there.
    pub fn recent(&self, most: usize) -> u64 {
        let from = self.total.saturating_sub(most.min(N) as u64);
        if from == 0 {
            return 0;
        }
        (from..self.total).find(|&place| self.at(place) == b'\n').map_or(self.total, |place| place + 1)
    }

    /// From `place` on, and no further than `until`. The second is whether some
    /// was gone already; then nothing is read, and `place` is where to go on.
    pub fn read(&self, place: &mut u64, until: u64, out: &mut [u8]) -> (usize, bool) {
        if self.total - *place > N as u64 {
            *place = self.recent(N / 2);
            return (0, true);
        }
        let n = (until.saturating_sub(*place)).min(out.len() as u64) as usize;
        for byte in &mut out[..n] {
            *byte = self.at(*place);
            *place += 1;
        }
        (n, false)
    }
}
