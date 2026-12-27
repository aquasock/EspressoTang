//! The console: the UART, the FPGA's registers at 0xE8000000, polled, and the
//! screen, which shows the same.

use core::fmt::{self, Write};

use crate::{arch::interrupts, link, screen, share};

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

/// Straight to the UART; `link` decides what goes there.
pub fn put_all(bytes: &[u8]) {
    bytes.iter().for_each(|&b| put(b));
}

/// Leave the UART plain, and wait until the last byte has left the pin.
pub fn finish_uart() {
    link::close();
    while unsafe { STATUS.read_volatile() } & TX_IDLE == 0 {}
}

/// Before the kernel stops: that, and have the screen show it all.
pub fn finish() {
    finish_uart();
    screen::show_last();
}

pub fn read_uart() -> Option<u8> {
    let word = unsafe { RX.read_volatile() };
    (word & RX_VALID != 0).then_some(word as u8)
}

pub fn write_bytes(bytes: &[u8]) {
    interrupts::critical_section(|| {
        link::write(bytes);
        screen::write(bytes);
        share::shown(bytes);
    });
}

struct Console;

impl Write for Console {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for line in s.split_inclusive('\n') {
            let text = line.strip_suffix('\n');
            write_bytes(text.unwrap_or(line).as_bytes());
            if text.is_some() {
                write_bytes(b"\r\n");
            }
        }
        Ok(())
    }
}

/// Masks interrupts, so tasks do not mix their lines, and takes no lock: a
/// trap report must get out whatever was interrupted.
pub fn write(args: fmt::Arguments) {
    interrupts::critical_section(|| {
        let _ = Console.write_fmt(args);
    });
}

macro_rules! print {
    ($($arg:tt)*) => { $crate::console::write(format_args!($($arg)*)) };
}
macro_rules! println {
    () => { $crate::console::write(format_args!("\n")) };
    ($($arg:tt)*) => { $crate::console::write(format_args!("{}\n", format_args!($($arg)*))) };
}
