// SPDX-License-Identifier: GPL-3.0-or-later
//! core: give the FPGA to another core, from a file that tools/core_file.py made.
//! The system is back when RECONFIG is pressed, or the power has been away.
#![no_std]
#![no_main]

use libc::{arg, close, getcwd, open, println, write, O_WRONLY};

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    let mut path = [0u8; 256];
    let mut len = 0;
    let mut add = |bytes: &[u8]| {
        let fits = len + bytes.len() <= path.len();
        if fits {
            path[len..len + bytes.len()].copy_from_slice(bytes);
            len += bytes.len();
        }
        fits
    };
    let fits = match argc {
        2 => {
            let file = unsafe { arg(argv, 1) };
            let mut here = [0u8; 256];
            let n = getcwd(&mut here).max(0) as usize;
            let here = here[..n.min(256)].split(|&b| b == 0).next().unwrap_or(b"/");
            (file.starts_with('/') || (add(here) && add(b"/"))) && add(file.as_bytes())
        }
        _ => {
            println!("usage: core FILE");
            return 2;
        }
    };
    let fd = open("/dev/core", O_WRONLY) as i32;
    if !fits || fd < 0 {
        println!("core: {}", if fits { "only root can" } else { "the name is too long" });
        return 1;
    }
    let done = write(fd, &path[..len]);
    close(fd);
    if done < 0 {
        println!("core: {}", match -done {
            2 => "no such file",
            _ => "not done. It takes a whole core file on the card, and the board on a wall supply",
        });
        return 1;
    }
    0
}
