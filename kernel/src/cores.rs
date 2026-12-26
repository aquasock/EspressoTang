// SPDX-License-Identifier: GPL-3.0-or-later
//! /dev/core: give the FPGA to another core, from a file on the SD card that
//! tools/core_file.py made.
//!
//! The kernel goes with the core it runs on, so the BL616 does it
//! (bl616/src/core.c). It has no file systems: it is told which sectors the file
//! is in. The system is back when the FPGA loads its flash again.

use alloc::vec;
use core::fmt::Write;

use crate::arch::{self, interrupts};
use crate::image::crc32;
use crate::prelude::*;
use crate::scheduler::{self, process, PRIO_DEFAULT};
use crate::vfs::devfs::Device;
use crate::vfs::{self, OpenFlags};
use crate::{console, link, restart};

const HEAD: usize = 512;
const MAGIC: [u8; 4] = *b"ETC1";
/// The GW5AST-138's.
const IDCODE: u32 = 0x0001_081b;
const CHUNK: usize = 32 << 10;
/// Places in one message.
const TOGETHER: usize = 6;
/// The BL616 reads the file twice, once before it touches the FPGA.
const WAIT_MS: u64 = 20_000;
const SHOW_MS: u64 = 3_000;

/// Check the file as the BL616 will, and find out where it is.
fn look(path: &str) -> KResult<Vec<(u32, u32)>> {
    let fd = vfs::open(path, OpenFlags::RDONLY)?;
    let found = (|| {
        let inode = vfs::get_inode(fd)?;
        let size = inode.size() as usize;
        let mut part = vec![0; CHUNK];
        let (mut at, mut sum, mut expected) = (0, !0, 0);
        while at < size {
            let to = if at == 0 { HEAD } else { CHUNK };
            let n = inode.read_at(at as u64, &mut part[..to])?;
            if at == 0 {
                let word = |i: usize| u32::from_le_bytes(part[4 * i..4 * i + 4].try_into().unwrap());
                if n != HEAD || part[..4] != MAGIC || word(4) != !crc32(!0, &part[..16])
                    || word(1) as usize != size - HEAD || word(3) != IDCODE {
                    return Err(KError::Corrupt);
                }
                expected = word(2);
            } else if n == 0 {
                return Err(KError::Corrupt);
            } else {
                sum = crc32(sum, &part[..n]);
            }
            at += n;
            // A system call has interrupts masked: let the others run.
            scheduler::yield_now();
        }
        if at == 0 || !sum != expected {
            return Err(KError::Corrupt);
        }
        inode.places()
    })();
    let _ = vfs::close(fd);
    found
}

/// A task of its own, a moment later, so that who asked can say goodbye.
fn go(_: usize) {
    scheduler::sleep_ms(500);
    // From here on nothing else runs, so nothing uses the card any more.
    let masked = interrupts::disable();
    if let Err(e) = vfs::sync() {
        interrupts::restore(masked);
        return println!("core: not done, the card could not be written: {e:?}");
    }
    println!("\nthe FPGA gets another core; RECONFIG brings this system back");
    link::command_last("core go");
    console::finish();
    // This core ends here, or the BL616 says why not.
    let wait = |ms| {
        let start = arch::mtime();
        let mut said = false;
        while arch::millis_since(start) < ms {
            if let Some(byte) = console::read_uart() {
                if byte == b'\n' {
                    println!();
                    return true;
                }
                if said || byte == b'c' {
                    said = true;
                    print!("{}", byte as char);
                }
            }
        }
        false
    };
    if !wait(WAIT_MS) {
        println!("core: no word from the BL616");
    }
    println!("restarting with the card's kernel");
    console::finish();
    wait(SHOW_MS);
    restart::with_card()
}

/// Written by root: the path of a core's file.
pub struct CoreDevice;

impl Device for CoreDevice {
    fn read(&self, _off: u64, _buf: &mut [u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }

    fn write(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        if process::caller_creds().0 != 0 {
            return Err(KError::PermissionDenied);
        }
        let path = core::str::from_utf8(buf).map_err(|_| KError::InvalidArgument)?.trim_end_matches('\n');
        if !path.starts_with('/') {
            return Err(KError::InvalidArgument);
        }
        // What is still to be written may be this file.
        vfs::sync()?;
        let places = look(path)?;
        link::command("core begin")?;
        for some in places.chunks(TOGETHER) {
            let mut line = String::from("core add");
            for (first, count) in some {
                let _ = write!(line, " {first} {count}");
            }
            link::command(&line)?;
        }
        scheduler::spawn("core", go, 0, 0, PRIO_DEFAULT + 10)?;
        Ok(buf.len())
    }
}
