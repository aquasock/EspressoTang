//! What a trap does. start.S saves the frame and resumes the one returned.

use crate::{arch, console, scheduler};

/// Laid out by start.S.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TrapFrame {
    pub x: [u32; 32],
    pub mepc: u32,
    pub mstatus: u32,
    pub mcause: u32,
    pub mtval: u32,
}

const _: () = assert!(core::mem::size_of::<TrapFrame>() == 144);

const ECALL_FROM_M: u32 = 11;
const TIMER_INTERRUPT: u32 = 1 << 31 | 7;

/// System call numbers, in a7. Exit and Yield are EspressoOS's.
pub const SYS_EXIT: u32 = 5;
pub const SYS_YIELD: u32 = 14;
/// Changes nothing, for the self-test.
const SYS_PROBE: u32 = u32::MAX;

fn cause_name(cause: u32) -> &'static str {
    match cause {
        0 => "instruction address misaligned",
        1 => "instruction access fault",
        2 => "illegal instruction",
        3 => "breakpoint",
        4 => "load address misaligned",
        5 => "load access fault",
        6 => "store address misaligned",
        7 => "store access fault",
        11 => "ecall",
        32 => "stack overflow",
        c if c >> 31 != 0 => "unexpected interrupt",
        _ => "unknown cause",
    }
}

#[no_mangle]
extern "C" fn trap_handler(frame: &mut TrapFrame) {
    match (frame.mcause, frame.x[17]) {
        (TIMER_INTERRUPT, _) => arch::timer::interrupt(),
        (ECALL_FROM_M, call @ (SYS_EXIT | SYS_YIELD | SYS_PROBE)) => {
            frame.mepc += 4;
            if call != SYS_PROBE {
                scheduler::set_need_resched();
            }
        }
        _ => report(frame),
    }
    if scheduler::need_resched() {
        scheduler::preempt_switch(frame);
    }
}

fn report(frame: &TrapFrame) -> ! {
    const NAMES: [&str; 32] = [
        "zero", "ra", "sp", "gp", "tp", "t0", "t1", "t2", "s0", "s1", "a0", "a1", "a2", "a3",
        "a4", "a5", "a6", "a7", "s2", "s3", "s4", "s5", "s6", "s7", "s8", "s9", "s10", "s11",
        "t3", "t4", "t5", "t6",
    ];
    println!("\nKERNEL TRAP: {} (mcause {:08x})", cause_name(frame.mcause), frame.mcause);
    println!("  mepc {:08x}  mtval {:08x}  mstatus {:08x}", frame.mepc, frame.mtval, frame.mstatus);
    for row in 0..8 {
        for i in row * 4..row * 4 + 4 {
            print!("  {:>4} {:08x}", NAMES[i], frame.x[i]);
        }
        println!();
    }
    println!("  task {}", scheduler::current_for_report());
    println!("KERNEL STOPPED: back to the boot ROM");
    console::flush();
    unsafe { arch::reboot_to_rom() }
}

#[no_mangle]
extern "C" fn double_fault(cause: u32, epc: u32, tval: u32) -> ! {
    println!("\nKERNEL DOUBLE FAULT: {} (mcause {:08x}) mepc {:08x} mtval {:08x}",
        cause_name(cause), cause, epc, tval);
    console::flush();
    unsafe { arch::reboot_to_rom() }
}
