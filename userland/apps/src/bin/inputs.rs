// SPDX-License-Identifier: GPL-3.0-or-later
//! inputs: show the mouse and the gamepads as they move, until Ctrl-C.
#![no_std]
#![no_main]

use libc::{close, open, print, read, sleep_ms};

const O_RDONLY: u32 = 1;
const BUTTONS: [&str; 14] =
    ["B", "A", "Y", "X", "L", "R", "ZL", "ZR", "-", "+", "L3", "R3", "HOME", "CAPTURE"];
const HAT: [&str; 8] =
    ["up", "up-right", "right", "down-right", "down", "down-left", "left", "up-left"];

fn read_file<'a>(path: &str, buf: &'a mut [u8]) -> &'a str {
    let fd = open(path, O_RDONLY) as i32;
    let n = if fd < 0 { 0 } else { read(fd, buf).max(0) as usize };
    close(fd);
    core::str::from_utf8(&buf[..n]).unwrap_or("")
}

#[no_mangle]
pub extern "C" fn main(_argc: i32, _argv: *const *const u8) -> i32 {
    let (mut x, mut y, mut wheel, mut clicks) = (0, 0, 0, [0; 3]);
    let mut first = true;
    loop {
        let (mut mouse, mut pads) = ([0u8; 80], [0u8; 240]);
        let mouse = read_file("/dev/mouse", &mut mouse);
        let pads = read_file("/dev/gamepad", &mut pads);
        let mut n = mouse.split_whitespace().map(|s| s.parse::<i32>().unwrap_or(0));
        let mut next = || n.next().unwrap_or(0);
        let (held, pressed) = (next(), next());
        x += next();
        y += next();
        wheel += next();
        for (i, count) in clicks.iter_mut().enumerate() {
            *count += pressed >> i & 1;
        }
        if !first {
            print!("\x1b[4A");
        }
        first = false;
        print!("\rmouse  x {x}  y {y}  wheel {wheel}  clicks {} {} {}", clicks[0], clicks[1], clicks[2]);
        for (i, name) in ["left", "right", "middle"].iter().enumerate() {
            if held >> i & 1 != 0 {
                print!("  {name}");
            }
        }
        print!("\x1b[K\n");
        for (i, line) in pads.lines().enumerate() {
            print!("\r{}  ", ["pad 1", "pad 2", "wired"].get(i).unwrap_or(&"pad"));
            let mut words = line.split_whitespace();
            let first = words.next().unwrap_or("off");
            if first == "off" {
                print!("off\x1b[K\n");
                continue;
            }
            let buttons = u32::from_str_radix(first, 16).unwrap_or(0);
            let hat = words.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(8);
            // From -100 to 100.
            for name in ["left", "", "right", ""] {
                let at = words.next().and_then(|s| s.parse::<i32>().ok()).unwrap_or(32768);
                if !name.is_empty() {
                    print!("{name}");
                }
                print!(" {:4}  ", (at - 32768) * 100 / 32767);
            }
            if let Some(way) = HAT.get(hat) {
                print!("{way} ");
            }
            for (i, name) in BUTTONS.iter().enumerate() {
                if buttons >> i & 1 != 0 {
                    print!("{name} ");
                }
            }
            print!("\x1b[K\n");
        }
        sleep_ms(30);
    }
}
