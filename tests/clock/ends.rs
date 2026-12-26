// SPDX-License-Identifier: GPL-3.0-or-later
//! The kernel's calendar and the DS3231's registers, for run.py.
#[path = "../../kernel/src/calendar.rs"]
mod calendar;
#[path = "../../kernel/src/i2c/ds3231.rs"]
mod ds3231;

/// -1 for no time.
#[no_mangle]
extern "C" fn time(registers: &[u8; 7]) -> i64 {
    ds3231::time(registers).map_or(-1, |t| t as i64)
}

#[no_mangle]
extern "C" fn registers(time: u64, out: &mut [u8; 7]) -> bool {
    ds3231::registers(time).map(|r| *out = r).is_some()
}
