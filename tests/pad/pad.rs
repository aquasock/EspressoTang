// SPDX-License-Identifier: GPL-3.0-or-later
//! The kernel's Classic Controller, for run.py.
#[path = "../../kernel/src/i2c/classic.rs"]
mod classic;

/// `count` reports of eight bytes from one that was just plugged in.
#[no_mangle]
unsafe extern "C" fn pads(reports: *const [u8; 8], out: *mut classic::Pad, count: usize) {
    let mut pad = classic::Classic::new(&*reports);
    for i in 0..count {
        *out.add(i) = pad.pad(&*reports.add(i));
    }
}
