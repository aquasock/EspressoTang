use core::alloc::Layout;

use crate::arch::context::{self, Context};
use crate::prelude::*;

pub type Tid = u32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TaskState {
    Ready,
    Running,
    Blocked,
    Zombie,
}

const STACK_ALIGN: usize = 16;
const STACK_PAINT: u32 = 0xDEAD_BEEF;

pub struct Task {
    pub name: String,
    pub state: TaskState,
    pub priority: u8,
    pub context: Context,
    pub stack_base: *mut u8,
    pub stack_size: usize,
    pub exit_code: i32,
    /// Runs a program, whose code is outside the kernel.
    pub is_user: bool,
    pub switches: u32,
    pub(super) start_entry: fn(usize),
    pub(super) start_arg: usize,
    /// Ticks left of the turn that a task above it cut short, or 0.
    pub(super) turn_left: u32,
}

unsafe impl Send for Task {}

impl Task {
    pub(super) fn new(
        tid: Tid,
        name: &str,
        entry: fn(usize),
        arg: usize,
        stack_size: usize,
        priority: u8,
    ) -> KResult<Box<Task>> {
        let requested = if stack_size == 0 { layout::DEFAULT_STACK_SIZE } else { stack_size };
        let size = requested.next_multiple_of(STACK_ALIGN);
        let stack = Layout::from_size_align(size, STACK_ALIGN).map_err(|_| KError::InvalidArgument)?;
        let base = unsafe { alloc::alloc::alloc(stack) };
        if base.is_null() {
            return Err(KError::NoMem);
        }

        // Paint the whole stack: what the task never touches keeps the pattern,
        // which `stack_high_water` measures and `stack_overflowed` relies on.
        unsafe { core::slice::from_raw_parts_mut(base as *mut u32, size / 4).fill(STACK_PAINT) };
        let context =
            context::init_task_stack(unsafe { base.add(size) }, super::task_trampoline, tid as usize);

        Ok(Box::new(Task {
            name: String::from(name),
            state: TaskState::Ready,
            priority,
            context,
            stack_base: base,
            stack_size: size,
            exit_code: 0,
            is_user: false,
            switches: 0,
            start_entry: entry,
            start_arg: arg,
            turn_left: 0,
        }))
    }

    pub fn stack_high_water(&self) -> usize {
        let words = self.stack_size / 4;
        let p = self.stack_base as *const u32;
        let untouched =
            (0..words).take_while(|&i| unsafe { p.add(i).read_volatile() } == STACK_PAINT).count();
        self.stack_size - untouched * 4
    }

    /// Whether the saved stack pointer has left the stack, or its last word
    /// has been written.
    pub fn stack_overflowed(&self) -> bool {
        let (sp, base) = (self.context.x[2] as usize, self.stack_base as usize);
        sp < base
            || sp > base + self.stack_size
            || unsafe { (self.stack_base as *const u32).read_volatile() } != STACK_PAINT
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        let stack = Layout::from_size_align(self.stack_size, STACK_ALIGN).unwrap();
        unsafe { alloc::alloc::dealloc(self.stack_base, stack) };
    }
}
