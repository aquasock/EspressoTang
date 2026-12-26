// SPDX-License-Identifier: GPL-3.0-or-later
//! /dev/restart: start the kernel on the card again, or try another from a file.
//!
//! The boot ROM leaves a mark while a kernel runs, and waits for the PC when it
//! finds it: a kernel that failed is not started again and again. Without the
//! mark it starts the card's. A kernel that is only tried has another mark, and
//! takes it away when it fails, so that the card's kernel is back.

use crate::arch::{self, interrupts, sync::Mutex};
use crate::image::{crc32, HEAD, MAGIC};
use crate::prelude::*;
use crate::scheduler::{self, process, PRIO_DEFAULT};
use crate::vfs::devfs::Device;
use crate::vfs::{self, OpenFlags};
use crate::console;

/// TV_SCRATCH in fpga/core/boot. Only a reset of the core clears it.
const MARK: *mut u32 = 0xE800_000C as *mut u32;
/// The ROM's.
const RAN: u32 = 0x5241_4e21;
const TRIED: u32 = u32::from_be_bytes(*b"TRY!");
const NONE: u32 = 0;

/// Far more than a kernel is.
const MOST: usize = 64 << 20;
const CHUNK: usize = 32 << 10;

struct Kernel {
    image: Vec<u8>,
    entry: usize,
}

/// The one to start; without it, the card's.
static NEXT: Mutex<Option<Kernel>> = Mutex::new(None);

fn mark(value: u32) {
    unsafe { MARK.write_volatile(value) };
}

/// After a failure that ends the kernel.
pub fn failed() -> ! {
    if unsafe { MARK.read_volatile() } == TRIED {
        mark(NONE);
    }
    unsafe { arch::reboot_to_rom() }
}

/// To the boot ROM, which waits for the PC.
pub fn to_rom() -> ! {
    mark(RAN);
    unsafe { arch::reboot_to_rom() }
}

/// With the card's kernel, when nothing else runs any more.
pub fn with_card() -> ! {
    mark(NONE);
    unsafe { arch::reboot_to_rom() }
}

/// What the ROM would load, checked as it does (fpga/core/boot/card.c).
fn load(path: &str) -> KResult<Kernel> {
    let size = vfs::stat(path)?.size as usize;
    if !(HEAD..MOST).contains(&size) {
        return Err(KError::Corrupt);
    }
    let fd = vfs::open(path, OpenFlags::RDONLY)?;
    let read = (|| {
        let mut head = [0; HEAD];
        let fill = |to: &mut [u8]| {
            let mut done = 0;
            while done < to.len() {
                match vfs::read(fd, &mut to[done..])? {
                    0 => return Err(KError::Corrupt),
                    n => done += n,
                }
            }
            Ok(())
        };
        fill(&mut head)?;
        let word = |i: usize| u32::from_le_bytes(head[4 * i..4 * i + 4].try_into().unwrap());
        let [base, len, entry] = [1, 2, 3].map(|i| word(i) as usize);
        if head[..4] != MAGIC || word(5) != !crc32(!0, &head[..20]) || base != arch::kernel_base()
            || len != size - HEAD || len % 4 != 0 || entry % 4 != 0 || !(base..base + len).contains(&entry) {
            return Err(KError::Corrupt);
        }
        let mut image = Vec::new();
        image.try_reserve_exact(len).map_err(|_| KError::NoMem)?;
        image.resize(len, 0);
        let mut sum = !0;
        for part in image.chunks_mut(CHUNK) {
            fill(part)?;
            sum = crc32(sum, part);
            // A system call has interrupts masked: let the others run.
            scheduler::yield_now();
        }
        if word(4) != !sum {
            return Err(KError::Corrupt);
        }
        Ok(Kernel { image, entry })
    })();
    let _ = vfs::close(fd);
    read
}

/// A task of its own, a moment later, so that who asked can say goodbye.
fn go(_: usize) {
    scheduler::sleep_ms(500);
    // From here on nothing else runs, so nothing changes after it was stored.
    let masked = interrupts::disable();
    if let Err(e) = vfs::sync() {
        interrupts::restore(masked);
        *NEXT.lock() = None;
        return println!("restart: not done, the card could not be written: {e:?}");
    }
    let next = NEXT.lock().take();
    println!("\nrestarting with {}", if next.is_some() { "a kernel to try" } else { "the card's kernel" });
    console::finish();
    match next {
        Some(kernel) => {
            mark(TRIED);
            unsafe { arch::start_image(kernel.image.as_ptr(), arch::kernel_base(), kernel.image.len(), kernel.entry) }
        }
        None => with_card(),
    }
}

/// Written by root: "card", or the path of a kernel's file to try.
pub struct RestartDevice;

impl Device for RestartDevice {
    fn read(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        let tried = unsafe { MARK.read_volatile() } == TRIED;
        crate::input::text(off, buf, |out| out.push_str(if tried { "tried\n" } else { "started\n" }))
    }

    fn write(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        if process::caller_creds().0 != 0 {
            return Err(KError::PermissionDenied);
        }
        let what = core::str::from_utf8(buf).map_err(|_| KError::InvalidArgument)?.trim_end_matches('\n');
        let next = match what {
            "card" => None,
            path if path.starts_with('/') => Some(load(path)?),
            _ => return Err(KError::InvalidArgument),
        };
        *NEXT.lock() = next;
        scheduler::spawn("restart", go, 0, 0, PRIO_DEFAULT + 10)?;
        Ok(buf.len())
    }
}
