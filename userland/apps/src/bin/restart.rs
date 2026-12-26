// SPDX-License-Identifier: GPL-3.0-or-later
//! restart: start the kernel on the card again. `restart FILE` tries the kernel in
//! FILE, once: the next start is the card's kernel again.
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
        1 => add(b"card"),
        2 => {
            let file = unsafe { arg(argv, 1) };
            let mut here = [0u8; 256];
            let n = getcwd(&mut here).max(0) as usize;
            let here = here[..n.min(256)].split(|&b| b == 0).next().unwrap_or(b"/");
            (file.starts_with('/') || (add(here) && add(b"/"))) && add(file.as_bytes())
        }
        _ => {
            println!("usage: restart [KERNEL]");
            return 2;
        }
    };
    let fd = open("/dev/restart", O_WRONLY) as i32;
    if !fits || fd < 0 {
        println!("restart: {}", if fits { "only root can" } else { "the name is too long" });
        return 1;
    }
    let done = write(fd, &path[..len]);
    close(fd);
    if done < 0 {
        println!("restart: this is not a whole kernel file, or only root can");
        return 1;
    }
    0
}
