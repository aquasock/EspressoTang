// SPDX-License-Identifier: GPL-3.0-or-later
//! bt: Bluetooth. The BL616 runs the commands (bl616/src/command.c); this gives
//! it one and shows what it says.
#![no_std]
#![no_main]

use libc::{arg, ioctl, open, println, read, write};

const O_RDWR: u32 = 3;
const BT_CODE: u32 = 0x7101;

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    let mut line = [0u8; 200];
    let mut len = 0;
    for i in 1..argc {
        let word = unsafe { arg(argv, i) }.as_bytes();
        if len + word.len() + 1 > line.len() {
            println!("bt: too long");
            return 2;
        }
        line[len..len + word.len()].copy_from_slice(word);
        line[len + word.len()] = b' ';
        len += word.len() + 1;
    }
    if len == 0 {
        line[..6].copy_from_slice(b"status");
        len = 6;
    }
    let fd = open("/dev/bluetooth", O_RDWR) as i32;
    if fd < 0 || write(fd, &line[..len]) < 0 {
        println!("bt: no radio. It is there when the board starts from a wall supply, not from a PC.");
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
    ioctl(fd, BT_CODE, 0) as i32
}
