// SPDX-License-Identifier: GPL-3.0-or-later
//! echod PORT [CONNECTIONS]: take connections, one after another, and send back
//! what comes. For testing the network; it ends after that many, or by Ctrl-C.
#![no_std]
#![no_main]

use libc::{accept, address, arg, bind, close, listen, network_error, println, read, socket, write};

const WAITING: i32 = 4;

fn failed(error: isize) -> i32 {
    println!("echod: {}", if error == -16 { "something listens there already" } else { network_error(error) });
    1
}

/// Returns the bytes sent back.
fn serve(fd: i32) -> usize {
    let mut bytes = [0u8; 4096];
    let mut total = 0;
    loop {
        let n = read(fd, &mut bytes);
        if n <= 0 {
            return total;
        }
        let mut done = 0;
        while done < n as usize {
            let sent = write(fd, &bytes[done..n as usize]);
            if sent <= 0 {
                return total;
            }
            done += sent as usize;
        }
        total += done;
    }
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    let number = |i: i32| if i < argc { unsafe { arg(argv, i) }.parse().unwrap_or(0) } else { 0usize };
    let (port, most) = (number(1), number(2));
    if !(1..=65535).contains(&port) || argc > 3 || (argc == 3 && most == 0) {
        println!("usage: echod PORT [CONNECTIONS]");
        return 2;
    }
    let fd = socket(2, 1, 0);
    if fd < 0 {
        return failed(fd);
    }
    let fd = fd as i32;
    let ready = match bind(fd, &address([0; 4], port as u16)) {
        0 => listen(fd, WAITING),
        error => error,
    };
    if ready < 0 {
        return failed(ready);
    }
    println!("echod: listening on {}", port);
    let (mut taken, mut total) = (0, 0);
    while most == 0 || taken < most {
        let mut from = address([0; 4], 0);
        let peer = accept(fd, &mut from);
        if peer < 0 {
            return failed(peer);
        }
        total += serve(peer as i32);
        close(peer as i32);
        taken += 1;
    }
    println!("echod: {} connections, {} bytes", taken, total);
    0
}
