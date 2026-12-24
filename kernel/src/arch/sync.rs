//! Mutual exclusion on one hart: a critical section masks interrupts.

use core::arch::asm;
use core::cell::UnsafeCell;

const MIE: usize = 1 << 3;

/// Run `f` with interrupts masked, leaving them as they were found.
pub fn without_interrupts<R>(f: impl FnOnce() -> R) -> R {
    let old: usize;
    // Not `nomem`: memory accesses must stay inside the section.
    unsafe { asm!("csrrci {0}, mstatus, 8", out(reg) old, options(nostack)) };
    let result = f();
    if old & MIE != 0 {
        unsafe { asm!("csrsi mstatus, 8", options(nostack)) };
    }
    result
}

/// Data reached only with interrupts masked. `with` must not be nested on the
/// same lock; it panics if it is.
pub struct IrqLock<T> {
    busy: UnsafeCell<bool>,
    data: UnsafeCell<T>,
}

unsafe impl<T: Send> Sync for IrqLock<T> {}

impl<T> IrqLock<T> {
    pub const fn new(data: T) -> Self {
        Self { busy: UnsafeCell::new(false), data: UnsafeCell::new(data) }
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        without_interrupts(|| unsafe {
            assert!(!*self.busy.get(), "IrqLock taken twice");
            *self.busy.get() = true;
            let result = f(&mut *self.data.get());
            *self.busy.get() = false;
            result
        })
    }
}
