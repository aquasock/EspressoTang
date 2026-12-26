// SPDX-License-Identifier: GPL-3.0-or-later
//! Dates of the seconds since 1970, in UTC. After Howard Hinnant's algorithms.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Date {
    pub year: u32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

/// From 1970 on; the month must be 1 to 12.
pub fn seconds(at: Date) -> u64 {
    // Days in the months before, in a year that starts in March.
    let (y, m) = if at.month > 2 { (at.year, at.month - 3) } else { (at.year - 1, at.month + 9) };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + at.day - 1 - 719_468;
    days as u64 * 86400 + (at.hour * 3600 + at.minute * 60 + at.second) as u64
}

pub fn date(seconds: u64) -> Date {
    let days = (seconds / 86400) as u32 + 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;            // from March
    let day = day - (153 * month + 2) / 5 + 1;
    let (year, month) = if month < 10 { (year, month + 3) } else { (year + 1, month - 9) };
    let second = (seconds % 86400) as u32;
    Date { year: era * 400 + year, month, day, hour: second / 3600, minute: second / 60 % 60, second: second % 60 }
}
