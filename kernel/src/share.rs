// SPDX-License-Identifier: GPL-3.0-or-later
//! /dev/share: the console for one more user. What is read is what the screen
//! and the UART show, from a little before; what is written is typed.
//!
//! The console never waits for the reader. One who starts to read takes the
//! place of the last, whose reads then end, as they do when the shell exits.

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

use crate::arch::{interrupts::critical_section, sync::Mutex};
use crate::prelude::*;
use crate::ring::Ring;
use crate::scheduler::{self, process};
use crate::tty;
use crate::vfs::{Inode, InodeKind};

const NON_BLOCKING: u32 = 0x5421;
const KEPT: usize = 64 * 1024;
const HISTORY: usize = 8 * 1024;
const LOOK_MS: u64 = 10;
/// Typed at once, with the interrupts masked, and read at once.
const TYPED: usize = 64;
const READ: usize = 4096;
const LOST: &[u8] = b"\r\n[some output was lost]\r\n";

struct Shared {
    ring: Ring<KEPT>,
    reader: u32,
    readers: u32,
    /// How many shells have exited, and where the output was at the last.
    exits: u32,
    exit_at: u64,
}

struct Cell(UnsafeCell<Shared>);
/// Used in critical sections only.
unsafe impl Sync for Cell {}
static SHARED: Cell =
    Cell(UnsafeCell::new(Shared { ring: Ring::new(), reader: 0, readers: 0, exits: 0, exit_at: 0 }));

/// No lock but the masked interrupts: the console calls this for a trap report
/// too, whatever that interrupted.
fn shared<R>(f: impl FnOnce(&mut Shared) -> R) -> R {
    critical_section(|| f(unsafe { &mut *SHARED.0.get() }))
}

/// From the console: this was shown.
pub fn shown(bytes: &[u8]) {
    shared(|s| s.ring.write(bytes));
}

/// The console's shell has exited.
pub fn exited() {
    shared(|s| {
        s.exits = s.exits.wrapping_add(1);
        s.exit_at = s.ring.total();
    });
}

/// In /dev; each open makes a `Share`.
pub struct ShareNode;

struct Reading {
    number: u32,
    exits: u32,
    place: u64,
}

struct Share {
    reading: Mutex<Option<Reading>>,
    non_blocking: AtomicBool,
}

impl Share {
    /// None while there is nothing new.
    fn look(&self, buf: &mut [u8]) -> Option<usize> {
        let mut reading = self.reading.lock();
        shared(|s| {
            let r = reading.get_or_insert_with(|| {
                s.readers = s.readers.wrapping_add(1);
                s.reader = s.readers;
                Reading { number: s.reader, exits: s.exits, place: s.ring.recent(HISTORY) }
            });
            if s.reader != r.number {
                return Some(0);
            }
            let over = s.exits != r.exits;
            let until = if over { s.exit_at } else { s.ring.total() };
            match s.ring.read(&mut r.place, until, buf) {
                (_, true) => {
                    let n = LOST.len().min(buf.len());
                    buf[..n].copy_from_slice(&LOST[..n]);
                    Some(n)
                }
                (0, _) => over.then_some(0),
                (n, _) => Some(n),
            }
        })
    }
}

impl Inode for ShareNode {
    fn kind(&self) -> InodeKind {
        InodeKind::Device
    }

    fn size(&self) -> u64 {
        0
    }

    fn open_fresh(&self) -> KResult<Option<Arc<dyn Inode>>> {
        let share = Share { reading: Mutex::new(None), non_blocking: AtomicBool::new(false) };
        Ok(Some(unsize!(Arc::new(share) => dyn Inode)))
    }

    fn read_at(&self, _off: u64, _buf: &mut [u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }

    fn write_at(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }
}

impl Inode for Share {
    fn kind(&self) -> InodeKind {
        InodeKind::Device
    }

    fn size(&self) -> u64 {
        0
    }

    fn read_at(&self, _off: u64, buf: &mut [u8]) -> KResult<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let most = buf.len().min(READ);
        loop {
            if let Some(n) = self.look(&mut buf[..most]) {
                return Ok(n);
            }
            if self.non_blocking.load(Relaxed) {
                return Err(KError::WouldBlock);
            }
            if process::caller_has_signal() {
                return Err(KError::Interrupted);
            }
            // Not woken by the console, which may write while the scheduler is held.
            scheduler::sleep_ms(LOOK_MS);
        }
    }

    fn write_at(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        for (i, part) in buf.chunks(TYPED).enumerate() {
            if i > 0 {
                scheduler::sleep_ms(1);
            }
            tty::typed(part);
        }
        Ok(buf.len())
    }

    fn truncate(&self, _len: u64) -> KResult<()> {
        Ok(())
    }

    fn ioctl(&self, cmd: u32, arg: usize) -> KResult<usize> {
        match cmd {
            NON_BLOCKING => self.non_blocking.store(arg != 0, Relaxed),
            _ => return Err(KError::NotSupported),
        }
        Ok(0)
    }
}
