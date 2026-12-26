// SPDX-License-Identifier: GPL-3.0-or-later
//! The Bluetooth keyboard, mouse and gamepads, as the BL616 reports them, and the
//! gamepad on the Wii adapter. The keyboard types at the console; the others are
//! read as text from /dev.

mod keyboard;

use core::fmt::Write;

use crate::arch::sync::Mutex;
use crate::arch::timer::uptime_ms;
use crate::prelude::*;
use crate::vfs::devfs::Device;
use keyboard::Keyboard;

/// The Bluetooth pads; the one on the wire comes after them.
pub const PADS: usize = 2;
const MOUSE_LEN: usize = 8;
const PAD_LEN: usize = 13;

struct Mouse {
    buttons: u8,
    pressed: u8,
    x: i32,
    y: i32,
    wheel: i32,
}

struct Input {
    keyboard: Keyboard,
    mouse: Mouse,
    /// As it came, from the byte after the number: connected, buttons, hat and
    /// four sticks.
    pads: [[u8; PAD_LEN - 1]; PADS + 1],
}

static INPUT: Mutex<Input> = Mutex::new(Input {
    keyboard: Keyboard::new(),
    mouse: Mouse { buttons: 0, pressed: 0, x: 0, y: 0, wheel: 0 },
    pads: [[0; PAD_LEN - 1]; PADS + 1],
});

fn i16_at(data: &[u8], at: usize) -> i32 {
    i16::from_le_bytes([data[at], data[at + 1]]) as i32
}

fn u16_at(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

pub fn keyboard(data: &[u8], out: impl FnMut(u8)) {
    if let Ok(report) = data.try_into() {
        INPUT.lock().keyboard.report(report, uptime_ms(), out);
    }
}

/// A held key types again. From the tick.
pub fn tick(out: impl FnMut(u8)) {
    INPUT.lock().keyboard.tick(uptime_ms(), out);
}

pub fn mouse(data: &[u8]) {
    if data.len() == MOUSE_LEN {
        let mouse = &mut INPUT.lock().mouse;
        mouse.buttons = data[0];
        mouse.pressed |= data[1];
        mouse.x = mouse.x.saturating_add(i16_at(data, 2));
        mouse.y = mouse.y.saturating_add(i16_at(data, 4));
        mouse.wheel = mouse.wheel.saturating_add(i16_at(data, 6));
    }
}

pub fn pad(data: &[u8]) {
    if data.len() == PAD_LEN && (data[0] as usize) < PADS {
        INPUT.lock().pads[data[0] as usize].copy_from_slice(&data[1..]);
    }
}

/// The pad on the Wii adapter, or none.
pub fn wired(pad: Option<[u8; PAD_LEN - 1]>) {
    INPUT.lock().pads[PADS] = pad.unwrap_or([0; PAD_LEN - 1]);
}

/// The BL616 has gone, and with it whatever was held.
pub fn release() {
    let mut input = INPUT.lock();
    input.keyboard.report(&[0; keyboard::REPORT], 0, |_| ());
    input.mouse.buttons = 0;
    input.pads[..PADS].fill([0; PAD_LEN - 1]);
}

/// A device's text, whole in one read.
pub fn text(off: u64, buf: &mut [u8], text: impl FnOnce(&mut String)) -> KResult<usize> {
    if off != 0 {
        return Ok(0);
    }
    let mut line = String::new();
    text(&mut line);
    let n = line.len().min(buf.len());
    buf[..n].copy_from_slice(&line.as_bytes()[..n]);
    Ok(n)
}

/// /dev/mouse: "buttons pressed x y wheel". The buttons held, a bit each: left,
/// right, middle; those pressed since the last read; and the movement since then,
/// right and down positive, and the wheel, up positive.
pub struct MouseDevice;

impl Device for MouseDevice {
    fn read(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        text(off, buf, |line| {
            let mouse = &mut INPUT.lock().mouse;
            let _ = writeln!(line, "{} {} {} {} {}", mouse.buttons, mouse.pressed, mouse.x, mouse.y, mouse.wheel);
            *mouse = Mouse { buttons: mouse.buttons, pressed: 0, x: 0, y: 0, wheel: 0 };
        })
    }

    fn write(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }
}

/// /dev/gamepad: a line for each, two for Bluetooth and then the wired one: "off" or "buttons hat lx ly rx ry", the buttons
/// in hexadecimal. The bits, from the lowest: B A Y X L R ZL ZR, minus plus left
/// stick, right stick, home, capture. The hat is 0 for up and clockwise to 7, and
/// 8 at rest. The sticks go from 0 to 65535, right and down.
pub struct PadDevice;

impl Device for PadDevice {
    fn read(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        text(off, buf, |line| {
            for pad in &INPUT.lock().pads {
                let _ = if pad[0] == 0 {
                    writeln!(line, "off")
                } else {
                    writeln!(line, "{:04x} {} {} {} {} {}", u16_at(pad, 1), pad[3], u16_at(pad, 4),
                        u16_at(pad, 6), u16_at(pad, 8), u16_at(pad, 10))
                };
            }
        })
    }

    fn write(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }
}
