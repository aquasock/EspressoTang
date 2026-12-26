// SPDX-License-Identifier: GPL-3.0-or-later
//! What is plugged into the Wii adapter, asked a hundred times a second. A Classic
//! Controller is a gamepad. After TinyTang's tang_wiipad.c.

use core::fmt::Write;

use super::classic::Classic;
use crate::arch::sync::Mutex;
use crate::arch::timer;
use crate::input;
use crate::prelude::*;
use crate::scheduler::{sleep_ms, sleep_until_tick};
use crate::vfs::devfs::Device;

const DEVICE: u8 = 0x52;
const IDENTITY: u8 = 0xfa;
const FORMAT: u8 = 0xfe;
/// Eight bytes with whole sticks. An 8BitDo receiver sends nothing real in
/// another format.
const WHOLE: u8 = 3;
/// Failed reads in a row that mean it has gone.
const GONE: u32 = 5;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Nothing,
    Nunchuck,
    Classic,
    Unknown,
}

struct Wii {
    kind: Kind,
    identity: [u8; 6],
    report: [u8; 8],
    reports: u32,
    failed: u32,
    /// Times one was found.
    found: u32,
}

static WII: Mutex<Wii> = Mutex::new(Wii {
    kind: Kind::Nothing, identity: [0; 6], report: [0; 8], reports: 0, failed: 0, found: 0,
});

fn kind(id: &[u8; 6]) -> Kind {
    match id {
        [_, _, 0xa4, 0x20, 0, 0] => Kind::Nunchuck,
        [_, _, 0xa4, 0x20, 0..=3, 1] => Kind::Classic,
        _ => Kind::Unknown,
    }
}

/// Until this is done it sends only ff.
fn wake() -> KResult<(Kind, [u8; 6])> {
    super::write(DEVICE, 0xf0, &[0x55])?;
    sleep_ms(10);
    super::write(DEVICE, 0xfb, &[0])?;
    sleep_ms(20);
    let mut id = [0; 6];
    super::read(DEVICE, IDENTITY, &mut id)?;
    if id == [0xff; 6] {
        return Err(KError::IoError);
    }
    let kind = kind(&id);
    if kind == Kind::Classic {
        super::write(DEVICE, FORMAT, &[WHOLE])?;
        sleep_ms(10);
    }
    Ok((kind, id))
}

/// Its reports, until it has gone or another is in its place.
fn follow(kind: Kind) {
    let len = if kind == Kind::Classic { 8 } else { 6 };
    let (mut failed, mut classic, mut next) = (0, None, timer::ticks());
    while failed < GONE {
        let mut report = [0; 8];
        match super::read(DEVICE, 0, &mut report[..len]) {
            Ok(()) if report[..len].iter().all(|&b| b == 0xff) => return,
            Ok(()) => {
                failed = 0;
                if kind == Kind::Classic {
                    input::wired(Some(classic.get_or_insert_with(|| Classic::new(&report)).pad(&report)));
                }
                let mut wii = WII.lock();
                wii.report = report;
                wii.reports = wii.reports.wrapping_add(1);
            }
            Err(_) => {
                failed += 1;
                WII.lock().failed += 1;
            }
        }
        next = (next + 1).max(timer::ticks());
        sleep_until_tick(next);
    }
}

pub fn run(_: usize) {
    loop {
        if super::powered() {
            if let Ok((kind, identity)) = wake() {
                {
                    let mut wii = WII.lock();
                    (wii.kind, wii.identity) = (kind, identity);
                    wii.found += 1;
                }
                if kind != Kind::Unknown {
                    follow(kind);
                    // At once, so that nothing stays held.
                    input::wired(None);
                    WII.lock().kind = Kind::Nothing;
                }
            } else {
                WII.lock().kind = Kind::Nothing;
            }
        } else {
            WII.lock().kind = Kind::Nothing;
        }
        sleep_ms(500);
    }
}

/// /dev/wii: "nothing", or the kind, the six bytes that name it and its last
/// report as it came; then the counts since the start.
pub struct WiiDevice;

impl Device for WiiDevice {
    fn read(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        crate::input::text(off, buf, |out| {
            let wii = WII.lock();
            let (name, len) = match wii.kind {
                Kind::Nothing => ("nothing", 0),
                Kind::Nunchuck => ("nunchuck", 6),
                Kind::Classic => ("classic", 8),
                Kind::Unknown => ("unknown", 0),
            };
            let _ = write!(out, "{name}");
            if wii.kind != Kind::Nothing {
                for byte in wii.identity.iter().chain(&wii.report[..len]) {
                    let _ = write!(out, " {byte:02x}");
                }
            }
            let _ = writeln!(out, "\nfound: {}\nreports: {}\nfailed: {}", wii.found, wii.reports, wii.failed);
        })
    }

    fn write(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }
}
