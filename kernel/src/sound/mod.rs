// SPDX-License-Identifier: GPL-3.0-or-later
//! /dev/dsp: sound for one program at a time, over HDMI, and with a core that has
//! them on a Pmod I2S2 in PMOD0 and the dock's speaker.
//!
//! A program writes pairs of 16-bit samples, left first, at the rate it asked for.
//! They wait here, a third of a second at most, and the timer's interrupt gives
//! them to the FPGA's sound unit (fpga/core/rtl/i2s_out.sv), which holds 42 ms. So
//! neither a busy system nor a slow card is heard. When the program closes the
//! device or ends, however it ends, it is silent at once.

mod convert;

use core::ptr;

use crate::arch::sync::Mutex;
use crate::prelude::*;
use crate::scheduler::{self, process};
use crate::vfs::{Inode, InodeKind};
use convert::Convert;

/// Which core this is, as for the LED: this one has the unit.
const CORE: *const u32 = 0xE800_0008 as *const u32;
const WITH_SOUND: u32 = u32::from_be_bytes(*b"TV03");

const BASE: usize = 0xE803_0000;
const ID: *const u32 = BASE as *const u32;
const CTRL: *mut u32 = (BASE + 0x04) as *mut u32;
const STATUS: *const u32 = (BASE + 0x08) as *const u32;
const DATA: *mut u32 = (BASE + 0x0c) as *mut u32;
const SPEAKER: *mut u32 = (BASE + 0x1c) as *mut u32;
const NAME: u32 = u32::from_be_bytes(*b"TNA1");
/// With the pins, and the speaker's level.
const WITH_SPEAKER: u32 = u32::from_be_bytes(*b"TNA2");
const PLAY: u32 = 1;
const EMPTY: u32 = 2;
/// Pairs the unit holds.
const DEPTH: usize = 2048;
/// Pairs to give it in one interrupt, ten times what it plays between two.
const AT_ONCE: usize = 512;

/// Pairs that wait here.
const WAITING: usize = 16384;
/// Pairs of a program's to convert at once, as interrupts are off meanwhile.
const PART: usize = 64;

/// Samples a second, 4000 to 48828; the last is the unit's own rate. 48000 until set.
const RATE: u32 = 0x5300;
/// In percent, for what is not yet with the unit too. 100 until set.
const VOLUME: u32 = 0x5301;
/// Wait until all is played.
const FINISH: u32 = 0x5302;
/// How often there was nothing to play, but for the start and the end.
const GAPS: u32 = 0x5303;
/// The speaker's level, in percent of the volume.
const LEVEL: u32 = 0x5304;
/// Until it is set: at its most it is loud and rough.
const LEVEL_FIRST: u32 = 50;

struct Stream {
    waiting: Vec<[i16; 2]>,
    first: usize,
    count: usize,
    convert: Convert,
    gain: i32,
    playing: bool,
    /// Nothing follows, so to run dry is no gap.
    ending: bool,
    dry: bool,
    gaps: usize,
}

static STREAM: Mutex<Option<Stream>> = Mutex::new(None);

fn present() -> bool {
    unsafe { ptr::read_volatile(CORE) == WITH_SOUND && [NAME, WITH_SPEAKER].contains(&ptr::read_volatile(ID)) }
}

fn control(value: u32) {
    unsafe { ptr::write_volatile(CTRL, value) };
}

/// Without one there is nothing to set.
fn speaker(percent: u32) {
    unsafe {
        if ptr::read_volatile(ID) == WITH_SPEAKER {
            ptr::write_volatile(SPEAKER, convert::gain(percent) as u32);
        }
    }
}

/// Silence what the kernel before this one left.
pub fn start() {
    if present() {
        control(EMPTY);
    }
}

impl Stream {
    fn room(&self) -> usize {
        WAITING - self.count
    }

    fn feed(&mut self, pair: [i16; 2]) {
        let Stream { waiting, first, count, convert, .. } = self;
        convert.feed(pair, |pair| {
            waiting[(*first + *count) % WAITING] = pair;
            *count += 1;
        });
    }

    fn give(&mut self) {
        let held = unsafe { ptr::read_volatile(STATUS) } as usize & 0xfff;
        let n = self.count.min(DEPTH - held.min(DEPTH)).min(AT_ONCE);
        for _ in 0..n {
            let word = convert::word(self.waiting[self.first], self.gain);
            unsafe { ptr::write_volatile(DATA, word) };
            self.first = (self.first + 1) % WAITING;
        }
        self.count -= n;
        let dry = self.playing && held == 0;
        if dry && !self.dry && !self.ending {
            self.gaps += 1;
        }
        self.dry = dry;
        if n != 0 && !self.playing {
            control(PLAY);
            self.playing = true;
        } else if dry && n == 0 && self.ending {
            control(0);
            self.playing = false;
        }
    }
}

