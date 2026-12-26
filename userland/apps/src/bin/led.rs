// SPDX-License-Identifier: GPL-3.0-or-later
//! led: the board's status LED. `led` shows its colour, `led COLOUR` sets it.
#![no_std]
#![no_main]

use libc::{arg, close, open, print, println, read, write, O_RDONLY, O_WRONLY};

const NAMES: &[(&str, &str)] = &[
    ("red", "ff0000"), ("orange", "ff8000"), ("yellow", "ffff00"), ("green", "00ff00"),
    ("cyan", "00ffff"), ("blue", "0000ff"), ("purple", "8000ff"), ("magenta", "ff00ff"),
    ("white", "ffffff"), ("dim", "404040"), ("off", "000000"),
];

fn usage() -> i32 {
    print!("usage: led [COLOUR]\nCOLOUR is six hex digits, red, green and blue, or one of");
    NAMES.iter().for_each(|(name, _)| print!(" {name}"));
    println!();
    2
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    if argc > 2 {
        return usage();
    }
    let fd = open("/dev/led", if argc == 2 { O_WRONLY } else { O_RDONLY }) as i32;
    let done = if argc == 2 {
        let asked = unsafe { arg(argv, 1) };
        let colour = NAMES.iter().find(|(name, _)| *name == asked).map_or(asked, |(_, hex)| hex);
        if colour.len() != 6 || !colour.bytes().all(|b| b.is_ascii_hexdigit()) {
            return usage();
        }
        write(fd, colour.as_bytes())
    } else {
        let mut buf = [0u8; 16];
        let n = read(fd, &mut buf);
        if let Some(hex) = usize::try_from(n).ok().and_then(|n| core::str::from_utf8(&buf[..n]).ok()) {
            let hex = hex.trim();
            match NAMES.iter().find(|(_, h)| *h == hex) {
                Some((name, _)) => println!("{hex} {name}"),
                None => println!("{hex}"),
            }
        }
        n
    };
    close(fd);
    if done < 0 {
        println!("led: this core cannot control the LED");
        return 1;
    }
    0
}
