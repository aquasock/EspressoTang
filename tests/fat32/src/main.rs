// SPDX-License-Identifier: GPL-3.0-or-later
//! The kernel's FAT32 reader on the PC, over a volume in a file.
//!
//!     fat32-test tree <image>            every file's path, size, time and hash
//!     fat32-test damage <image> <seeds>  the same on spoiled copies: it must
//!                                        end, without a panic
//!     fat32-test work <image> <seed> <steps> <out> [full]
//!                                        random changes; see work.rs
//!     fat32-test fail <image> <seed>     the card stops taking writes
//!     fat32-test find <image>            names in a large directory, in order
//!                                        and not, as it changes
#![allow(dead_code, unused_imports, unused_macros)]

extern crate alloc;

#[macro_use]
#[path = "../../../kernel/src/prelude.rs"]
mod prelude;
#[path = "../../../kernel/src/calendar.rs"]
mod calendar;

mod arch {
    pub mod timer {
        use std::cell::Cell;
        thread_local!(static NOW: Cell<u64> = const { Cell::new(5000) });
        pub fn uptime_ms() -> u64 {
            NOW.get()
        }
        pub fn wall_us() -> u64 {
            (1_790_000_000_000 + NOW.get()) * 1000
        }
        pub fn pass(ms: u64) {
            NOW.set(NOW.get() + ms);
        }
    }
    pub mod sync {
        /// As strict as the kernel's: taking it twice is a panic.
        pub struct Mutex<T>(std::sync::Mutex<T>);
        impl<T> Mutex<T> {
            pub const fn new(value: T) -> Self {
                Self(std::sync::Mutex::new(value))
            }
            pub fn lock(&self) -> std::sync::MutexGuard<'_, T> {
                self.0.try_lock().expect("a lock taken twice")
            }
        }
    }
}

mod sd {
    use crate::prelude::*;
    use std::cell::{Cell, RefCell};

    pub const SECTOR: usize = 512;
    thread_local! {
        pub static CARD: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
        pub static READS: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
    }

    thread_local!(pub static FAIL_AFTER: Cell<u64> = const { Cell::new(u64::MAX) });

    pub fn write(sector: u32, buf: &[u8]) -> KResult<()> {
        assert!(!buf.is_empty() && buf.len() % SECTOR == 0);
        if FAIL_AFTER.get() == 0 {
            return Err(KError::IoError);
        }
        FAIL_AFTER.set(FAIL_AFTER.get() - 1);
        for (i, part) in buf.chunks(SECTOR).enumerate() {
            CARD.with_borrow_mut(|card| {
                let at = (sector as usize + i) * SECTOR;
                card[at..at + SECTOR].copy_from_slice(part);
            });
        }
        crate::work::after_write();
        Ok(())
    }

    pub fn read(sector: u32, buf: &mut [u8]) -> KResult<()> {
        assert!(!buf.is_empty() && buf.len() % SECTOR == 0);
        let (reads, sectors) = READS.get();
        READS.set((reads + 1, sectors + (buf.len() / SECTOR) as u64));
        CARD.with_borrow(|card| {
            let at = sector as usize * SECTOR;
            buf.copy_from_slice(card.get(at..at + buf.len()).ok_or(KError::InvalidArgument)?);
            Ok(())
        })
    }
}

#[path = "../../../kernel/src/vfs/inode.rs"]
pub mod inode;
mod vfs {
    pub use crate::inode;
}

#[path = "../../../kernel/src/fs/fat32.rs"]
mod fat32;
mod work;

use prelude::*;
use vfs::inode::{FileSystem, Inode, InodeKind};

