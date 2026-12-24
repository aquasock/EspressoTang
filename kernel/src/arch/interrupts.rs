//! Interrupt masking through mstatus.MIE.

use core::arch::asm;

const MIE: u32 = 1 << 3;

/// Mask interrupts; returns what `restore` needs.
#[inline]
pub fn disable() -> u32 {
    let old: u32;
    // Not `nomem`: memory accesses must not move across it.
    unsafe { asm!("csrrci {0}, mstatus, 8", out(reg) old, options(nostack)) };
    old
}

#[inline]
pub fn restore(state: u32) {
    if state & MIE != 0 {
        unsafe { asm!("csrsi mstatus, 8", options(nostack)) };
    }
}

pub fn critical_section<R>(f: impl FnOnce() -> R) -> R {
    let state = disable();
    let result = f();
    restore(state);
    result
}
