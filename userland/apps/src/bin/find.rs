#![no_std]
#![no_main]

extern crate alloc;

use alloc::{collections::VecDeque, format, string::String};
use libc::{arg, lstat, println, Directory, StatBuf};

fn pattern_matches(name: &str, pattern: &str) -> bool {
    if pattern.is_empty() {
        return true;
    }
    if pattern.starts_with('*') {
        let suffix = &pattern[1..];
        name.ends_with(suffix)
    } else if pattern.ends_with('*') {
        let prefix = &pattern[..pattern.len() - 1];
        name.starts_with(prefix)
    } else {
        name == pattern
    }
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    let mut root = ".";
    let mut pattern = "";
    let mut i = 1;

    while i < argc {
        let a = unsafe { arg(argv, i) };
        if a == "-name" && i + 1 < argc {
            i += 1;
            pattern = unsafe { arg(argv, i) };
        } else if !a.starts_with('-') {
            root = a;
        }
        i += 1;
    }

    let mut st = StatBuf::zeroed();
    if lstat(root, &mut st) < 0 {
        println!("find: '{}': No such file or directory", root);
        return 1;
    }
    if pattern_matches(root, pattern) {
        println!("{}", root);
    }

    let mut status = 0;
    let mut waiting = VecDeque::new();
    if st.kind == 2 {
        waiting.push_back(String::from(root));
    }
    while let Some(dir) = waiting.pop_front() {
        let Ok(directory) = Directory::read(&dir) else {
            println!("find: cannot read '{}'", dir);
            status = 1;
            continue;
        };
        for (kind, name) in directory.entries() {
            let path = format!("{}/{}", dir.trim_end_matches('/'), name);
            if pattern_matches(name, pattern) {
                println!("{}", path);
            }
            if kind == 2 {
                waiting.push_back(path);
            }
        }
    }
    status
}
