// SPDX-License-Identifier: GPL-3.0-or-later
//! The kernel's program loader on the PC: `cargo run --release` here, after
//! `make`. Every program of the build must load as its headers say, and no
//! damaged one may stop the loader or have it take more than it should.
#![allow(dead_code, unused_imports, unused_macros)]

extern crate alloc;

#[macro_use]
#[path = "../../../kernel/src/prelude.rs"]
mod prelude;

mod vfs {
    use crate::prelude::*;
    use std::cell::{Cell, RefCell};

    pub type Fd = i32;
    pub struct OpenFlags;
    impl OpenFlags {
        pub const RDONLY: OpenFlags = OpenFlags;
    }
    pub enum SeekFrom {
        Start(u64),
        End(i64),
    }
    thread_local! {
        pub static FILE: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
        /// What `seek` calls the file's length, if not the truth.
        pub static LENGTH: Cell<Option<u64>> = const { Cell::new(None) };
        pub static OPEN: Cell<i32> = const { Cell::new(0) };
        pub static MOVED: Cell<usize> = const { Cell::new(0) };
        static AT: Cell<u64> = const { Cell::new(0) };
    }
    pub fn open(_: &str, _: OpenFlags) -> KResult<Fd> {
        OPEN.set(OPEN.get() + 1);
        Ok(3)
    }
    pub fn close(_: Fd) -> KResult<()> {
        OPEN.set(OPEN.get() - 1);
        Ok(())
    }
    pub fn seek(_: Fd, to: SeekFrom) -> KResult<u64> {
        AT.set(match to {
            SeekFrom::Start(at) => at,
            SeekFrom::End(_) => LENGTH.get().unwrap_or(FILE.with_borrow(|f| f.len() as u64)),
        });
        Ok(AT.get())
    }
    pub fn read(_: Fd, buf: &mut [u8]) -> KResult<usize> {
        FILE.with_borrow(|file| {
            let from = file.get(AT.get() as usize..).unwrap_or(&[]);
            let n = buf.len().min(from.len()).min(5000);
            buf[..n].copy_from_slice(&from[..n]);
            AT.set(AT.get() + n as u64);
            MOVED.set(MOVED.get() + n);
            Ok(n)
        })
    }
}

#[path = "../../../kernel/src/fs/elf.rs"]
pub mod elf;
#[path = "../../../kernel/src/fs/exec_args.rs"]
pub mod exec_args;
mod fs {
    pub use crate::{elf, exec_args};
}

use prelude::*;

fn load(file: &[u8]) -> KResult<usize> {
    vfs::FILE.set(file.to_vec());
    vfs::MOVED.set(0);
    let loaded = fs::elf::load("x", &["x", "argument"], &["A=b"]);
    assert_eq!(vfs::OPEN.get(), 0, "left open");
    let loaded = loaded?;
    let end = loaded.image.end_of(loaded.entry).expect("an entry in the image");
    assert_eq!(loaded.image.end_of(loaded.args), Some(end));
    Ok(end)
}

fn put(file: &[u8], at: usize, value: u32) -> Vec<u8> {
    let mut file = file.to_vec();
    file[at..at + 4].copy_from_slice(&value.to_le_bytes());
    file
}

fn main() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../build/bin");
    let mut programs: Vec<_> = std::fs::read_dir(dir).expect("run make").map(|e| e.unwrap().path()).collect();
    programs.sort();
    for path in &programs {
        load(&std::fs::read(path).unwrap()).unwrap_or_else(|e| panic!("{path:?}: {e:?}"));
    }
    println!("{} programs load", programs.len());

    let good = std::fs::read(format!("{dir}/sh")).unwrap();
    let word = |at: usize| u32::from_le_bytes(good[at..at + 4].try_into().unwrap());
    // The fields of the first entry of the table, which is the code's.
    let (entry, table) = (24, word(28) as usize);
    let (offset, address, in_file, in_memory, flags) = (table + 4, table + 8, table + 16, table + 20, table + 24);
    let bad = [
        ("an empty file", vec![]),
        ("a header cut short", good[..40].to_vec()),
        ("a program cut short", good[..good.len() / 2].to_vec()),
        ("another machine's", put(&good, 16, 62 << 16 | 3)),
        ("a table past the end", put(&good, 28, good.len() as u32)),
        ("a table past everything", put(&good, 28, u32::MAX)),
        ("too long a table", put(&good, 42, 32 | 1000 << 16)),
        ("no table", put(&good, 42, 32)),
        ("more in the file than in memory", put(&good, in_memory, word(in_file) - 1)),
        ("a piece past the end", put(&good, offset, good.len() as u32 - 100)),
        ("a piece past everything", put(&good, offset, u32::MAX)),
        ("an address past everything", put(&good, address, u32::MAX - 10)),
        ("4 GB of memory", put(&good, in_memory, u32::MAX)),
        ("300 MB of memory", put(&good, in_memory, 300 << 20)),
        ("a start in the zeros", put(&good, entry, word(in_file))),
        ("a start outside", put(&good, entry, word(in_memory) + 4)),
        ("a start in what is not code", put(&good, flags, 6)),
        ("two pieces on each other", {
            let mut file = good.clone();
            file.copy_within(table..table + 32, table + 32);
            file
        }),
    ];
    for (what, file) in &bad {
        assert!(load(file).is_err(), "{what} loads");
        assert!(vfs::MOVED.get() <= good.len(), "{what}");
    }
    println!("{} kinds of damage are refused", bad.len());

    // A gigabyte of something else is known by its first bytes.
    vfs::LENGTH.set(Some(1 << 30));
    assert!(load(&vec![0x55; 1 << 20]).is_err());
    assert!(vfs::MOVED.get() <= 4096, "read {} bytes", vfs::MOVED.get());
    vfs::LENGTH.set(None);
    println!("what is no program is refused after {} bytes", vfs::MOVED.get());

    let mut r = 0x9e37_79b9_7f4a_7c15u64;
    let mut random = |n: usize| {
        r ^= r << 13;
        r ^= r >> 7;
        r ^= r << 17;
        (r >> 8) as usize % n
    };
    // The headers, the table of relocations and what leads to it.
    let (dynamic, length) = (word(table + 32 + 4) as usize, word(table + 32 + 16) as usize);
    let (mut loaded, rounds) = (0, 60_000);
    for _ in 0..rounds {
        let mut file = good.clone();
        for _ in 0..1 + random(4) {
            let at = match random(4) {
                0 => random(52),
                1 => table + random(64),
                2 => dynamic + random(length),
                _ => random(good.len()),
            };
            file[at] = [0, 0xff, random(256) as u8, 1 << random(8)][random(4)];
        }
        loaded += load(&file).is_ok() as u32;
    }
    println!("{rounds} spoiled programs: {loaded} still load, none stopped the loader");
    println!("PASS");
}
