// SPDX-License-Identifier: GPL-3.0-or-later
//! ping [-c COUNT] HOST: whether a machine answers, and how fast.
#![no_std]
#![no_main]

use libc::{address, arg, bind, connect, getpid, network_error, println, read, resolve,
    setsockopt_timeout, sleep_ms, socket, uptime_ms, write};

const DATA: usize = 56;

fn checksum(bytes: &[u8]) -> u16 {
    let mut sum: u32 = bytes.chunks(2)
        .map(|pair| (pair[0] as u32) << 8 | *pair.get(1).unwrap_or(&0) as u32)
        .sum();
    while sum >> 16 != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !sum as u16
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    let word = |i: i32| if i < argc { unsafe { arg(argv, i) } } else { "" };
    let (count, host) = if word(1) == "-c" { (word(2).parse().unwrap_or(0), word(3)) } else { (4u16, word(1)) };
    if host.is_empty() || count == 0 {
        println!("usage: ping [-c COUNT] HOST");
        return 2;
    }
    let ip = match resolve(host) {
        Ok(ip) => ip,
        Err(e) => {
            println!("ping: {}: {}", host, network_error(e));
            return 1;
        }
    };
    let ident = getpid() as u16;
    let fd = socket(2, 3, 1);
    let ready = if fd < 0 { fd } else {
        match bind(fd as i32, &address([0; 4], ident)) {
            0 => connect(fd as i32, &address(ip, 0)),
            error => error,
        }
    };
    if ready < 0 {
        println!("ping: {}", network_error(ready));
        return 1;
    }
    let fd = fd as i32;
    println!("ping {} ({}.{}.{}.{}), {} bytes", host, ip[0], ip[1], ip[2], ip[3], DATA);
    let (mut sent, mut got, mut least, mut most, mut total) = (0, 0, usize::MAX, 0, 0);
    for number in 0..count {
        let mut packet = [0u8; 8 + DATA];
        packet[0] = 8;
        packet[4..6].copy_from_slice(&ident.to_be_bytes());
        packet[6..8].copy_from_slice(&number.to_be_bytes());
        packet[8..].iter_mut().enumerate().for_each(|(i, b)| *b = i as u8);
        let sum = checksum(&packet);
        packet[2..4].copy_from_slice(&sum.to_be_bytes());
        let start = uptime_ms();
        let result = write(fd, &packet);
        if result < 0 {
            println!("ping: {}", network_error(result));
            return 1;
        }
        sent += 1;
        let mut reply = [0u8; 256];
        loop {
            let gone = uptime_ms() - start;
            if gone >= 1000 {
                println!("{}: no answer", number + 1);
                break;
            }
            setsockopt_timeout(fd, (1000 - gone) as u32);
            let n = read(fd, &mut reply);
            if n == -4 {
                return 130;
            }
            // A late one to an earlier packet does not count.
            if n < packet.len() as isize || reply[0] != 0 || reply[4..packet.len()] != packet[4..] {
                continue;
            }
            let ms = uptime_ms() - start;
            println!("{}: {} ms", number + 1, ms);
            got += 1;
            least = least.min(ms);
            most = most.max(ms);
            total += ms;
            break;
        }
        let gone = uptime_ms() - start;
        if number + 1 < count && gone < 1000 {
            sleep_ms(1000 - gone);
        }
    }
    if got > 0 {
        println!("{} of {} answered; {} to {} ms, {} on average", got, sent, least, most, total / got);
    } else {
        println!("none of {} answered", sent);
    }
    (got == 0) as i32
}
