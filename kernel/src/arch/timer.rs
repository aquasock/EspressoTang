//! The scheduler tick, from the machine timer.

use core::arch::asm;
use core::sync::atomic::{AtomicUsize, Ordering};

use super::{mtime, sync::Mutex, MTIME_HZ, PLMT};

pub const TICK_HZ: u32 = 100;
/// How often the UART is looked at: what the BL616 sends waits for that. And how
/// often the sound unit is filled.
const POLL_HZ: u32 = 1000;
const PERIOD: u64 = MTIME_HZ / POLL_HZ as u64;
const POLLS_PER_TICK: usize = (POLL_HZ / TICK_HZ) as usize;
const MTIE: usize = 1 << 7;

static NEXT: Mutex<u64> = Mutex::new(0);
static POLLS: AtomicUsize = AtomicUsize::new(0);
static TICKS: AtomicUsize = AtomicUsize::new(0);

pub fn ticks() -> usize {
    TICKS.load(Ordering::Relaxed)
}

pub fn uptime_ms() -> u64 {
    mtime() / (MTIME_HZ / 1000)
}

/// Microseconds to add to the uptime for the time of day; 1970 until it is set.
static WALL_OFFSET: Mutex<u64> = Mutex::new(0);

pub fn wall_us() -> u64 {
    mtime() / (MTIME_HZ / 1_000_000) + *WALL_OFFSET.lock()
}

pub fn set_wall_seconds(seconds: u64) {
    *WALL_OFFSET.lock() = (seconds * 1_000_000).saturating_sub(mtime() / (MTIME_HZ / 1_000_000));
}

/// High word to its maximum first, so no half-written value is in the past.
fn set_compare(at: u64) {
    let low = (PLMT + 8) as *mut u32;
    let high = (PLMT + 12) as *mut u32;
    unsafe {
        high.write_volatile(u32::MAX);
        low.write_volatile(at as u32);
        high.write_volatile((at >> 32) as u32);
    }
}

/// Interrupts start when the first task is resumed.
pub fn init() {
    let first = mtime() + PERIOD;
    *NEXT.lock() = first;
    set_compare(first);
    unsafe { asm!("csrs mie, {0}", in(reg) MTIE) };
}

/// Counts every period that has passed, so time held with interrupts masked
/// is late but not lost.
pub(super) fn interrupt() {
    let mut passed = 0;
    {
        let mut next = NEXT.lock();
        while *next <= mtime() {
            *next += PERIOD;
            passed += 1;
        }
        set_compare(*next);
    }
    // One hart, interrupts masked: a load and a store are enough.
    let polls = POLLS.load(Ordering::Relaxed) + passed;
    let passed = polls / POLLS_PER_TICK;
    POLLS.store(polls % POLLS_PER_TICK, Ordering::Relaxed);
    TICKS.store(ticks() + passed, Ordering::Relaxed);
    if passed != 0 {
        crate::scheduler::tick(passed as u32);
    }
    crate::sound::poll();
    crate::i2c::poll();
    crate::tty::poll();
}
