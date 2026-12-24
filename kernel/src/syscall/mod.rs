//! System calls: number in a7, arguments in a0 to a5, result in a0.
//!
//! A program's call runs on its own stack, as part of its task but with
//! interrupts masked. So it is not interrupted, as on EspressoWatch, yet it can
//! block: `yield_now` inside it is an ordinary switch.

mod handler;
pub mod table;

use crate::arch::context;
use crate::arch::trap::{TrapFrame, SYS_RETURN};
use crate::prelude::*;
use crate::scheduler::{self, process};

/// Stack a call must have left when it starts.
const ROOM: usize = 12 * 1024;

/// Turn a program's trap into its system call: put its frame on its stack, and
/// resume in `run`.
pub fn enter(frame: &mut TrapFrame) {
    let sp = frame.x[2] as usize;
    let (low, high) = scheduler::current_stack_range();
    if sp > high || sp < low + ROOM {
        println!("system call without stack, sp {sp:08x}");
        process::terminate_current_on_fault(128 + 11);
        return;
    }
    let saved = ((sp - core::mem::size_of::<TrapFrame>()) & !15) as *mut TrapFrame;
    unsafe { saved.write(*frame) };
    *frame = context::kernel_call(saved as *mut u8, run, saved as usize);
}

extern "C" fn run(saved: usize) {
    let frame = unsafe { &mut *(saved as *mut TrapFrame) };
    let args: [usize; 6] = core::array::from_fn(|i| frame.x[10 + i] as usize);
    let result = handler::dispatch(frame.x[17] as usize, &args, frame);
    // Cut short by a signal: made again, if the program outlives it.
    let interrupted = result == KError::Interrupted.as_errno();
    if !scheduler::take_restart_syscall() && !interrupted {
        frame.x[10] = result as u32;
        frame.mepc += 4;
    }
    unsafe {
        core::arch::asm!("ecall", in("a7") SYS_RETURN, in("a0") saved, options(noreturn));
    }
}
