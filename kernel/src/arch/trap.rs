//! What a trap does. start.S saves the frame and resumes the one returned.

use crate::scheduler::process;
use crate::{arch, console, scheduler, syscall};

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

/// The kernel's own calls, honoured only from its own code.
pub const SYS_YIELD: u32 = 1;
/// The end of a system call: a0 points at the frame to resume.
pub const SYS_RETURN: u32 = 2;
/// Changes nothing, for the self-test.
const SYS_PROBE: u32 = u32::MAX;

extern "C" {
    static __text_start: u8;
    static __text_end: u8;
}

pub fn in_kernel_text(address: u32) -> bool {
    (&raw const __text_start as u32..&raw const __text_end as u32).contains(&address)
}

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
    let in_kernel = in_kernel_text(frame.mepc);
    match (frame.mcause, frame.x[17]) {
        (TIMER_INTERRUPT, _) => arch::timer::interrupt(),
        (ECALL_FROM_M, call) if in_kernel => match call {
            SYS_YIELD => {
                frame.mepc += 4;
                scheduler::set_need_resched();
            }
            SYS_RETURN => *frame = unsafe { *(frame.x[10] as *const TrapFrame) },
            SYS_PROBE => frame.mepc += 4,
            _ => report(frame),
        },
        (ECALL_FROM_M, _) => syscall::enter(frame),
        _ if !in_kernel && scheduler::current_task_is_user() => program_fault(frame),
        _ => report(frame),
    }
    loop {
        if scheduler::need_resched() {
            scheduler::preempt_switch(frame);
        }
        if !process::check_signals(frame) {
            break;
        }
    }
}

/// End the program, with the status a shell shows for the signal.
fn program_fault(frame: &TrapFrame) {
    let (pid, _, name) = process::fault_caller_info();
    println!("{name}[{pid}]: {} at {:08x}, address {:08x}, sp {:08x}",
        cause_name(frame.mcause), frame.mepc, frame.mtval, frame.x[2]);
    let signal = match frame.mcause {
        2 => 4,
        3 => 5,
        0 | 4 | 6 => 7,
        _ => 11,
    };
    process::terminate_current_on_fault(128 + signal);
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
    console::finish();
    unsafe { arch::reboot_to_rom() }
}

#[no_mangle]
extern "C" fn double_fault(cause: u32, epc: u32, tval: u32) -> ! {
    println!("\nKERNEL DOUBLE FAULT: {} (mcause {:08x}) mepc {:08x} mtval {:08x}",
        cause_name(cause), cause, epc, tval);
    console::finish();
    unsafe { arch::reboot_to_rom() }
}
