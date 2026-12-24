#![no_std]
#![no_main]

extern crate alloc;

use alloc::{collections::VecDeque, vec::Vec};
use libc::{arg, close, open, println, read, write};

const O_RDONLY: u32 = 1;
const STDIN: i32 = 0;
const STDOUT: i32 = 1;

fn run_tail(fd: i32, n_lines: usize) {
    // The last lines seen, the newest perhaps unfinished.
    let mut kept: VecDeque<Vec<u8>> = VecDeque::new();
    let mut line_open = false;
    let mut buf = [0u8; 4096];
    loop {
        let n = read(fd, &mut buf);
        if n <= 0 {
            break;
        }
        for part in buf[..n as usize].split_inclusive(|&b| b == b'\n') {
            if !line_open {
                kept.push_back(Vec::new());
                if kept.len() > n_lines {
                    kept.pop_front();
                }
            }
            if let Some(line) = kept.back_mut() {
                line.extend_from_slice(part);
            }
            line_open = !part.ends_with(b"\n");
        }
    }
    for line in kept {
        let _ = write(STDOUT, &line);
    }
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    let mut max_lines = 10usize;
    let mut file_start = 1;

    if argc > 1 {
        let first = unsafe { arg(argv, 1) };
        if first.starts_with("-n") {
            if first.len() > 2 {
                if let Ok(n) = parse_usize(&first[2..]) {
                    max_lines = n;
                    file_start = 2;
                }
            } else if argc > 2 {
                let second = unsafe { arg(argv, 2) };
                if let Ok(n) = parse_usize(second) {
                    max_lines = n;
                    file_start = 3;
                }
            }
        }
    }

    if file_start >= argc {
        run_tail(STDIN, max_lines);
        return 0;
    }

    for i in file_start..argc {
        let path = unsafe { arg(argv, i) };
        let fd = open(path, O_RDONLY);
        if fd < 0 {
            println!("tail: cannot open '{}'", path);
            continue;
        }
        run_tail(fd as i32, max_lines);
        let _ = close(fd as i32);
    }
    0
}

fn parse_usize(s: &str) -> Result<usize, ()> {
    let mut val = 0usize;
    for b in s.bytes() {
        if b >= b'0' && b <= b'9' {
            val = val * 10 + (b - b'0') as usize;
        } else {
            return Err(());
        }
    }
    Ok(val)
}
