//! The AE350's A25: one hart, machine mode, no MMU.

pub mod context;
pub mod interrupts;
pub mod sync;
pub mod timer;
pub mod trap;

use core::arch::global_asm;

global_asm!(include_str!("start.S"));

pub const MTIME_HZ: u64 = 75_000_000;
pub const PLMT: usize = 0xE600_0000;

extern "C" {
    pub fn reboot_to_rom() -> !;
    /// Put an image in this kernel's place and start it. `from` is above `to`.
    pub fn start_image(from: *const u8, to: usize, len: usize, entry: usize) -> !;
    fn ecall_probe() -> u32;
    pub fn register_soak(stop: *const u32, seed: u32, loops: u32) -> u32;
}

macro_rules! csr_read {
    ($name:literal) => {{
        let value: usize;
        unsafe { core::arch::asm!(concat!("csrr {0}, ", $name), out(reg) value, options(nomem, nostack)) };
        value
    }};
}
pub(crate) use csr_read;

/// Put what the D-cache holds into the DDR3, where the FPGA reads it.
pub fn write_back_cache() {
    const L1D_WBINVAL_ALL: usize = 6;
    unsafe { core::arch::asm!("fence", "csrw 0x7cc, {0}", "fence", in(reg) L1D_WBINVAL_ALL, options(nostack)) };
}

/// The machine timer, 64 bits read as two halves that agree.
pub fn mtime() -> u64 {
    let low = PLMT as *const u32;
    let high = (PLMT + 4) as *const u32;
    unsafe {
        loop {
            let h = high.read_volatile();
            let l = low.read_volatile();
            if high.read_volatile() == h {
                return (h as u64) << 32 | l as u64;
            }
        }
    }
}

pub fn millis_since(start: u64) -> u64 {
    (mtime() - start) / (MTIME_HZ / 1000)
}

/// Registers an `ecall` did not bring back, as a mask; 0 is a pass.
pub fn ecall_changes() -> u32 {
    unsafe { ecall_probe() }
}

/// Where kernels are loaded.
pub fn kernel_base() -> usize {
    extern "C" {
        static __text_start: u8;
    }
    &raw const __text_start as usize
}
