// SPDX-License-Identifier: GPL-3.0-or-later
//! A Wii Classic Controller's report as a gamepad's: the same twelve bytes that
//! the BL616 sends for a Bluetooth pad. The report's layout is after TinyTang's
//! tang_wiipad.c.

/// 1 for connected, the buttons, the hat and four sticks; see /dev/gamepad.
pub type Pad = [u8; 12];

/// Where the pad's buttons are in the report's last two bytes, from the lowest:
/// B A Y X L R ZL ZR, minus, plus, two stick buttons it does not have, home.
const BUTTONS: [u16; 13] = [
    1 << 14, 1 << 12, 1 << 13, 1 << 11, 1 << 5, 1 << 1, 1 << 15, 1 << 10, 1 << 4, 1 << 2, 0, 0, 1 << 3,
];
const UP: u16 = 1 << 8;
const RIGHT: u16 = 1 << 7;
const DOWN: u16 = 1 << 6;
const LEFT: u16 = 1 << 9;

/// A stick goes at least this far from its middle, about 100 as a rule.
const REACH: i32 = 90;
/// So far from the middle is still the middle.
const REST: i32 = 3;

pub struct Classic {
    middle: [i32; 4],
    /// The farthest each has been.
    reach: [i32; 4],
}

impl Classic {
    /// From the first report, with the sticks at rest; one that is held is taken
    /// to rest in the middle.
    pub fn new(report: &[u8; 8]) -> Self {
        let middle = [0, 1, 2, 3].map(|i| match report[i] {
            v @ 88..=168 => v as i32,
            _ => 128,
        });
        Self { middle, reach: [0; 4] }
    }

    fn stick(&mut self, i: usize, value: u8, sign: i32) -> [u8; 2] {
        let off = (value as i32 - self.middle[i]) * sign;
        self.reach[i] = self.reach[i].max(off.abs());
        // A little less than the farthest, so that every push to the edge is one.
        let full = REACH.max(self.reach[i] * 15 / 16) - REST;
        let part = (off.abs() - REST).clamp(0, full);
        let at = if off < 0 { 32768 - part * 32768 / full } else { 32768 + part * 32767 / full };
        (at as u16).to_le_bytes()
    }

    pub fn pad(&mut self, report: &[u8; 8]) -> Pad {
        // A button that is held is 0.
        let held = !u16::from_le_bytes([report[6], report[7]]);
        let mut buttons = 0u16;
        for (i, &bit) in BUTTONS.iter().enumerate() {
            buttons |= ((held & bit != 0) as u16) << i;
        }
        let way = |more: u16, less: u16| (held & more != 0) as i32 - (held & less != 0) as i32;
        let hat = match (way(RIGHT, LEFT), way(DOWN, UP)) {
            (0, -1) => 0,
            (1, -1) => 1,
            (1, 0) => 2,
            (1, 1) => 3,
            (0, 1) => 4,
            (-1, 1) => 5,
            (-1, 0) => 6,
            (-1, -1) => 7,
            _ => 8,
        };
        // Both sticks' X, then both Y; up is more.
        let [lx, rx] = [0, 1].map(|i| self.stick(i, report[i], 1));
        let [ly, ry] = [2, 3].map(|i| self.stick(i, report[i], -1));
        let [low, high] = buttons.to_le_bytes();
        [1, low, high, hat, lx[0], lx[1], ly[0], ly[1], rx[0], rx[1], ry[0], ry[1]]
    }
}
