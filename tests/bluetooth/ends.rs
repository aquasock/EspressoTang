// SPDX-License-Identifier: GPL-3.0-or-later
// The kernel's keyboard, for ctypes.
#[path = "../../kernel/src/input/keyboard.rs"]
mod keyboard;
use keyboard::Keyboard;

#[no_mangle]
pub extern "C" fn k_new() -> *mut Keyboard {
    Box::into_raw(Box::new(Keyboard::new()))
}

/// With no report, the tick. Returns how much was typed.
#[no_mangle]
pub extern "C" fn k_step(k: *mut Keyboard, report: *const [u8; 8], now: u64, out: *mut u8) -> usize {
    let mut n = 0;
    let put = |byte| unsafe {
        *out.add(n) = byte;
        n += 1;
    };
    match unsafe { report.as_ref() } {
        Some(report) => unsafe { &mut *k }.report(report, now, put),
        None => unsafe { &mut *k }.tick(now, put),
    }
    n
}
