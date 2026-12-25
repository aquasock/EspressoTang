// SPDX-License-Identifier: GPL-3.0-or-later
//! nc HOST PORT: connect, send what comes in unless that is the keyboard, and
//! show what comes back until the other side closes.
#![no_std]
#![no_main]

use libc::{address, arg, connect, ioctl, network_error, println, read, resolve, socket, write};

const TC_ISATTY: u32 = 0x7004;

fn failed(error: isize) -> i32 {
    println!("nc: {}", network_error(error));
    1
}

fn write_all(fd: i32, mut bytes: &[u8]) -> isize {
    while !bytes.is_empty() {
        let n = write(fd, bytes);
        if n < 0 {
            return n;
        }
        bytes = &bytes[n as usize..];
    }
    0
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    let port = if argc == 3 { unsafe { arg(argv, 2) }.parse().unwrap_or(0u16) } else { 0 };
    if port == 0 {
        println!("usage: nc HOST PORT");
        return 2;
    }
    let ip = match resolve(unsafe { arg(argv, 1) }) {
        Ok(ip) => ip,
        Err(e) => return failed(e),
    };
    let fd = socket(2, 1, 0) as i32;
    if fd < 0 {
        return failed(fd as isize);
    }
    let result = connect(fd, &address(ip, port));
    if result < 0 {
        return failed(result);
    }
    let mut bytes = [0u8; 4096];
    if ioctl(0, TC_ISATTY, 0) != 1 {
        loop {
            let n = read(0, &mut bytes);
            if n <= 0 {
                break;
            }
            let result = write_all(fd, &bytes[..n as usize]);
            if result < 0 {
                return failed(result);
            }
        }
    }
    loop {
        let n = read(fd, &mut bytes);
        if n < 0 {
            return failed(n);
        }
        if n == 0 || write_all(1, &bytes[..n as usize]) < 0 {
            return 0;
        }
    }
}
