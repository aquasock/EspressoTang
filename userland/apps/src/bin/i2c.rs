// SPDX-License-Identifier: GPL-3.0-or-later
//! i2c: how the bus on the USB-A port is. `i2c test SECONDS` reads the clock
//! without a pause meanwhile, and says how often it was wrong. `i2c scan` lists
//! the addresses that answer.
#![no_std]
#![no_main]

use libc::{arg, close, open, print, println, read, uptime_ms, O_RDONLY};

fn contents<'a>(path: &str, buf: &'a mut [u8]) -> Option<&'a str> {
    let fd = open(path, O_RDONLY) as i32;
    if fd < 0 {
        return None;
    }
    let n = read(fd, buf);
    close(fd);
    core::str::from_utf8(&buf[..usize::try_from(n).ok()?]).ok()
}

fn clock() -> Option<i64> {
    contents("/dev/rtc", &mut [0; 32])?.trim().parse().ok()
}

fn test(seconds: u64) -> i32 {
    let Some(first) = clock() else {
        println!("i2c: the clock cannot be read");
        return 1;
    };
    let (start, mut reads, mut failed, mut wrong) = (uptime_ms() as u64, 0, 0, 0);
    loop {
        let before = (uptime_ms() as u64 - start) as i64;
        if before >= seconds as i64 * 1000 {
            break;
        }
        let now = clock();
        let after = (uptime_ms() as u64 - start) as i64;
        reads += 1;
        match now {
            None => failed += 1,
            // It was anywhere in its second at the first reading.
            Some(now) if now - first < before / 1000 || now - first > after / 1000 + 1 => {
                wrong += 1;
                if wrong <= 5 {
                    println!("{} s after {before} ms", now - first);
                }
            }
            Some(_) => {}
        }
    }
    println!("clock: {reads} reads, {failed} failed, {wrong} wrong");
    (failed + wrong != 0) as i32
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    let word = |i| if i < argc { unsafe { arg(argv, i) } } else { "" };
    let mut code = 0;
    match (argc, word(1), word(2).parse()) {
        (1, ..) => {}
        (2, "scan", _) => {
            let mut buf = [0; 1024];
            return match contents("/dev/i2cscan", &mut buf) {
                Some("") => {
                    println!("nothing answers");
                    1
                }
                Some(found) => {
                    print!("{found}");
                    0
                }
                None => {
                    println!("i2c: the bus cannot be read");
                    1
                }
            };
        }
        (3, "test", Ok(seconds)) => code = test(seconds),
        _ => {
            println!("usage: i2c [scan | test SECONDS]");
            return 2;
        }
    }
    for path in ["/dev/i2c", "/dev/wii"] {
        print!("{}", contents(path, &mut [0; 256]).unwrap_or(""));
    }
    code
}
