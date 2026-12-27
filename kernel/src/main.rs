// SPDX-License-Identifier: GPL-3.0-or-later
//! EspressoTang: EspressoOS on the Tang Console 138K's AE350.
#![no_std]
#![no_main]

extern crate alloc;

#[macro_use]
mod console;
#[macro_use]
mod prelude;
mod arch;
mod calendar;
mod cores;
mod fs;
mod heap;
mod i2c;
mod image;
mod init;
mod input;
mod ktest;
mod led;
mod link;
mod net;
mod random;
mod restart;
mod ring;
mod scheduler;
mod screen;
mod sd;
mod selftest;
mod share;
mod soak;
mod sound;
mod starts;
mod syscall;
mod tty;
mod user_heap;
mod vfs;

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
    screen::start();
    link::start();
    net::start();
    i2c::start();
    led::start();
    sound::start();
    scheduler::spawn("init", init::run, 0, 0, scheduler::PRIO_DEFAULT).expect("init");
    scheduler::run()
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    println!("\nKERNEL PANIC: {info}");
    println!("KERNEL STOPPED: back to the boot ROM");
    console::finish();
    restart::failed()
}
