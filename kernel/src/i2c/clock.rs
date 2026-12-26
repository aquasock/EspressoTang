// SPDX-License-Identifier: GPL-3.0-or-later
//! The DS3231, which keeps UTC while the board is off. The system's time is
//! taken from it at the start; /dev/rtc reads and sets it.

use core::fmt::Write;

use super::ds3231;
use crate::arch::timer;
use crate::calendar::date;
use crate::prelude::*;
use crate::scheduler::process;
use crate::vfs::devfs::Device;

const DEVICE: u8 = 0x68;
const CONTROL: u8 = 0x0e;
/// In CONTROL: stop when there is only the battery.
const STOP: u8 = 0x80;
/// In the status, after it: the chip has stopped since this was cleared, so the time is wrong.
const STOPPED: u8 = 0x80;

/// Its registers as they are: the time, the control and the status.
pub fn registers() -> KResult<([u8; 7], [u8; 2])> {
    let (mut time, mut flags) = ([0; 7], [0; 2]);
    super::read(DEVICE, 0, &mut time)?;
    super::read(DEVICE, CONTROL, &mut flags)?;
    Ok((time, flags))
}

fn read() -> KResult<u64> {
    let (time, flags) = registers()?;
    if flags[1] & STOPPED != 0 {
        return Err(KError::Corrupt);
    }
    ds3231::time(&time).ok_or(KError::Corrupt)
}

fn set(time: u64) -> KResult<()> {
    let registers = ds3231::registers(time).ok_or(KError::InvalidArgument)?;
    let mut flags = [0; 2];
    super::read(DEVICE, CONTROL, &mut flags)?;
    super::write(DEVICE, 0, &registers)?;
    super::write(DEVICE, CONTROL, &[flags[0] & !STOP, flags[1] & !STOPPED])?;
    match read()? {
        now if (time..time + 3).contains(&now) => Ok(()),
        _ => Err(KError::IoError),
    }
}

/// The system's time from the clock.
pub fn start() {
    if !super::present() {
        return println!("clock: this core has no I2C bus");
    }
    if !super::powered() {
        return println!("clock: nothing is plugged into the USB-A port");
    }
    match read().or_else(|_| read()) {
        Ok(time) => {
            timer::set_wall_seconds(time);
            let d = date(time);
            println!("clock: {}-{:02}-{:02} {:02}:{:02}:{:02} UTC", d.year, d.month, d.day, d.hour, d.minute, d.second);
        }
        Err(KError::Corrupt) => println!("clock: it has stopped since it was last set; see `date -s` and `i2c`"),
        Err(_) => println!("clock: it does not answer"),
    }
}

/// /dev/rtc: read, the clock's own time as seconds since 1970; written by root,
/// the same sets it and the system's time.
pub struct RtcDevice;

impl Device for RtcDevice {
    fn read(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        if off != 0 {
            return Ok(0);
        }
        let time = read()?;
        crate::input::text(0, buf, |out| {
            let _ = writeln!(out, "{time}");
        })
    }

    fn write(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        if process::caller_creds().0 != 0 {
            return Err(KError::PermissionDenied);
        }
        let time = core::str::from_utf8(buf).ok().and_then(|s| s.trim().parse().ok()).ok_or(KError::InvalidArgument)?;
        set(time)?;
        timer::set_wall_seconds(time);
        Ok(buf.len())
    }
}
