//! The SD card, through the core's host (fpga/core/rtl/sd_host.v), polled.

use alloc::vec;
use core::ptr;

use crate::arch::{self, sync::Mutex};
use crate::prelude::*;
use crate::scheduler;

pub const SECTOR: usize = 512;
/// Sectors one command can move: the host's buffer.
const MOST: usize = 16;

const BASE: usize = 0xE800_8000;
const ID: usize = 0;
const ARG: usize = 1;
const CMD: usize = 2;
const STATUS: usize = 3;
const RESP: usize = 4;
const LONG: usize = 5;
const CLOCK: usize = 9;
const DATA: usize = 10;
const PTR: usize = 11;
const KEY: usize = 13;

const NAME: u32 = u32::from_be_bytes(*b"SDC1");
const WRITE_KEY: u32 = u32::from_be_bytes(*b"WRIT");

// CMD's fields.
const NO_RESPONSE: u32 = 0;
const SHORT: u32 = 1 << 6;
const LONG_RESPONSE: u32 = 2 << 6;
const IN: u32 = 1 << 8;
const OUT: u32 = 3 << 8;
const WIDE: u32 = 1 << 10;
const LEAD: u32 = 1 << 11;
const BUSY: u32 = 1 << 12;
const BYTES_64: u32 = 2 << 13;

// STATUS's fields.
const RUNNING: u32 = 1 << 0;
const RESPONSE_CRC: u32 = 1 << 3;
const ERRORS: u32 = 0xfe;

/// The sample point (host clocks) and period of each speed the host can run.
const IDENTIFY: u32 = 1 << 8 | 188;     // 399 kHz
const DEFAULT: u32 = 1 << 8 | 3;        // 25 MHz
const HIGH: u32 = 2 << 8 | 2;           // 37.5 MHz, half a bit later: the card
                                        // launches from the rising edge

/// R1's error bits.
const CARD_ERRORS: u32 = 0xfdf9_8008;

fn get(register: usize) -> u32 {
    unsafe { ptr::read_volatile((BASE + 4 * register) as *const u32) }
}

fn set(register: usize, value: u32) {
    unsafe { ptr::write_volatile((BASE + 4 * register) as *mut u32, value) }
}

/// Run one command; its response's argument.
fn command(index: u32, arg: u32, flags: u32) -> KResult<u32> {
    set(ARG, arg);
    set(CMD, index | flags);
    let status = loop {
        let status = get(STATUS);
        if status & RUNNING == 0 {
            break status;
        }
    };
    let mut errors = status & ERRORS;
    if index == 41 {
        errors &= !RESPONSE_CRC;        // R3 carries none
    }
    if errors != 0 {
        println!("sd: CMD{index} {arg:#010x}: host status {status:#x}");
        return Err(KError::IoError);
    }
    Ok(get(RESP))
}

/// A command whose response is the card's status.
fn checked(index: u32, arg: u32, flags: u32) -> KResult<u32> {
    let status = command(index, arg, SHORT | flags)?;
    if status & CARD_ERRORS != 0 {
        println!("sd: CMD{index} {arg:#010x}: card status {status:#010x}");
        return Err(KError::IoError);
    }
    Ok(status)
}

pub struct Card {
    rca: u32,
    /// Sectors are addressed by number, not by byte.
    by_block: bool,
    pub sectors: u32,
    pub high_speed: bool,
}

impl Card {
    pub fn start() -> KResult<Card> {
        if get(ID) != NAME {
            return Err(KError::NotSupported);
        }
        set(KEY, 0);
        set(CLOCK, IDENTIFY);
        command(0, 0, NO_RESPONSE | LEAD)?;
        if command(8, 0x1aa, SHORT)? & 0xfff != 0x1aa {
            return Err(KError::NotSupported);
        }
        let started = arch::mtime();
        let ocr = loop {
            checked(55, 0, 0)?;
            let ocr = command(41, 0x40ff_8000, SHORT)?;
            if ocr >> 31 != 0 {
                break ocr;
            }
            if arch::millis_since(started) > 1000 {
                return Err(KError::Timeout);
            }
            scheduler::sleep_ms(10);
        };
        command(2, 0, LONG_RESPONSE)?;
        let rca = command(3, 0, SHORT)? & 0xffff_0000;
        command(9, rca, LONG_RESPONSE)?;
        let csd = [get(LONG), get(LONG + 1), get(LONG + 2)];
        if csd[0] >> 30 != 1 {
            return Err(KError::NotSupported);   // older than SDHC
        }
        let size = (csd[1] & 0x3f) << 16 | csd[2] >> 16;
        checked(7, rca, BUSY)?;
        set(CLOCK, DEFAULT);
        checked(55, rca, 0)?;
        checked(6, 2, 0)?;                      // ACMD6: four data lines
        let mut card = Card {
            rca,
            by_block: ocr >> 30 & 1 != 0,
            sectors: (size + 1) * 1024,
            high_speed: false,
        };
        card.high_speed = card.go_faster()?;
        Ok(card)
    }

