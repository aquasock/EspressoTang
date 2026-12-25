// SPDX-License-Identifier: GPL-3.0-or-later
//! wifi: join a network. The BL616 does that and keeps the network and its
//! password (bl616/src/wifi.c); the kernel then gets an address by itself.
#![no_std]
#![no_main]

use libc::{arg, close, ioctl, open, print, println, read, set_raw, sleep_ms, uptime_ms, write};

const O_RDWR: u32 = 3;
const CODE: u32 = 0x7101;
const TC_ISATTY: u32 = 0x7004;
const ADDRESS_MS: usize = 20_000;
/// The BL616's answer when Bluetooth has the radio: it counts from the next power-up on.
const KEPT: i32 = 3;

/// Have the BL616 run one and show what it says.
fn run(command: &[u8]) -> i32 {
    let fd = open("/dev/bluetooth", O_RDWR) as i32;
    if fd < 0 || write(fd, command) < 0 {
        println!("wifi: no radio. It is there when the board starts from a wall supply, not from a PC.");
        return 1;
    }
    let mut text = [0u8; 512];
    loop {
        let n = read(fd, &mut text);
        if n <= 0 {
            break;
        }
        write(1, &text[..n as usize]);
    }
    ioctl(fd, CODE, 0) as i32
}

struct Line {
    bytes: [u8; 239],
    len: usize,
}

impl Line {
    fn add(&mut self, bytes: &[u8]) {
        self.bytes[self.len..self.len + bytes.len()].copy_from_slice(bytes);
        self.len += bytes.len();
    }

    /// In hex: a name may have spaces in it, and anything else.
    fn add_hex(&mut self, bytes: &[u8]) {
        const DIGITS: &[u8] = b"0123456789abcdef";
        self.add(b" ");
        for b in bytes {
            self.add(&[DIGITS[*b as usize >> 4], DIGITS[*b as usize & 15]]);
        }
    }
}

/// Read one without showing it. Returns its length, or None if it was given up.
fn password(out: &mut [u8; 64]) -> Option<usize> {
    print!("Password, or just Enter for none: ");
    set_raw(0, true);
    let mut len = 0usize;
    let mut byte = [0u8];
    let done = loop {
        if read(0, &mut byte) != 1 {
            break None;
        }
        match byte[0] {
            b'\r' | b'\n' => break Some(len),
            0x08 | 0x7f => len = len.saturating_sub(1),
            0x15 => len = 0,
            0x20.. if len < out.len() => {
                out[len] = byte[0];
                len += 1;
            }
            _ => {}
        }
    };
    set_raw(0, false);
    println!();
    done
}

/// What the kernel has, without the packet counts unless asked.
fn show_address(all: bool) -> bool {
    let fd = open("/dev/net", 1) as i32;
    let mut text = [0u8; 512];
    let n = read(fd, &mut text).max(0) as usize;
    close(fd);
    let text = core::str::from_utf8(&text[..n]).unwrap_or("");
    let has = text.starts_with("address: ") && !text.starts_with("address: none");
    if all || has {
        text.lines().filter(|line| all || !line.starts_with("packets")).for_each(|line| println!("{}", line));
    }
    has
}

fn wait_for_address() -> i32 {
    let start = uptime_ms();
    while uptime_ms() - start < ADDRESS_MS {
        if show_address(false) {
            return 0;
        }
        sleep_ms(200);
    }
    println!("wifi: joined, but the network gave no address");
    1
}

fn join(name: &str) -> i32 {
    if name.is_empty() || name.len() > 32 {
        println!("wifi: a name has 1 to 32 characters");
        return 2;
    }
    if ioctl(0, TC_ISATTY, 0) != 1 {
        println!("wifi: the password is typed, not piped");
        return 2;
    }
    let mut secret = [0u8; 64];
    let Some(len) = password(&mut secret) else { return 130 };
    if len != 0 && len < 8 {
        println!("wifi: a password has at least 8 characters");
        return 2;
    }
    let mut line = Line { bytes: [0; 239], len: 0 };
    line.add(b"wifi join");
    line.add_hex(name.as_bytes());
    if len > 0 {
        line.add_hex(&secret[..len]);
    }
    match run(&line.bytes[..line.len]) {
        0 => wait_for_address(),
        KEPT => 0,
        code => code,
    }
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    let word = |i: i32| if i < argc { unsafe { arg(argv, i) } } else { "" };
    match (word(1), argc) {
        ("" | "status", 0..=2) => {
            let code = run(b"wifi status");
            show_address(true);
            code
        }
        ("scan", 2) => run(b"wifi scan"),
        ("join", 3) => join(word(2)),
        ("on", 2) => match run(b"wifi on") {
            0 => wait_for_address(),
            KEPT => 0,
            code => code,
        },
        ("off", 2) => run(b"wifi off"),
        ("forget", 2) => run(b"wifi forget"),
        ("country", 2) => run(b"wifi country"),
        ("country", 3) if word(2).len() == 2 => {
            let code = word(2).as_bytes();
            let mut line = *b"wifi country __";
            line[13] = code[0].to_ascii_uppercase();
            line[14] = code[1].to_ascii_uppercase();
            run(&line)
        }
        _ => {
            println!("wifi               how it is");
            println!("wifi scan          networks in range");
            println!("wifi join NAME     keep one, and join it if Wi-Fi has the radio; asks for the password");
            println!("wifi on | off      after a power cycle: Wi-Fi and no Bluetooth, or Bluetooth again");
            println!("wifi forget        and its password");
            println!("wifi country [CC]  whose radio rules to keep to; US unless set");
            2
        }
    }
}
