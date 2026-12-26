// SPDX-License-Identifier: GPL-3.0-or-later
//! The time as the DS3231 holds it, in its registers 0 to 6: seconds, minutes,
//! hours, day of the week, day, month and year, in BCD.

use crate::calendar::{date, seconds, Date};

const CENTURY: u8 = 0x80;       // in the month: 2100 and later
const TWELVE: u8 = 0x40;        // in the hours: 1 to 12, and
const AFTERNOON: u8 = 0x20;     // this

fn number(bcd: u8) -> Option<u32> {
    (bcd & 0xf < 10 && bcd >> 4 < 10).then(|| (bcd >> 4) as u32 * 10 + (bcd & 0xf) as u32)
}

fn bcd(n: u32) -> u8 {
    (n / 10 << 4 | n % 10) as u8
}

/// Seconds since 1970, or nothing if this is no time.
pub fn time(r: &[u8; 7]) -> Option<u64> {
    let hour = if r[2] & TWELVE == 0 {
        number(r[2])?
    } else {
        let hour = number(r[2] & 0x1f)?;
        if !(1..=12).contains(&hour) {
            return None;
        }
        hour % 12 + if r[2] & AFTERNOON != 0 { 12 } else { 0 }
    };
    let at = Date {
        year: 2000 + number(r[6])? + if r[5] & CENTURY != 0 { 100 } else { 0 },
        month: number(r[5] & !CENTURY)?,
        day: number(r[4])?,
        hour,
        minute: number(r[1])?,
        second: number(r[0])?,
    };
    if !(1..=12).contains(&at.month) || at.day == 0 || !(1..=7).contains(&r[3]) {
        return None;
    }
    // The 31st of a shorter month, or 61 minutes, come back as something else.
    let time = seconds(at);
    (date(time) == at).then_some(time)
}

/// The registers for a time from 2000 to 2199, with Monday as day 1.
pub fn registers(time: u64) -> Option<[u8; 7]> {
    let at = date(time.min(u32::MAX as u64 * 4));
    let year = at.year.checked_sub(2000).filter(|&y| y < 200)?;
    let weekday = (time / 86400 + 3) % 7 + 1;
    Some([bcd(at.second), bcd(at.minute), bcd(at.hour), weekday as u8, bcd(at.day),
        bcd(at.month) | if year >= 100 { CENTURY } else { 0 }, bcd(year % 100)])
}
