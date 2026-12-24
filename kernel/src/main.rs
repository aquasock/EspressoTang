// SPDX-License-Identifier: GPL-3.0-or-later
//! EspressoTang: EspressoOS on the Tang Console 138K's AE350.
#![no_std]
#![no_main]

extern crate alloc;

#[macro_use]
mod console;
mod arch;
mod heap;
mod selftest;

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
    monitor()
}

/// One key, one action, until there is a shell.
fn monitor() -> ! {
    println!("keys: t self-test, i illegal instruction, b breakpoint, n fault in the handler, p panic, r boot ROM");
    loop {
        let Some(key) = console::read_byte() else { continue };
        match key {
            b't' => {
                selftest::run(true);
            }
            b'i' => unsafe { asm!("unimp") },
            b'b' => unsafe { asm!("ebreak") },
            b'n' => unsafe { asm!("csrw mscratch, zero", "ebreak") },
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
