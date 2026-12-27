// SPDX-License-Identifier: GPL-3.0-or-later
//! From a program's sample rate to the sound unit's own, and the volume.

/// The unit plays 75 MHz / 1536 pairs a second, 48,828.125.
const BUS_HZ: u64 = 75_000_000;
const CLOCKS: u64 = 1536;
/// Asked for by this number the unit's own rate is meant, and nothing is converted.
pub const OWN_RATE: u32 = (BUS_HZ / CLOCKS) as u32;
/// Faster ones would need a filter first.
pub const RATES: core::ops::RangeInclusive<u32> = 4000..=OWN_RATE;
/// The most pairs that come of one, at the slowest rate.
pub const MOST: usize = (OWN_RATE / 4000) as usize + 1;

const ONE: u64 = 1 << 32;

/// A sample is a cubic through the four around it (Catmull-Rom).
pub struct Convert {
    /// How far one pair of the unit's is in pairs of the program's, and how far
    /// the next is past the second of the last four; `ONE` is a whole pair.
    step: u64,
    at: u64,
    last: [[i16; 2]; 4],
}

impl Convert {
    /// `None` for a rate that cannot be had.
    pub fn new(rate: u32) -> Option<Convert> {
        RATES.contains(&rate).then(|| Convert {
            step: if rate == OWN_RATE { ONE } else { (rate as u64 * CLOCKS << 32) / BUS_HZ },
            at: 0,
            last: [[0; 2]; 4],
        })
    }

    /// One pair in, left and right, and up to `MOST` out. They are two behind.
    pub fn feed(&mut self, pair: [i16; 2], mut out: impl FnMut([i16; 2])) {
        self.last = [self.last[1], self.last[2], self.last[3], pair];
        while self.at < ONE {
            let t = (self.at >> 17) as i64;     // of 1 << 15
            out(core::array::from_fn(|side| cubic(self.last.map(|p| p[side] as i64), t)));
            self.at += self.step;
        }
        self.at -= ONE;
    }
}

fn cubic([a, b, c, d]: [i64; 4], t: i64) -> i16 {
    let twice = d - a + 3 * (b - c);
    let twice = 2 * a - 5 * b + 4 * c - d + (twice * t >> 15);
    let twice = c - a + (twice * t >> 15);
    let twice = 2 * b + (twice * t >> 15);
    (twice >> 1).clamp(i16::MIN as i64, i16::MAX as i64) as i16
}

/// As TinyNES has it, so that one setting is as loud in both: the square of the
/// percentage, as each step then sounds about as large as the last. Of 256.
pub fn gain(percent: u32) -> i32 {
    ((percent * percent * 256 + 5000) / 10_000) as i32
}

/// As the unit takes a pair: the left one in the upper half.
pub fn word(pair: [i16; 2], gain: i32) -> u32 {
    let [left, right] = pair.map(|s| (s as i32 * gain / 256) as u16 as u32);
    left << 16 | right
}
