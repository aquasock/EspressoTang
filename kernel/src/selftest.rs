//! Checks of what the rest of the kernel will stand on.

use alloc::vec::Vec;
use portable_atomic::{AtomicU32, Ordering};

use crate::{arch, heap};

struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
}

/// The short form runs at every boot; `full` adds the soak and most of the DDR3.
pub fn run(full: bool) -> bool {
    let mut pass = ecall() & atomics();
    pass &= heap_churn(if full { 100_000 } else { 5_000 });
    if full {
        pass &= heap_large();
    }
    println!("SELFTEST {}", if pass { "PASS" } else { "FAIL" });
    pass
}

fn ecall() -> bool {
    let mut changed = 0;
    for _ in 0..100_000 {
        changed |= arch::ecall_changes();
    }
    println!("ecall: 100000 calls, registers changed {changed:08x}");
    changed == 0
}

fn atomics() -> bool {
    static CELL: AtomicU32 = AtomicU32::new(5);
    CELL.store(5, Ordering::SeqCst);
    let ok = CELL.fetch_add(7, Ordering::SeqCst) == 5
        && CELL.compare_exchange(12, 40, Ordering::SeqCst, Ordering::SeqCst) == Ok(12)
        && CELL.compare_exchange(12, 41, Ordering::SeqCst, Ordering::SeqCst) == Err(40)
        && CELL.swap(9, Ordering::SeqCst) == 40
        && CELL.load(Ordering::SeqCst) == 9;
    println!("atomics: {}", if ok { "ok" } else { "WRONG" });
    ok
}

fn filled(block: &[u8], seed: u8) -> bool {
    block.iter().enumerate().all(|(i, &b)| b == seed.wrapping_add(i as u8))
}

/// Random sizes in a thousand slots, each block checked before it is freed.
fn heap_churn(operations: u32) -> bool {
    let before = heap::usage().0;
    let start = arch::mtime();
    let mut rng = Rng(0x5eed_f00d);
    let mut bad = 0;
    {
        let mut slots: Vec<Vec<u8>> = Vec::new();
        slots.resize_with(1000, Vec::new);
        for _ in 0..operations {
            let i = rng.next() as usize % slots.len();
            bad += !filled(&slots[i], i as u8) as u32;
            let size = rng.next() as usize % (1 << (rng.next() % 15));
            slots[i] = (0..size).map(|n| (i as u8).wrapping_add(n as u8)).collect();
        }
        for (i, slot) in slots.iter().enumerate() {
            bad += !filled(slot, i as u8) as u32;
        }
    }
    let leaked = heap::usage().0 as isize - before as isize;
    println!("heap: {operations} blocks in {} ms, {bad} bad, {leaked} bytes leaked",
        arch::millis_since(start));
    bad == 0 && leaked == 0
}

/// One block over most of the heap, every word its own address.
fn heap_large() -> bool {
    const WORDS: usize = (768 << 20) / 4;
    let before = heap::usage().0;
    let start = arch::mtime();
    let mut block: Vec<u32> = Vec::new();
    if block.try_reserve_exact(WORDS).is_err() {
        println!("large block: no room for 768 MiB");
        return false;
    }
    block.extend((0..WORDS as u32).map(|n| n.wrapping_mul(0x9e37_79b1)));
    let bad = block.iter().enumerate()
        .filter(|&(n, &w)| w != (n as u32).wrapping_mul(0x9e37_79b1)).count();
    drop(block);
    let leaked = heap::usage().0 as isize - before as isize;
    println!("large block: 768 MiB in {} ms, {bad} bad words, {leaked} bytes leaked",
        arch::millis_since(start));
    bad == 0 && leaked == 0
}
