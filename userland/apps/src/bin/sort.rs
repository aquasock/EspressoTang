#![no_std]
#![no_main]

extern crate alloc;

use alloc::vec::Vec;
use libc::{arg, close, open, println, read, write};

const O_RDONLY: u32 = 1;

fn number(line: &[u8]) -> i64 {
    let s = line.trim_ascii_start();
    let (sign, digits) = match s.first() {
        Some(b'-') => (-1, &s[1..]),
        Some(b'+') => (1, &s[1..]),
        _ => (1, s),
    };
    let digits = digits.iter().take_while(|b| b.is_ascii_digit());
    sign * digits.fold(0i64, |n, b| n.saturating_mul(10).saturating_add((b - b'0') as i64))
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    let mut reverse = false;
    let mut numeric = false;
    let mut file_idx = 0;

    for i in 1..argc {
        let a = unsafe { arg(argv, i) };
        if a == "-r" {
            reverse = true;
        } else if a == "-n" {
            numeric = true;
        } else if a == "-rn" || a == "-nr" {
            reverse = true;
            numeric = true;
        } else if a == "-h" || a == "--help" {
            println!("usage: sort [-r] [-n] [FILE]");
            println!("Sort lines of text files or standard input");
            println!("  -r  Reverse the result of comparisons");
            println!("  -n  Compare according to string numerical value");
            return 0;
        } else if !a.starts_with('-') && file_idx == 0 {
            file_idx = i;
        }
    }

    let fd = if file_idx > 0 {
        let path = unsafe { arg(argv, file_idx) };
        let f = open(path, O_RDONLY);
        if f < 0 {
            println!("sort: cannot open '{}'", path);
            return 2;
        }
        f as i32
    } else {
        0 // stdin
    };

    let mut text = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = read(fd, &mut chunk);
        if n <= 0 {
            break;
        }
        text.extend_from_slice(&chunk[..n as usize]);
    }
    if fd > 0 {
        close(fd);
    }

    let text = text.strip_suffix(b"\n").unwrap_or(&text);
    let mut lines: Vec<&[u8]> = Vec::new();
    if !text.is_empty() {
        lines.extend(text.split(|&b| b == b'\n'));
    }
    lines.sort_by(|a, b| {
        let (a, b) = if reverse { (b, a) } else { (a, b) };
        if numeric { number(a).cmp(&number(b)) } else { a.cmp(b) }
    });

    let mut out = Vec::with_capacity(text.len() + 1);
    for line in lines {
        out.extend_from_slice(line);
        out.push(b'\n');
    }
    let mut rest = &out[..];
    while !rest.is_empty() {
        let n = write(1, rest);
        if n <= 0 {
            return 2;
        }
        rest = &rest[n as usize..];
    }
    0
}
