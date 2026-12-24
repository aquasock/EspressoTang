//! The UART console: the FPGA's registers at 0xE8000000, polled.

use core::fmt::{self, Write};

use crate::arch::interrupts;

const DATA: *mut u32 = 0xE800_0000 as *mut u32;
const STATUS: *mut u32 = 0xE800_0004 as *mut u32;
const RX: *const u32 = 0xE800_0010 as *const u32;

const TX_READY: u32 = 1 << 0;
const TX_IDLE: u32 = 1 << 1;
const RX_VALID: u32 = 1 << 8;

fn put(byte: u8) {
    unsafe {
        while STATUS.read_volatile() & TX_READY == 0 {}
        DATA.write_volatile(byte as u32);
    }
}

/// Wait until the last byte has left the pin.
pub fn flush() {
    while unsafe { STATUS.read_volatile() } & TX_IDLE == 0 {}
}

pub fn read_byte() -> Option<u8> {
    let word = unsafe { RX.read_volatile() };
    (word & RX_VALID != 0).then_some(word as u8)
}

pub fn write_bytes(bytes: &[u8]) {
    interrupts::critical_section(|| bytes.iter().for_each(|&b| put(b)));
}

struct Uart;

impl Write for Uart {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for byte in s.bytes() {
            if byte == b'\n' {
                put(b'\r');
            }
            put(byte);
        }
        Ok(())
    }
}

/// Masks interrupts, so tasks do not mix their lines, and takes no lock: a
/// trap report must get out whatever was interrupted.
pub fn write(args: fmt::Arguments) {
    interrupts::critical_section(|| {
        let _ = Uart.write_fmt(args);
    });
}

macro_rules! print {
    ($($arg:tt)*) => { $crate::console::write(format_args!($($arg)*)) };
}
macro_rules! println {
    () => { $crate::console::write(format_args!("\n")) };
    ($($arg:tt)*) => { $crate::console::write(format_args!("{}\n", format_args!($($arg)*))) };
}