    /// High-speed mode, if the card has it and is read right in it.
    fn go_faster(&self) -> KResult<bool> {
        let mut before = [0; SECTOR];
        let mut after = [0; SECTOR];
        self.read(0, &mut before)?;
        checked(6, 0x80ff_fff1, IN | WIDE | BYTES_64)?;
        set(PTR, 4);
        if get(DATA) & 0xf != 1 {              // byte 16: what group 1 now is
            return Ok(false);
        }
        set(CLOCK, HIGH);
        if self.read(0, &mut after).is_ok() && before == after {
            return Ok(true);
        }
        set(CLOCK, DEFAULT);
        self.read(0, &mut after)?;
        Ok(false)
    }

    fn address(&self, sector: u32, bytes: usize) -> KResult<u32> {
        if bytes % SECTOR != 0 {
            return Err(KError::InvalidArgument);
        }
        let end = sector as u64 + (bytes / SECTOR) as u64;
        if end > self.sectors as u64 {
            return Err(KError::InvalidArgument);
        }
        Ok(if self.by_block { sector } else { sector * SECTOR as u32 })
    }

    /// After more than one block: end the transfer.
    fn stop(&self) -> KResult<()> {
        checked(12, 0, BUSY).map(drop)
    }

    /// Whole sectors, any number.
    pub fn read(&self, sector: u32, buf: &mut [u8]) -> KResult<()> {
        self.address(sector, buf.len())?;
        for (i, part) in buf.chunks_mut(MOST * SECTOR).enumerate() {
            let at = self.address(sector + (i * MOST) as u32, part.len())?;
            let blocks = part.len() / SECTOR;
            let flags = IN | WIDE | (blocks as u32 - 1) << 16;
            if blocks == 1 {
                checked(17, at, flags)?;
            } else {
                let moved = checked(18, at, flags);
                let stopped = self.stop();
                moved?;
                stopped?;
            }
            set(PTR, 0);
            for word in part.chunks_exact_mut(4) {
                word.copy_from_slice(&get(DATA).to_le_bytes());
            }
        }
        Ok(())
    }

    /// Whole sectors, any number. Returns once the card has stored them.
    pub fn write(&self, sector: u32, buf: &[u8]) -> KResult<()> {
        self.address(sector, buf.len())?;
        for (i, part) in buf.chunks(MOST * SECTOR).enumerate() {
            let at = self.address(sector + (i * MOST) as u32, part.len())?;
            let blocks = part.len() / SECTOR;
            set(PTR, 0);
            for word in part.chunks_exact(4) {
                set(DATA, u32::from_le_bytes([word[0], word[1], word[2], word[3]]));
            }
            let flags = OUT | WIDE | (blocks as u32 - 1) << 16;
            set(KEY, WRITE_KEY);
            let moved = checked(if blocks == 1 { 24 } else { 25 }, at, flags);
            set(KEY, 0);
            let stopped = if blocks == 1 { Ok(()) } else { self.stop() };
            moved?;
            stopped?;
            checked(13, self.rca, 0)?;          // what programming ran into
        }
        Ok(())
    }
}

static CARD: Mutex<Option<Card>> = Mutex::new(None);

/// Start the card, and say whether it runs at high speed. Until then there is
/// none: starting sleeps, and the shell alone reads /etc at every prompt.
pub fn start() -> KResult<bool> {
    *CARD.lock() = None;
    let card = Card::start()?;
    let high_speed = card.high_speed;
    *CARD.lock() = Some(card);
    Ok(high_speed)
}