fn fnv(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// Read a file in odd pieces, then some of them again out of order.
fn contents(file: &Arc<dyn Inode>, limit: u64) -> KResult<u64> {
    let (mut hash, mut off, mut step) = (0xcbf2_9ce4_8422_2325, 0, 1usize);
    let mut buf = vec![0; 100_000];
    let mut pieces = Vec::new();
    while off < limit {
        step = (step * 7 + 13) % buf.len() + 1;
        let n = file.read_at(off, &mut buf[..step])?;
        if n == 0 {
            break;
        }
        hash = fnv(hash, &buf[..n]);
        pieces.push((off, n, fnv(1, &buf[..n])));
        off += n as u64;
    }
    for i in 0..pieces.len().min(50) {
        let (off, n, hash) = pieces[(i * 7919 + 3) % pieces.len()];
        assert_eq!((file.read_at(off, &mut buf[..n])?, fnv(1, &buf[..n])), (n, hash), "a second read");
    }
    // The same, straight from the sectors that the BL616 would be told.
    let (mut left, mut direct) = (off, 0xcbf2_9ce4_8422_2325);
    for (sector, count) in file.places()? {
        let mut all = vec![0; count as usize * 512];
        sd::read(sector, &mut all)?;
        let n = left.min(all.len() as u64);
        direct = fnv(direct, &all[..n as usize]);
        left -= n;
    }
    assert_eq!((left, direct), (0, hash), "the places of a file");
    Ok(hash)
}

fn walk(dir: &Arc<dyn Inode>, path: &str, depth: u32, out: &mut dyn FnMut(String)) -> KResult<()> {
    if depth > 8 {
        return Ok(());
    }
    let mut index = 0;
    while let Some(entry) = dir.readdir(index)? {
        index += 1;
        let path = format!("{path}/{}", entry.name);
        let node = dir.lookup(&entry.name)?;
        let (meta, listed) = (node.meta(), entry.meta.unwrap());
        assert_eq!((meta.size, meta.mtime, meta.ino), (listed.size, listed.mtime, listed.ino), "{path}");
        if entry.kind == InodeKind::Dir {
            out(format!("{path}\tdir\t{}", meta.mtime));
            walk(&node, &path, depth + 1, out)?;
        } else {
            out(format!("{path}\t{}\t{}\t{:016x}", meta.size, meta.mtime, contents(&node, meta.size)?));
        }
    }
    // Listing again from the start, and past the end.
    assert_eq!(dir.readdir(0)?.is_some(), index > 0);
    assert!(dir.readdir(index + 5)?.is_none());
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let image = std::fs::read(&args[2]).expect("the image");
    if args[1] == "tree" {
        sd::CARD.set(image);
        let volume = fat32::Fat32::open().expect("a FAT32 volume");
        walk(&volume.root(), "", 0, &mut |line| println!("{line}")).expect("a whole tree");
        let size = volume.stat();
        eprintln!("used {} of {} bytes, {:?} reads and sectors", size.used_bytes, size.total_bytes, sd::READS.get());
        return;
    }
    if args[1] == "work" {
        sd::CARD.set(image);
        work::run(args[3].parse().unwrap(), args[4].parse().unwrap(), args.len() > 6, None);
        std::fs::write(&args[5], sd::CARD.take()).unwrap();
        return;
    }
    if args[1] == "fail" {
        sd::CARD.set(image);
        let seed: u64 = args[3].parse().unwrap();
        work::run(seed, 2000, false, Some(seed * 7 % 300));
        return;
    }
    if args[1] == "find" {
        sd::CARD.set(image);
        println!("{}", work::find());
        return;
    }
    // Spoil only what holds the structure: up to a little past cluster 2.
    let at = |i: usize| u16::from_le_bytes([image[i], image[i + 1]]) as usize;
    let start = if &image[82..90] == b"FAT32   " { 0 } else { at(454) | at(456) << 16 } * 512;
    let fats = image[start + 16] as usize * (at(start + 36) | at(start + 38) << 16);
    let end = start + (at(start + 14) + fats + 64) * 512;
    let busy: Vec<usize> = (start..end).filter(|&i| image[i] != 0).collect();
    let (mut opened, mut whole) = (0, 0);
    let seeds: u64 = args[3].parse().unwrap();
    for seed in 1..=seeds {
        let mut r = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let mut random = || {
            r ^= r << 13;
            r ^= r >> 7;
            r ^= r << 17;
            r as usize
        };
        sd::CARD.with_borrow_mut(|card| {
            card.clone_from(&image);
            for _ in 0..1 + random() % 8 {
                let i = busy[random() % busy.len()];
                card[i] = random() as u8;
            }
        });
        let Ok(volume) = fat32::Fat32::open() else { continue };
        opened += 1;
        let mut lines = 0u64;
        whole += walk(&volume.root(), "", 0, &mut |_| lines += 1).is_ok() as u32;
    }
    println!("{seeds} spoiled volumes: {opened} opened, {whole} read whole, none stuck or panicked");
}
