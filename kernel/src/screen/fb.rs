// SPDX-License-Identifier: GPL-3.0-or-later
//! /dev/fb: the screen for one program at a time, instead of the console's text.
//!
//! There is no MMU, so a program draws straight into the page that is not shown:
//! 1280x720 pixels, 0x00RRGGBB, without a gap between lines. What the console says
//! meanwhile is kept, and shown again when the program closes the device or ends,
//! however it ends.

use portable_atomic::{AtomicBool, Ordering::Relaxed};

use super::{draw, enable, pending, show_black, show_console, BASE, PAGES};
use crate::arch::{self, interrupts::critical_section};
use crate::prelude::*;
use crate::scheduler;
use crate::vfs::{Inode, InodeKind};

/// The page's size: the width in the upper 16 bits, the height in the lower.
const SIZE: u32 = 0x4600;
/// The address of the page to draw in.
const PAGE: u32 = 0x4601;
/// Show that page from the next frame on. Returns the address of the other one
/// once it is not shown any more; it has what was drawn in it before.
const SHOW: u32 = 0x4602;
/// Leave the screen black when this is closed, not to the console: another program
/// follows. The console has it once that has opened and closed this, or after a while.
const LEAVE_BLACK: u32 = 0x4603;

/// A frame is 17 ms. With the picture off nothing is ever taken.
const TAKEN_MS: u64 = 100;

static TAKEN: AtomicBool = AtomicBool::new(false);
/// The screen task is drawing the console.
static DRAWING: AtomicBool = AtomicBool::new(false);
/// Both pages have something else than the console left there.
static SPOILT: AtomicBool = AtomicBool::new(false);

/// For the screen task: run `draw`, told whether the pages are as it left them,
/// unless a program has the screen.
pub fn unless_taken(draw: impl FnOnce(bool)) {
    let free = critical_section(|| {
        let free = !TAKEN.load(Relaxed);
        DRAWING.store(free, Relaxed);
        free
    });
    if free {
        draw(!SPOILT.swap(false, Relaxed));
        DRAWING.store(false, Relaxed);
    }
}

fn back() -> usize {
    PAGES[(unsafe { BASE.read_volatile() } as usize == PAGES[0]) as usize]
}

/// Until no page is on its way to the screen, nor the console being drawn.
fn settle() -> KResult<()> {
    let start = arch::mtime();
    while DRAWING.load(Relaxed) || pending() {
        if arch::millis_since(start) > TAKEN_MS {
            return Err(KError::Timeout);
        }
        scheduler::sleep_ms(1);
    }
    Ok(())
}

/// In /dev; each open makes a `Screen`, if there is none.
pub struct ScreenNode;

/// Whoever has it has the screen.
struct Screen {
    leave_black: AtomicBool,
}

impl Inode for ScreenNode {
    fn kind(&self) -> InodeKind {
        InodeKind::Device
    }

    fn size(&self) -> u64 {
        0
    }

    fn open_fresh(&self) -> KResult<Option<Arc<dyn Inode>>> {
        if critical_section(|| TAKEN.swap(true, Relaxed)) {
            return Err(KError::Busy);
        }
        Ok(Some(unsize!(Arc::new(Screen { leave_black: AtomicBool::new(false) }) => dyn Inode)))
    }

    fn read_at(&self, _off: u64, _buf: &mut [u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }

    fn write_at(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }
}

impl Inode for Screen {
    fn kind(&self) -> InodeKind {
        InodeKind::Device
    }

    fn size(&self) -> u64 {
        0
    }

    fn read_at(&self, _off: u64, _buf: &mut [u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }

    fn write_at(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }

    fn truncate(&self, _len: u64) -> KResult<()> {
        Ok(())
    }

    fn ioctl(&self, cmd: u32, _arg: usize) -> KResult<usize> {
        match cmd {
            SIZE => return Ok(draw::WIDTH << 16 | draw::HEIGHT),
            PAGE => settle()?,
            LEAVE_BLACK => self.leave_black.store(true, Relaxed),
            SHOW => {
                settle()?;
                arch::write_back_cache();
                unsafe { BASE.write_volatile(back() as u32) };
                enable();
                settle()?;
            }
            _ => return Err(KError::NotSupported),
        }
        Ok(back())
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        if self.leave_black.load(Relaxed) {
            show_black();
        } else {
            show_console();
        }
        critical_section(|| {
            SPOILT.store(true, Relaxed);
            TAKEN.store(false, Relaxed);
        });
    }
}
