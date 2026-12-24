// SPDX-License-Identifier: GPL-3.0-or-later
//! EspressoTang: EspressoOS on the Tang Console 138K's AE350.
#![no_std]
#![no_main]

extern crate alloc;

#[macro_use]
mod console;
mod arch;
mod heap;
mod prelude;
mod scheduler;
mod selftest;
mod soak;

use core::arch::asm;
use core::panic::PanicInfo;

#[no_mangle]
extern "C" fn kernel_main() -> ! {
    heap::init();
    println!("\nEspressoTang {}", env!("CARGO_PKG_VERSION"));
    println!("hart {}  marchid {:08x}  misa {:08x}  mcache_ctl {:08x}",
        arch::csr_read!("mhartid"), arch::csr_read!("marchid"),
        arch::csr_read!("misa"), arch::csr_read!("0x7ca"));
    println!("heap {} MiB", heap::usage().1 >> 20);
    selftest::run(false);
    scheduler::init();
    arch::timer::init();
    scheduler::spawn("monitor", monitor, 0, 0, scheduler::PRIO_DEFAULT + 10).expect("monitor");
    scheduler::run()
}

/// One key, one action, until there is a shell.
fn monitor(_: usize) {
    println!("stack guard {}", if arch::context::stack_guard_on() { "on" } else { "ABSENT" });
    soak::run(2);
    println!("keys: t self-test, s switch soak 1 min, S 10 min, k tasks, o stack overflow, i illegal instruction, b breakpoint, n fault in the handler, p panic, r boot ROM");
    loop {
        let Some(key) = console::read_byte() else {
            scheduler::sleep_ms(10);
            continue;
        };
        match key {
            b't' => {
                selftest::run(true);
            }
            b's' => soak::run(60),
            b'S' => soak::run(600),
            b'k' => print!("{}", scheduler::stacks_report()),
            b'o' => soak::overflow(),
            b'i' => unsafe { asm!("unimp") },
            b'b' => unsafe { asm!("ebreak") },
            // As if a trap were being handled already.
            b'n' => unsafe { asm!("la {0}, __fault_stack_top", "csrw mscratch, {0}", "ebreak", out(reg) _) },
            b'p' => panic!("asked for"),
            b'r' => {
                println!("back to the boot ROM");
                console::flush();
                unsafe { arch::reboot_to_rom() }
            }
            _ => {}
        }
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    println!("\nKERNEL PANIC: {info}");
    println!("KERNEL STOPPED: back to the boot ROM");
    console::flush();
    unsafe { arch::reboot_to_rom() }
}
