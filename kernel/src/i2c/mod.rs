// SPDX-License-Identifier: GPL-3.0-or-later
//! The I2C bus on the dock's USB-A port, through the core's controller
//! (fpga/core/rtl/exts_i2c.sv), with one transfer at a time.

mod classic;
pub mod clock;
mod ds3231;
pub mod wii;

use core::fmt::Write;
use core::ptr;

use crate::arch::sync::Mutex;
use crate::prelude::*;
use crate::scheduler;
use crate::scheduler::task::Tid;
use crate::vfs::devfs::Device;

/// Which core this is. The one before it has no I2C, and stops the processor
/// when its registers are looked for.
const CORE: usize = 0xE800_0008;
const WITH_I2C: [u32; 2] = [u32::from_be_bytes(*b"TV02"), u32::from_be_bytes(*b"TV03")];

const BASE: usize = 0xE803_0800;
const ID: usize = 0;
const COMMAND: usize = 1;
const STATUS: usize = 2;
const DATA: usize = 3;
const NAME: u32 = u32::from_be_bytes(*b"I2C1");
/// At once.
const MOST: usize = 8;

const READ: u32 = 0 << 24;
const WRITE: u32 = 1 << 24;
const FREE: u32 = 2 << 24;

const BUSY: u32 = 1 << 0;
const NACK: u32 = 1 << 1;
const LATE: u32 = 1 << 2;
const HELD: u32 = 1 << 3;
const SCL: u32 = 1 << 4;
const SDA: u32 = 1 << 5;

struct Bus {
    /// Turns are taken in the order they were asked for. Otherwise a task that
    /// comes back at once never lets a waiting one in.
    asked: u32,
    served: u32,
    waiting: Vec<Tid>,
    transfers: u32,
    refused: u32,
    late: u32,
    held: u32,
    freed: u32,
}

static BUS: Mutex<Bus> = Mutex::new(Bus { asked: 0, served: 0, waiting: Vec::new(), transfers: 0, refused: 0, late: 0, held: 0, freed: 0 });

fn get(register: usize) -> u32 {
    unsafe { ptr::read_volatile((BASE + 4 * register) as *const u32) }
}

fn set(register: usize, value: u32) {
    unsafe { ptr::write_volatile((BASE + 4 * register) as *mut u32, value) }
}

pub fn present() -> bool {
    unsafe { WITH_I2C.contains(&ptr::read_volatile(CORE as *const u32)) && get(ID) == NAME }
}

/// The lines are high: something with power is plugged in. Both are low in an
/// empty port, by the dock's resistors.
pub fn powered() -> bool {
    present() && get(STATUS) & (BUSY | SCL | SDA) != 0
}

/// The task that waits for its command to end.
static RUNNING: Mutex<Option<Tid>> = Mutex::new(None);

/// The timer calls this every millisecond.
pub fn poll() {
    let mut running = RUNNING.lock();
    if let Some(tid) = *running {
        if get(STATUS) & BUSY == 0 {
            *running = None;
            scheduler::wake(tid);
        }
    }
}

/// Run a command; the controller ends every one, whatever the bus does.
fn command(word: u32) -> u32 {
    set(COMMAND, word);
    loop {
        {
            let mut running = RUNNING.lock();
            let status = get(STATUS);
            if status & BUSY == 0 {
                *running = None;
                return status;
            }
            *running = Some(scheduler::current());
            scheduler::block_current_noswitch();
        }
        scheduler::yield_now();
    }
}