/// From the timer's interrupt, every millisecond.
pub fn poll() {
    if let Some(stream) = &mut *STREAM.lock() {
        stream.give();
    }
}

/// In /dev; each open makes a `Sound`, if there is none.
pub struct SoundNode;

/// Whoever has it has the sound.
struct Sound;

/// Run `f` on the stream, which is there as long as a `Sound` is.
fn with<R>(f: impl FnOnce(&mut Stream) -> R) -> R {
    f(STREAM.lock().as_mut().expect("a stream"))
}

/// Until `ready` has something, or a signal comes.
fn wait<R>(mut ready: impl FnMut(&mut Stream) -> Option<R>) -> KResult<R> {
    loop {
        if let Some(result) = with(&mut ready) {
            return Ok(result);
        }
        if process::caller_has_signal() {
            return Err(KError::Interrupted);
        }
        scheduler::sleep_ms(10);
    }
}

impl Inode for SoundNode {
    fn kind(&self) -> InodeKind {
        InodeKind::Device
    }

    fn size(&self) -> u64 {
        0
    }

    fn open_fresh(&self) -> KResult<Option<Arc<dyn Inode>>> {
        if !present() {
            return Err(KError::NotSupported);
        }
        let stream = Stream {
            waiting: alloc::vec![[0; 2]; WAITING],
            first: 0,
            count: 0,
            convert: Convert::new(48_000).ok_or(KError::InvalidArgument)?,
            gain: convert::gain(100),
            playing: false,
            ending: false,
            dry: false,
            gaps: 0,
        };
        let sound: Arc<dyn Inode> = {
            let mut there = STREAM.lock();
            if there.is_some() {
                return Err(KError::Busy);
            }
            *there = Some(stream);
            speaker(LEVEL_FIRST);
            unsize!(Arc::new(Sound) => dyn Inode)
        };
        Ok(Some(sound))
    }

    fn read_at(&self, _off: u64, _buf: &mut [u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }

    fn write_at(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }
}

impl Inode for Sound {
    fn kind(&self) -> InodeKind {
        InodeKind::Device
    }

    fn size(&self) -> u64 {
        0
    }

    fn read_at(&self, _off: u64, _buf: &mut [u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }

    /// Whole pairs only: what is over is left for the next write.
    fn write_at(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        let whole = buf.len() / 4 * 4;
        if whole == 0 && !buf.is_empty() {
            return Err(KError::InvalidArgument);
        }
        let mut done = 0;
        for part in buf[..whole].chunks(4 * PART) {
            let fed = wait(|stream| {
                (stream.room() >= PART * convert::MOST).then(|| {
                    stream.ending = false;
                    for p in part.chunks_exact(4) {
                        stream.feed([i16::from_le_bytes([p[0], p[1]]), i16::from_le_bytes([p[2], p[3]])]);
                    }
                })
            });
            match fed {
                Ok(()) => done += part.len(),
                Err(_) if done != 0 => break,
                Err(e) => return Err(e),
            }
        }
        Ok(done)
    }

    fn truncate(&self, _len: u64) -> KResult<()> {
        Ok(())
    }

    fn ioctl(&self, cmd: u32, arg: usize) -> KResult<usize> {
        match cmd {
            RATE => {
                let convert = u32::try_from(arg).ok().and_then(Convert::new).ok_or(KError::InvalidArgument)?;
                with(|stream| stream.convert = convert);
                Ok(0)
            }
            VOLUME if arg <= 100 => {
                with(|stream| stream.gain = convert::gain(arg as u32));
                Ok(0)
            }
            LEVEL if arg <= 100 => {
                speaker(arg as u32);
                Ok(0)
            }
            VOLUME | LEVEL => Err(KError::InvalidArgument),
            FINISH => {
                wait(|stream| {
                    (stream.room() >= 2 * convert::MOST).then(|| {
                        // The converter is two behind.
                        stream.feed([0; 2]);
                        stream.feed([0; 2]);
                        stream.ending = true;
                    })
                })?;
                wait(|stream| (stream.count == 0 && !stream.playing).then_some(0))
            }
            GAPS => Ok(with(|stream| stream.gaps)),
            _ => Err(KError::NotSupported),
        }
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        let stream = {
            let mut there = STREAM.lock();
            control(EMPTY);
            there.take()
        };
        drop(stream);       // its memory, with interrupts on
    }
}