/// Whole sectors, any number. Interrupts get in between commands, unless the
/// caller has them masked.
pub fn read(sector: u32, buf: &mut [u8]) -> KResult<()> {
    for (i, part) in buf.chunks_mut(MOST * SECTOR).enumerate() {
        CARD.lock().as_ref().ok_or(KError::IoError)?.read(sector + (i * MOST) as u32, part)?;
    }
    Ok(())
}

/// The same for writing.
pub fn write(sector: u32, buf: &[u8]) -> KResult<()> {
    for (i, part) in buf.chunks(MOST * SECTOR).enumerate() {
        CARD.lock().as_ref().ok_or(KError::IoError)?.write(sector + (i * MOST) as u32, part)?;
    }
    Ok(())
}

fn crc32(mut crc: u32, bytes: &[u8]) -> u32 {
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = crc >> 1 ^ (crc & 1).wrapping_neg() & 0xedb8_8320;
        }
    }
    crc
}

/// Run `f` on `count` sectors from `first`, in runs of 1 to 64; microseconds
/// it took, and the data's CRC.
fn runs(first: u32, count: u32, mut f: impl FnMut(u32, &mut [u8]) -> KResult<()>) -> KResult<(u64, u32)> {
    let mut buf = vec![0u8; 64 * SECTOR];
    let (mut done, mut crc, mut time, mut seed) = (0, !0, 0, 12345u32);
    while done < count {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        let run = (1 + (seed >> 16) % 64).min(count - done);
        let part = &mut buf[..run as usize * SECTOR];
        let start = arch::mtime();
        f(first + done, part)?;
        time += arch::mtime() - start;
        crc = crc32(crc, part);
        done += run;
    }
    Ok((time / (arch::MTIME_HZ / 1_000_000), !crc))
}

/// Overwrite sectors nothing is stored in, check them, and put back what was
/// there.
fn scratch(card: &Card, first: u32, count: u32) -> KResult<()> {
    if count > 4096 {
        return Err(KError::InvalidArgument);
    }
    let mut was = vec![0u8; count as usize * SECTOR];
    card.read(first, &mut was)?;
    let mut seed = arch::mtime() as u32 | 1;
    let new: Vec<u8> = (0..was.len()).map(|_| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as u8
    }).collect();
    let part = |all: &[u8], sector: u32, n: usize| {
        let at = (sector - first) as usize * SECTOR;
        all[at..at + n].to_vec()
    };
    let put = |all: &[u8]| runs(first, count, |sector, buf| {
        buf.copy_from_slice(&part(all, sector, buf.len()));
        card.write(sector, buf)
    });
    let wrong = |all: &[u8]| -> KResult<usize> {
        let mut now = vec![0u8; all.len()];
        card.read(first, &mut now)?;
        Ok(now.chunks(SECTOR).zip(all.chunks(SECTOR)).filter(|(a, b)| a != b).count())
    };
    let written = put(&new);
    let bad = wrong(&new);
    // Put the old contents back whatever happened.
    let restored = put(&was);
    let left = wrong(&was)?;
    restored?;
    println!("sd: wrote {count} in {} us, {} wrong, {left} not restored", written?.0, bad?);
    Ok(())
}

/// `echo sd ... > /dev/ktest`, for tools/sd_test.py.
pub fn test(words: &[u32]) {
    let result = (|| {
        if words == [0] {
            let high_speed = start()?;
            let sectors = CARD.lock().as_ref().map_or(0, |card| card.sectors);
            println!("sd: {sectors} sectors, high speed {high_speed}");
            return Ok(());
        }
        match *words {
            [1, sector] => {
                let mut buf = [0; SECTOR];
                read(sector, &mut buf).map(|()| {
                    print!("sd: data ");
                    buf.iter().for_each(|b| print!("{b:02x}"));
                    println!();
                })
            }
            [2, first, count] => runs(first, count, read)
                .map(|(us, crc)| println!("sd: read {count} in {us} us, crc {crc:08x}")),
            // The card is the test's alone meanwhile, so /sd reads fail.
            [3, first, count] => {
                let card = CARD.lock().take().ok_or(KError::Busy)?;
                let result = scratch(&card, first, count);
                *CARD.lock() = Some(card);
                result
            }
            _ => Err(KError::InvalidArgument),
        }
    })();
    if let Err(error) = result {
        println!("sd: failed: {error:?}");
    }
}
