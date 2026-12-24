//! A task's saved state is the trap frame it was last interrupted with.

use super::trap::TrapFrame;

pub type Context = TrapFrame;

/// Return to machine mode (MPP) with interrupts on (MPIE).
const MSTATUS_START: u32 = 3 << 11 | 1 << 7;

extern "C" {
    #[link_name = "__global_pointer$"]
    static GLOBAL_POINTER: u8;
    fn resume_frame(frame: *const TrapFrame) -> !;
}

pub fn init_task_stack(stack_top: *mut u8, entry: extern "C" fn(usize), arg: usize) -> Context {
    let mut frame = TrapFrame { x: [0; 32], mepc: 0, mstatus: MSTATUS_START, mcause: 0, mtval: 0 };
    frame.mepc = entry as usize as u32;
    frame.x[2] = stack_top as u32 & !15;
    frame.x[3] = &raw const GLOBAL_POINTER as u32;
    frame.x[10] = arg as u32;
    frame
}

/// A frame that calls `f(arg)` on the stack below `stack_top` with interrupts
/// masked. `f` must not return.
pub fn kernel_call(stack_top: *mut u8, f: extern "C" fn(usize), arg: usize) -> Context {
    let mut frame = init_task_stack(stack_top, f, arg);
    frame.mstatus = 3 << 11;
    frame
}

/// The A25's stack guard, Andes' StackSafe: an instruction that would take sp
/// below the bound traps instead (cause 32), before anything is written there.
/// Every handler stack is above the task stacks, so one bound serves both.
pub fn set_stack_guard(base: *mut u8) {
    const OVERFLOW_IN_MACHINE_MODE: u32 = 1 << 5 | 1 << 0;
    unsafe {
        core::arch::asm!("csrw 0x7c6, zero", "csrw 0x7c7, {0}", "csrw 0x7c6, {1}",
            in(reg) base, in(reg) OVERFLOW_IN_MACHINE_MODE)
    };
}

/// Whether the core kept the guard's setting.
pub fn stack_guard_on() -> bool {
    super::csr_read!("0x7c6") & 1 != 0
}

/// Start running `frame`; the caller's stack is not returned to.
pub unsafe fn resume_task(frame: *const Context) -> ! {
    resume_frame(frame)
}
