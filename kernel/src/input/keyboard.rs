// SPDX-License-Identifier: GPL-3.0-or-later
//! What a HID boot keyboard's reports type, as a terminal would send it. US
//! layout. The keys' tables, and that the host repeats, are after TinyTang's
//! tang_key.c.

/// From the keyboard: the modifiers, a zero, and the six keys held.
pub const REPORT: usize = 8;

const REPEAT_AFTER_MS: u64 = 500;
const REPEAT_EVERY_MS: u64 = 40;

const CTRL: u8 = 0x11;
const SHIFT: u8 = 0x22;
const ALT: u8 = 0x44;

const CAPS_LOCK: u8 = 0x39;
const FIRST: u8 = 0x04;
const PLAIN: &[u8; 53] = b"abcdefghijklmnopqrstuvwxyz1234567890\r\x1b\x7f\t -=[]\\\\;'`,./";
const SHIFTED: &[u8; 53] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ!@#$%^&*()\r\x1b\x7f\t _+{}||:\"~<>?";
/// 0x54 to 0x63.
const KEYPAD: &[u8; 16] = b"/*-+\r1234567890.";

fn sequence(key: u8) -> Option<&'static [u8]> {
    Some(match key {
        0x3a => b"\x1bOP",
        0x3b => b"\x1bOQ",
        0x3c => b"\x1bOR",
        0x3d => b"\x1bOS",
        0x3e => b"\x1b[15~",
        0x3f => b"\x1b[17~",
        0x40 => b"\x1b[18~",
        0x41 => b"\x1b[19~",
        0x42 => b"\x1b[20~",
        0x43 => b"\x1b[21~",
        0x44 => b"\x1b[23~",
        0x45 => b"\x1b[24~",
        0x49 => b"\x1b[2~",
        0x4a => b"\x1b[H",
        0x4b => b"\x1b[5~",
        0x4c => b"\x1b[3~",
        0x4d => b"\x1b[F",
        0x4e => b"\x1b[6~",
        0x4f => b"\x1b[C",
        0x50 => b"\x1b[D",
        0x51 => b"\x1b[B",
        0x52 => b"\x1b[A",
        _ => return None,
    })
}

pub struct Keyboard {
    held: [u8; 6],
    modifiers: u8,
    caps: bool,
    /// The last key pressed, if it is still held, and when it types next.
    repeat: Option<(u8, u64)>,
}

impl Keyboard {
    pub const fn new() -> Self {
        Self { held: [0; 6], modifiers: 0, caps: false, repeat: None }
    }

    pub fn report(&mut self, report: &[u8; REPORT], now: u64, mut out: impl FnMut(u8)) {
        let keys: [u8; 6] = report[2..].try_into().unwrap();
        // Too many keys at once: it does not know which.
        if keys[0] == 1 {
            return;
        }
        self.modifiers = report[0];
        for key in keys {
            if key < FIRST || self.held.contains(&key) {
                continue;
            }
            if key == CAPS_LOCK {
                self.caps = !self.caps;
            } else {
                self.press(key, &mut out);
                self.repeat = Some((key, now + REPEAT_AFTER_MS));
            }
        }
        self.held = keys;
        self.repeat = self.repeat.filter(|(key, _)| keys.contains(key));
    }

    /// Called often; types a held key again when it is time.
    pub fn tick(&mut self, now: u64, mut out: impl FnMut(u8)) {
        if let Some((key, at)) = self.repeat {
            if now >= at {
                self.press(key, &mut out);
                self.repeat = Some((key, now + REPEAT_EVERY_MS));
            }
        }
    }

    fn press(&self, key: u8, out: &mut impl FnMut(u8)) {
        let is = |modifier| self.modifiers & modifier != 0;
        if let Some(sequence) = sequence(key) {
            sequence.iter().for_each(|&byte| out(byte));
            return;
        }
        let byte = if let Some(at) = key.checked_sub(0x54).filter(|&at| at < 16) {
            KEYPAD[at as usize]
        } else if let Some(&plain) = PLAIN.get((key - FIRST) as usize) {
            if is(CTRL) {
                match plain {
                    b'a'..=b'z' | b'[' | b']' => plain & 0x1f,
                    b' ' => 0,
                    _ => return,
                }
            } else if is(SHIFT) != (self.caps && plain.is_ascii_lowercase()) {
                SHIFTED[(key - FIRST) as usize]
            } else {
                plain
            }
        } else {
            return;
        };
        if is(ALT) {
            out(0x1b);
        }
        out(byte);
    }
}
