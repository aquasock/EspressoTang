//! The switch soak: two tasks that never yield check their own registers and
//! stacks while the timer moves the CPU between them.

use core::hint::black_box;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use crate::arch::{self, timer};
use crate::{heap, scheduler};

struct Spinner {
    rounds: AtomicU32,
    /// 0, a register's number, or `BAD_STACK`.
    fault: AtomicU32,
    done: AtomicU32,
}

const BAD_STACK: u32 = 100;
static SPINNERS: [Spinner; 2] = [const {
    Spinner { rounds: AtomicU32::new(0), fault: AtomicU32::new(0), done: AtomicU32::new(0) }
}; 2];
static STOP: AtomicU32 = AtomicU32::new(0);
static VISITS: AtomicU32 = AtomicU32::new(0);

/// Fill `depth` frames of stack with words of this task's own, then check
/// them on the way back.
#[inline(never)]
fn stack_check(depth: u32, seed: u32) -> bool {
    let mut words = [0u32; 32];
    for (i, w) in words.iter_mut().enumerate() {
        *w = seed ^ (depth << 8 | i as u32);
    }
    let words = black_box(&mut words);
    let below = depth == 0 || stack_check(depth - 1, seed);
    below && words.iter().enumerate().all(|(i, &w)| w == seed ^ (depth << 8 | i as u32))
}

fn spinner(which: usize) {
    let me = &SPINNERS[which];
    let seed = [0x1357_0000, 0xa9b8_c7d6][which];
    while STOP.load(Relaxed) == 0 && me.fault.load(Relaxed) == 0 {
        let register = unsafe { arch::register_soak(STOP.as_ptr(), seed, 20_000) };
        me.fault.store(register, Relaxed);
        for _ in 0..200 {
            if !stack_check(50, seed) {
                me.fault.store(BAD_STACK, Relaxed);
            }
        }
        me.rounds.store(me.rounds.load(Relaxed) + 1, Relaxed);
    }
    me.done.store(1, Relaxed);
}

/// Lives for a moment, so that tasks are made and freed during the soak.
fn visitor(_: usize) {
    VISITS.store(VISITS.load(Relaxed) + 1, Relaxed);
}

pub fn run(seconds: u32) {
    let used = heap::usage().0;
    let (tick0, time0) = (timer::ticks(), arch::mtime());
    let (switches0, idle0) = (scheduler::switches(), scheduler::idle_ticks());
    STOP.store(0, Relaxed);
    VISITS.store(0, Relaxed);
    for (i, s) in SPINNERS.iter().enumerate() {
        s.rounds.store(0, Relaxed);
        s.fault.store(0, Relaxed);
        s.done.store(0, Relaxed);
        scheduler::spawn(["spin0", "spin1"][i], spinner, i, 0, scheduler::PRIO_DEFAULT)
            .expect("spinner");
    }

    let faulty = || SPINNERS.iter().any(|s| s.fault.load(Relaxed) != 0);
    let mut late = 0;
    for second in 1..=seconds {
        scheduler::spawn("visitor", visitor, 0, 0, scheduler::PRIO_DEFAULT + 1).expect("visitor");
        let deadline = tick0 + second as usize * timer::TICK_HZ as usize;
        scheduler::sleep_until_tick(deadline);
        late = late.max(timer::ticks() - deadline);
        if second % 60 == 0 && second != seconds {
            println!("soak: {second} s, rounds {} and {}",
                SPINNERS[0].rounds.load(Relaxed), SPINNERS[1].rounds.load(Relaxed));
        }
        if faulty() {
            break;
        }
    }
    let ticks = (timer::ticks() - tick0) as u64;
    let expected = (arch::mtime() - time0) * timer::TICK_HZ as u64 / arch::MTIME_HZ;
    STOP.store(1, Relaxed);
    let mut waited = 0;
    while SPINNERS.iter().any(|s| s.done.load(Relaxed) == 0) && waited < 200 {
        scheduler::sleep_ms(10);
        waited += 1;
    }
    // Their last switch leaves them to be freed at the one after.
    scheduler::sleep_ms(20);
    scheduler::yield_now();

    let [a, b] = [0, 1].map(|i| SPINNERS[i].rounds.load(Relaxed));
    let [fa, fb] = [0, 1].map(|i| SPINNERS[i].fault.load(Relaxed));
    let leaked = heap::usage().0 as isize - used as isize;
    let visits = VISITS.load(Relaxed);
    println!("soak: {seconds} s, rounds {a} and {b}, faults {fa} and {fb}, {} switches, {} idle ticks",
        scheduler::switches() - switches0, scheduler::idle_ticks() - idle0);
    println!("soak: {ticks} ticks for {expected} by the clock, woken {late} late, {visits} visitors, {leaked} bytes leaked");
    let fair = a.abs_diff(b) * 20 <= a.max(b).max(20);
    let pass = !faulty() && waited < 200 && a.min(b) > 0 && fair && ticks.abs_diff(expected) <= 1
        && late <= 1 && visits == seconds && leaked == 0;
    println!("SOAK {}", if pass { "PASS" } else { "FAIL" });
}

/// Use up this task's stack a little at a time; the switch away must catch it.
pub fn overflow() {
    #[inline(never)]
    #[allow(unconditional_recursion)]
    fn deeper(n: u32) -> u32 {
        let pad = black_box([n; 64]);
        if n % 8 == 0 {
            scheduler::yield_now();
        }
        deeper(n + 1) + pad[7]
    }
    println!("overflowing");
    black_box(deeper(1));
}
