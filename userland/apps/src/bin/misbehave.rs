//! Programs that go wrong on purpose, to test what the kernel does about it.

#![no_std]
#![no_main]

use core::sync::atomic::{AtomicU32, Ordering};
use libc::{arg, getpid, kill, println, signal, sleep_ms, syscall};

static CAUGHT: AtomicU32 = AtomicU32::new(0);

extern "C" fn on_signal(sig: i32) {
    CAUGHT.store(sig as u32, Ordering::Relaxed);
}

unsafe extern "C" fn restorer() -> ! {
    syscall(17, 0, 0, 0, 0, 0, 0);
    loop {}
}

#[inline(never)]
#[allow(unconditional_recursion)]
fn recurse(depth: u32) -> u32 {
    let block = core::hint::black_box([depth; 64]);
    recurse(depth + 1) + block[depth as usize % 64]
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    let what = if argc > 1 { unsafe { arg(argv, 1) } } else { "" };
    match what {
        "null" => unsafe { core::ptr::null_mut::<u32>().write_volatile(1) },
        "jump" => unsafe { core::arch::asm!("jr zero") },
        "illegal" => unsafe { core::arch::asm!("unimp") },
        "overflow" => return recurse(0) as i32,
        "spin" => loop {
            core::hint::spin_loop();
        },
        "signal" => {
            signal(10, on_signal as usize, restorer as usize);
            let before = 0x1234_5678u32;
            kill(getpid(), 10);
            sleep_ms(10);
            let ok = CAUGHT.load(Ordering::Relaxed) == 10 && core::hint::black_box(before) == 0x1234_5678;
            println!("signal handler {}", if ok { "ran and returned" } else { "FAILED" });
            return !ok as i32;
        }
        _ => {
            println!("misbehave null|jump|illegal|overflow|spin|signal");
            return 2;
        }
    }
    println!("still running after {}", what);
    1
}
