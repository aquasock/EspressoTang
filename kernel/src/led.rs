// SPDX-License-Identifier: GPL-3.0-or-later
//! /dev/led: the colour of the board's status LED, through the core
//! (fpga/core/rtl/exts_led.sv), as six hex digits: red, green, blue. It is white
//! when the system starts, as it is without a system.

use core::fmt::Write;
use core::ptr;

use crate::arch::{self, sync::Mutex};
use crate::prelude::*;
use crate::vfs::devfs::Device;

/// Which core this is. One before it stops the processor when the LED's
/// registers are looked for.
const CORE: *const u32 = 0xE800_0008 as *const u32;
const WITH_LED: u32 = u32::from_be_bytes(*b"TV03");

const ID: *const u32 = 0xE803_0C00 as *const u32;
const COLOUR: *mut u32 = 0xE803_0C04 as *mut u32;
const NAME: u32 = u32::from_be_bytes(*b"LED1");
const WHITE: u32 = 0xff_ffff;
const GREEN: u32 = 0x00_ff00;

/// As it was asked for.
static SHOWN: Mutex<u32> = Mutex::new(WHITE);

fn present() -> bool {
    unsafe { ptr::read_volatile(CORE) == WITH_LED && ptr::read_volatile(ID) == NAME }
}

/// The LED is on for a part of the time, and half the time looks like far more
/// than half as bright: the square is close to how it looks.
fn level(asked: u32) -> u32 {
    asked.to_be_bytes().iter().fold(0, |word, &c| word << 8 | (c as u32 * c as u32).div_ceil(255))
}

fn show(colour: u32) {
    let mut shown = SHOWN.lock();
    *shown = colour;
    unsafe { ptr::write_volatile(COLOUR, level(colour)) };
}

pub fn start() {
    if present() {
        // After the FPGA was loaded green stays dark until its pin, only ever let
        // go so far, has been driven once. The core takes a colour within 2 ms.
        show(!GREEN & WHITE);
        let start = arch::mtime();
        while arch::millis_since(start) < 5 {}
        show(WHITE);
    }
}

pub struct Led;

impl Device for Led {
    fn read(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        if !present() {
            return Err(KError::NotSupported);
        }
        crate::input::text(off, buf, |out| {
            let _ = writeln!(out, "{:06x}", *SHOWN.lock());
        })
    }

    fn write(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        if !present() {
            return Err(KError::NotSupported);
        }
        let text = core::str::from_utf8(buf).map_err(|_| KError::InvalidArgument)?.trim();
        // `echo` writes the line's end by itself.
        if !text.is_empty() {
            if text.len() != 6 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(KError::InvalidArgument);
            }
            show(u32::from_str_radix(text, 16).map_err(|_| KError::InvalidArgument)?);
        }
        Ok(buf.len())
    }
}
