// SPDX-License-Identifier: GPL-3.0-or-later
//! wii: show the controller on the Wii adapter as it moves, until Ctrl-C.
#![no_std]
#![no_main]

use libc::{close, open, print, println, read, sleep_ms, O_RDONLY};

/// From the lowest bit of the report's seventh byte; its lowest bit is nothing.
const CLASSIC: [&str; 16] = ["", "R", "+", "HOME", "-", "L", "down", "right",
    "up", "left", "ZR", "X", "A", "Y", "B", "ZL"];
const NUNCHUCK: [&str; 2] = ["Z", "C"];

#[no_mangle]
pub extern "C" fn main(_argc: i32, _argv: *const *const u8) -> i32 {
    loop {
        let mut buf = [0u8; 160];
        let fd = open("/dev/wii", O_RDONLY) as i32;
        let n = if fd < 0 { 0 } else { read(fd, &mut buf).max(0) as usize };
        close(fd);
        let text = core::str::from_utf8(&buf[..n]).unwrap_or("");
        let mut words = text.lines().next().unwrap_or("").split_whitespace();
        let kind = words.next().unwrap_or("no /dev/wii");
        let mut bytes = [0u8; 14];
        let mut len = 0;
        for (byte, word) in bytes.iter_mut().zip(words) {
            *byte = u8::from_str_radix(word, 16).unwrap_or(0);
            len += 1;
        }
        print!("\r{kind}  ");
        let report = &bytes[6..];
        for byte in bytes[..len].iter().skip(6) {
            print!("{byte:02x} ");
        }
        let (held, names) = match kind {
            "classic" => {
                print!(" left {} {}  right {} {}  ", report[0], report[2], report[1], report[3]);
                (!u16::from_le_bytes([report[6], report[7]]), &CLASSIC[..])
            }
            "nunchuck" => {
                print!(" stick {} {}  ", report[0], report[1]);
                (!(report[5] as u16), &NUNCHUCK[..])
            }
            "nothing" | "unknown" => (0, &[][..]),
            _ => {
                println!();
                return 1;
            }
        };
        for (i, name) in names.iter().enumerate() {
            if held >> i & 1 != 0 && !name.is_empty() {
                print!("{name} ");
            }
        }
        print!("\x1b[K");
        sleep_ms(30);
    }
}