/// With the bus to itself: a task that waits for it sleeps.
fn transfer(what: u32, device: u8, register: u8, len: usize, data: &mut [u8; MOST]) -> KResult<()> {
    if !present() {
        return Err(KError::NotSupported);
    }
    let turn = {
        let mut bus = BUS.lock();
        bus.asked = bus.asked.wrapping_add(1);
        bus.asked.wrapping_sub(1)
    };
    loop {
        {
            let mut bus = BUS.lock();
            if bus.served == turn {
                break;
            }
            let tid = scheduler::current();
            bus.waiting.retain(|&t| t != tid);
            bus.waiting.push(tid);
            scheduler::block_current_noswitch();
        }
        scheduler::yield_now();
    }
    let word = what | (len as u32) << 16 | (register as u32) << 8 | device as u32;
    let start = || {
        if what == WRITE {
            set(DATA, u32::from_le_bytes([data[0], data[1], data[2], data[3]]));
            set(DATA + 1, u32::from_le_bytes([data[4], data[5], data[6], data[7]]));
        }
        command(word)
    };
    let mut status = start();
    let held = status & HELD != 0;
    if held {
        // A device was cut off in the middle of a byte.
        command(FREE);
        status = start();
    }
    if what == READ {
        data[..4].copy_from_slice(&get(DATA).to_le_bytes());
        data[4..].copy_from_slice(&get(DATA + 1).to_le_bytes());
        data.rotate_left(MOST - len);
    }
    let mut bus = BUS.lock();
    bus.served = bus.served.wrapping_add(1);
    bus.waiting.drain(..).for_each(scheduler::unblock_task);
    bus.transfers = bus.transfers.wrapping_add(1);
    bus.refused += (status & NACK != 0) as u32;
    bus.late += (status & LATE != 0) as u32;
    bus.held += held as u32;
    bus.freed += (held && status & HELD == 0) as u32;
    match status & (NACK | LATE | HELD) {
        0 => Ok(()),
        _ => Err(KError::IoError),
    }
}

/// Up to eight bytes from a device's registers on.
pub fn read(device: u8, register: u8, buf: &mut [u8]) -> KResult<()> {
    if buf.is_empty() || buf.len() > MOST {
        return Err(KError::InvalidArgument);
    }
    let mut data = [0; MOST];
    transfer(READ, device, register, buf.len(), &mut data)?;
    buf.copy_from_slice(&data[..buf.len()]);
    Ok(())
}

pub fn write(device: u8, register: u8, bytes: &[u8]) -> KResult<()> {
    if bytes.len() > MOST {
        return Err(KError::InvalidArgument);
    }
    let mut data = [0; MOST];
    data[..bytes.len()].copy_from_slice(bytes);
    transfer(WRITE, device, register, bytes.len(), &mut data)
}

pub fn start() {
    if present() {
        BUS.lock().waiting.reserve(8);
        // Above the programs, so that a busy one does not hold a report up.
        scheduler::spawn("wii", wii::run, 0, 0, scheduler::PRIO_DEFAULT + 2).expect("wii");
    }
}

/// /dev/i2c: how the bus is and what has gone wrong on it.
pub struct I2cDevice;

impl Device for I2cDevice {
    fn read(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        let chip = if off == 0 { clock::registers().ok() } else { None };
        crate::input::text(off, buf, |out| {
            if !present() {
                let _ = writeln!(out, "bus: not in this core");
                return;
            }
            let bus = BUS.lock();
            let _ = writeln!(out, "bus: {}\ntransfers: {}\nnot acknowledged: {}\nclock held: {}\ndata held: {}, freed {}",
                if powered() { "ready" } else { "nothing plugged in" },
                bus.transfers, bus.refused, bus.late, bus.held, bus.freed);
            if let Some((time, flags)) = chip {
                let _ = writeln!(out, "clock's registers: {time:02x?} {flags:02x?}");
            }
        })
    }

    fn write(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }
}

/// /dev/i2cscan: every address that answers, one on a line. Each is sent only
/// the number of register 0.
pub struct ScanDevice;

impl Device for ScanDevice {
    fn read(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        if off != 0 {
            return Ok(0);
        }
        if !present() {
            return Err(KError::NotSupported);
        }
        crate::input::text(0, buf, |out| {
            for device in 0x08..0x78 {
                if write(device, 0, &[]).is_ok() {
                    let _ = writeln!(out, "{device:#04x}");
                }
            }
        })
    }

    fn write(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }
}
