//! /dev/ktest: write a line to run one of the kernel's own tests.

use alloc::vec;

use crate::arch::sync::Mutex;
use crate::prelude::*;
use crate::scheduler::{self, PRIO_DEFAULT};
use crate::vfs::devfs::Device;
use crate::{arch, console, screen, sd, selftest, soak};

const HELP: &str = "selftest | soak [seconds] | screen | overflow | illegal | nested | panic | rom\n\
    sd start | sd dump <sector> | sd read <sector> <count> | sd scratch <sector> <count>\n";

pub struct KTest;

/// The line so far: `echo` writes its words one at a time.
static LINE: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// The `sd` test asked for.
static SD: Mutex<Vec<u32>> = Mutex::new(Vec::new());

pub fn back_to_rom() -> ! {
    arch::interrupts::disable();
    println!("\nback to the boot ROM");
    console::finish();
    unsafe { arch::reboot_to_rom() }
}

impl Device for KTest {
    fn read(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        let rest = HELP.as_bytes().get(off as usize..).unwrap_or(&[]);
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        Ok(n)
    }

    fn write(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        let line = {
            let mut line = LINE.lock();
            line.extend_from_slice(&buf[..buf.len().min(80)]);
            if line.last() != Some(&b'\n') && line.len() < 80 {
                return Ok(buf.len());
            }
            core::mem::take(&mut *line)
        };
        let text = core::str::from_utf8(&line).map_err(|_| KError::InvalidArgument)?;
        let mut words = text.split_ascii_whitespace();
        let (test, arg): (fn(usize), usize) = match words.next() {
            Some("selftest") => (|_| { selftest::run(true); }, 0),
            Some("soak") => {
                let seconds = words.next().map_or(Ok(60), str::parse);
                (|s| {
                    // The program that asked is still being cleaned up.
                    scheduler::sleep_ms(200);
                    soak::run(s as u32)
                }, seconds.map_err(|_| KError::InvalidArgument)?)
            }
            Some("screen") => (|_| screen::report(), 0),
            Some("overflow") => (|_| soak::overflow(), 0),
            Some("illegal") => (|_| unsafe { core::arch::asm!("unimp") }, 0),
            // As if a trap were being handled already.
            Some("nested") => (|_| unsafe {
                core::arch::asm!("la {0}, __fault_stack_top", "csrw mscratch, {0}", "ebreak", out(reg) _)
            }, 0),
            Some("panic") => (|_| panic!("asked for"), 0),
            Some("sd") => {
                let kind = match words.next() {
                    Some("start") => 0,
                    Some("dump") => 1,
                    Some("read") => 2,
                    Some("scratch") => 3,
                    _ => return Err(KError::InvalidArgument),
                };
                let mut asked = vec![kind];
                for word in words {
                    asked.push(word.parse().map_err(|_| KError::InvalidArgument)?);
                }
                *SD.lock() = asked;
                (|_| {
                    let asked = core::mem::take(&mut *SD.lock());
                    sd::test(&asked)
                }, 0)
            }
            Some("rom") => (|_| back_to_rom(), 0),
            Some(_) => return Err(KError::InvalidArgument),
            None => return Ok(buf.len()),
        };
        // A task of its own: the tests need interrupts, and a system call has none.
        scheduler::spawn("ktest", test, arg, 0, PRIO_DEFAULT + 10)?;
        Ok(buf.len())
    }
}
