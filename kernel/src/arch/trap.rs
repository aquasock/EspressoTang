//! What a trap does. start.S saves the frame and resumes the one returned.

use crate::{arch, console};

/// Laid out by start.S.
#[repr(C)]
pub struct TrapFrame {
    pub x: [u32; 32],
    pub mepc: u32,
    pub mstatus: u32,
    pub mcause: u32,
    pub mtval: u32,
}

const _: () = assert!(core::mem::size_of::<TrapFrame>() == 144);

const ECALL_FROM_M: u32 = 11;
/// The call that changes nothing, for the self-test.
const SYS_PROBE: u32 = 0;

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
        c if c >> 31 != 0 => "unexpected interrupt",
        _ => "unknown cause",
    }
}

#[no_mangle]
extern "C" fn trap_handler(frame: &mut TrapFrame) -> &mut TrapFrame {
    if frame.mcause == ECALL_FROM_M && frame.x[17] == SYS_PROBE {
        frame.mepc += 4;
        return frame;
    }
    report(frame)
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
