#![no_std]
#![no_main]

use libc::{arg, close, open, print, println, read};

const O_RDONLY: u32 = 1;
const STDIN: i32 = 0;

struct Counts {
    lines: usize,
    words: usize,
    bytes: usize,
}

fn count_fd(fd: i32) -> Result<Counts, ()> {
    let mut buf = [0u8; 4096];
    let mut lines = 0;
    let mut words = 0;
    let mut bytes = 0;
    let mut in_word = false;

    loop {
        let n = read(fd, &mut buf);
        if n < 0 {
            return Err(());
        }
        if n == 0 {
            break;
        }
        let len = n as usize;
        bytes += len;
        for i in 0..len {
            let c = buf[i];
            if c == b'\n' {
                lines += 1;
            }
            if c == b' ' || c == b'\t' || c == b'\n' || c == b'\r' {
                in_word = false;
            } else if !in_word {
                in_word = true;
                words += 1;
            }
        }
    }
    Ok(Counts { lines, words, bytes })
}

/// The counts asked for, in wc's fixed order.
fn show(c: &Counts, flags: [bool; 3], name: &str) {
    for (on, n) in flags.into_iter().zip([c.lines, c.words, c.bytes]) {
        if on {
            print!("{:>8} ", n);
        }
    }
    println!("{}", name);
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    let mut flags = [false; 3];
    let mut first = 1;
    while first < argc {
        let Some(letters) = unsafe { arg(argv, first) }.strip_prefix('-') else { break };
        for letter in letters.bytes() {
            match b"lwc".iter().position(|&l| l == letter) {
                Some(i) => flags[i] = true,
                None => {
                    println!("usage: wc [-lwc] [FILE]...");
                    return 2;
                }
            }
        }
        first += 1;
    }
    if flags == [false; 3] {
        flags = [true; 3];
    }

    if first >= argc {
        return match count_fd(STDIN) {
            Ok(c) => {
                show(&c, flags, "");
                0
            }
            Err(()) => {
                println!("wc: read error on stdin");
                1
            }
        };
    }

    let mut tot = Counts { lines: 0, words: 0, bytes: 0 };
    let mut status = 0;
    for i in first..argc {
        let path = unsafe { arg(argv, i) };
        let fd = open(path, O_RDONLY);
        if fd < 0 {
            println!("wc: cannot open '{}'", path);
            status = 1;
            continue;
        }
        match count_fd(fd as i32) {
            Ok(c) => {
                show(&c, flags, path);
                tot.lines += c.lines;
                tot.words += c.words;
                tot.bytes += c.bytes;
            }
            Err(_) => {
                println!("wc: error reading '{}'", path);
                status = 1;
            }
        }
        let _ = close(fd as i32);
    }

    if argc - first > 1 {
        show(&tot, flags, "total");
    }
    status
}
