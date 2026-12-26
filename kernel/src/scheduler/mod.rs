//! The scheduler: priorities, round robin within one, preempted by the tick.
//!
//! Ported from EspressoWatch's, which descends from EspressoOS's (see
//! THIRD_PARTY.md). One hart takes away its second core, and with nothing like
//! esp-wifi running on stacks of its own, its foreign-stack repair.

use alloc::collections::BTreeMap;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::arch::context;
use crate::arch::interrupts;
use crate::arch::sync::Mutex;
use crate::arch::timer;
use crate::arch::trap::{TrapFrame, SYS_YIELD};
use crate::prelude::*;

mod policy;
pub mod process;
pub mod task;

use task::{Task, TaskState, Tid};

const QUANTUM_TICKS: u32 = 5;
const IDLE_TID: Tid = 0;
pub const PRIO_DEFAULT: u8 = 20;

struct Scheduler {
    tasks: BTreeMap<Tid, Box<Task>>,
    ready: Vec<Tid>,
    current: Tid,
    next_tid: Tid,
    slice_remaining: u32,
}

impl Scheduler {
    /// Free the exited tasks but `keep`, whose stack may still be in use.
    fn reap_zombies_except(&mut self, keep: Tid) {
        self.tasks.retain(|tid, t| t.state != TaskState::Zombie || *tid == keep);
    }

    /// Whether a ready task has a higher priority than the running one. The
    /// tick asks, so such a task waits at most one tick.
    fn outranked(&self) -> bool {
        let Some(running) = self.tasks.get(&self.current).map(|t| t.priority) else {
            return false;
        };
        self.ready.iter().any(|tid| self.tasks.get(tid).is_some_and(|t| t.priority > running))
    }

    /// Take the running task off the CPU in `state`; the caller reschedules.
    fn park_current(&mut self, state: TaskState) -> Option<&mut Task> {
        let cur = self.current;
        self.ready.retain(|x| *x != cur);
        let t = self.tasks.get_mut(&cur)?;
        t.state = state;
        Some(t)
    }
}

static SCHED: Mutex<Option<Scheduler>> = Mutex::new(None);
static NEED_RESCHED: AtomicBool = AtomicBool::new(false);
static SWITCHES: AtomicU32 = AtomicU32::new(0);
static IDLE_TICKS: AtomicU32 = AtomicU32::new(0);

pub fn set_need_resched() {
    NEED_RESCHED.store(true, Ordering::Relaxed);
}

pub fn need_resched() -> bool {
    NEED_RESCHED.load(Ordering::Relaxed)
}

fn with_sched<R>(f: impl FnOnce(&mut Scheduler) -> R) -> Option<R> {
    SCHED.lock().as_mut().map(f)
}

pub fn init() {
    let idle = Task::new(IDLE_TID, "idle", idle_entry, 0, 4096, 0).expect("idle task");
    // Room for the usual number of tasks, so the tick seldom allocates.
    SLEEPERS.lock().reserve(16);
    let mut tasks = BTreeMap::new();
    tasks.insert(IDLE_TID, idle);
    *SCHED.lock() = Some(Scheduler {
        tasks,
        ready: Vec::with_capacity(16),
        current: IDLE_TID,
        next_tid: IDLE_TID + 1,
        slice_remaining: QUANTUM_TICKS,
    });
}

pub fn spawn(
    name: &str,
    entry: fn(usize),
    arg: usize,
    stack_size: usize,
    priority: u8,
) -> KResult<Tid> {
    let tid = spawn_blocked(name, entry, arg, stack_size, priority)?;
    unblock_task(tid);
    Ok(tid)
}

/// Make a task that waits for `unblock_task`, so that its process can be
/// registered before it runs.
pub fn spawn_blocked(
    name: &str,
    entry: fn(usize),
    arg: usize,
    stack_size: usize,
    priority: u8,
) -> KResult<Tid> {
    let tid = with_sched(|s| {
        s.next_tid += 1;
        s.next_tid - 1
    })
    .ok_or(KError::NotSupported)?;
    // Outside the lock: painting a large stack takes a while.
    let mut task = Task::new(tid, name, entry, arg, stack_size, priority)?;
    task.state = TaskState::Blocked;
    with_sched(|s| s.tasks.insert(tid, task));
    Ok(tid)
}

pub fn yield_now() {
    unsafe { core::arch::asm!("ecall", in("a7") SYS_YIELD) };
}

/// What a yield does: the turn is over.
pub fn end_turn() {
    with_sched(|s| s.slice_remaining = 0);
    set_need_resched();
}

/// Take the running task out for good. It is gone at the next switch, so the
/// caller finishes its business with interrupts masked.
pub fn mark_zombie(code: i32) {
    with_sched(|s| {
        if let Some(t) = s.park_current(TaskState::Zombie) {
            t.exit_code = code;
        }
    });
}

/// End a kernel task.
pub fn exit(code: i32) -> ! {
    interrupts::disable();
    mark_zombie(code);
    yield_now();
    unreachable!("an exited task was resumed");
}

static RESTART_SYSCALL: AtomicBool = AtomicBool::new(false);

/// Leave the current call's frame as it is: the program makes the call again.
pub fn set_restart_syscall() {
    RESTART_SYSCALL.store(true, Ordering::Relaxed);
}

/// Read and clear; system calls run with interrupts masked.
pub fn take_restart_syscall() -> bool {
    let set = RESTART_SYSCALL.load(Ordering::Relaxed);
    RESTART_SYSCALL.store(false, Ordering::Relaxed);
    set
}

/// `passed` periods have gone by, more than one if interrupts were masked.
pub fn tick(passed: u32) {
    let Some((switch, on_idle)) = with_sched(|s| {
        s.slice_remaining = s.slice_remaining.saturating_sub(passed);
        (s.slice_remaining == 0, s.current == IDLE_TID)
    }) else {
        return;
    };
    if on_idle {
        IDLE_TICKS.store(IDLE_TICKS.load(Ordering::Relaxed) + passed, Ordering::Relaxed);
    }
    // Outside `with_sched`: this takes SLEEPERS and then SCHED, the order a
    // task going to sleep takes them in.
    wake_sleepers();
    if switch || with_sched(|s| s.outranked()) == Some(true) {
        set_need_resched();
    }
}

/// Tasks waiting on a deadline, as (absolute tick, tid).
static SLEEPERS: Mutex<Vec<(usize, Tid)>> = Mutex::new(Vec::new());

/// Block the caller until the tick counter reaches `deadline`. It is absolute,
/// so a loop that adds a period to its last deadline does not drift.
pub fn sleep_until_tick(deadline: usize) {
    sleep_until_tick_noswitch(deadline);
    yield_now();
}

fn sleep_until_tick_noswitch(deadline: usize) {
    if deadline <= timer::ticks() {
        return;
    }
    // The entry and the block under one lock: a wake between them would be
    // discarded, and the task would never run again.
    let mut waiters = SLEEPERS.lock();
    let tid = current();
    // A sleep cut short by a signal leaves its entry behind.
    waiters.retain(|&(_, t)| t != tid);
    waiters.push((deadline, tid));
    block_current_noswitch();
}

/// Sleep for at least `ms`, rounded up to whole ticks.
pub fn sleep_ms(ms: u64) {
    sleep_ms_noswitch(ms);
    yield_now();
}

/// The same for a system call, which switches as it returns.
pub fn sleep_ms_noswitch(ms: u64) {
    let ticks = (ms * timer::TICK_HZ as u64).div_ceil(1000).max(1) as usize;
    sleep_until_tick_noswitch(timer::ticks() + ticks);
}

fn wake_sleepers() {
    let now = timer::ticks();
    let mut waiters = SLEEPERS.lock();
    waiters.retain(|&(deadline, tid)| {
        if deadline <= now {
            unblock_task(tid);
        }
        deadline > now
    });
}

pub fn current() -> Tid {
    with_sched(|s| s.current).unwrap_or(IDLE_TID)
}

/// Mark the caller Blocked. The switch happens at the next trap's exit.
pub fn block_current_noswitch() {
    with_sched(|s| {
        s.park_current(TaskState::Blocked);
    });
    set_need_resched();
}

pub fn block_task(tid: Tid) {
    with_sched(|s| {
        if let Some(t) = s.tasks.get_mut(&tid) {
            // An exited task stays exited: nothing could wake it from Blocked.
            if t.state != TaskState::Zombie {
                t.state = TaskState::Blocked;
            }
        }
        s.ready.retain(|x| *x != tid);
    });
    set_need_resched();
}

pub fn set_task_priority(tid: Tid, priority: u8) {
    with_sched(|s| {
        if let Some(t) = s.tasks.get_mut(&tid) {
            t.priority = priority.clamp(1, 40);
        }
    });
}

pub fn set_task_user(tid: Tid, is_user: bool) {
    with_sched(|s| {
        if let Some(t) = s.tasks.get_mut(&tid) {
            t.is_user = is_user;
        }
    });
}

pub fn current_task_is_user() -> bool {
    with_sched(|s| s.tasks.get(&s.current).is_some_and(|t| t.is_user)).unwrap_or(false)
}

/// The running task's stack: its lowest address and its end.
pub fn current_stack_range() -> (usize, usize) {
    with_sched(|s| {
        let t = &s.tasks[&s.current];
        (t.stack_base as usize, t.stack_base as usize + t.stack_size)
    })
    .expect("no scheduler")
}

/// Does nothing to a task that is not Blocked, so a double wake is harmless.
pub fn unblock_task(tid: Tid) {
    with_sched(|s| {
        if let Some(t) = s.tasks.get_mut(&tid) {
            if t.state == TaskState::Blocked {
                t.state = TaskState::Ready;
                s.ready.push(tid);
            }
        }
    });
}

/// From an interrupt: the task runs as it ends, if it is above the running one.
pub fn wake(tid: Tid) {
    unblock_task(tid);
    if with_sched(|s| s.outranked()) == Some(true) {
        set_need_resched();
    }
}

/// Start the first task, on its own stack.
pub fn run() -> ! {
    interrupts::disable();
    let frame = with_sched(|s| {
        let first = policy::next_ready(s).unwrap_or(IDLE_TID);
        s.current = first;
        s.slice_remaining = QUANTUM_TICKS;
        let t = s.tasks.get_mut(&first).unwrap();
        t.state = TaskState::Running;
        context::set_stack_guard(t.stack_base);
        &raw const t.context
    })
    .expect("the scheduler is not initialised");
    unsafe { context::resume_task(frame) }
}

fn idle_entry(_arg: usize) {
    loop {
        unsafe { core::arch::asm!("wfi") };
        yield_now();
    }
}

extern "C" fn task_trampoline(tid: usize) {
    let start = with_sched(|s| s.tasks.get(&(tid as Tid)).map(|t| (t.start_entry, t.start_arg)));
    if let Some(Some((entry, arg))) = start {
        entry(arg);
    }
    exit(0);
}

/// Called at the end of a trap: save the frame as the running task's and put
/// the next one's in its place.
pub fn preempt_switch(frame: &mut TrapFrame) {
    NEED_RESCHED.store(false, Ordering::Relaxed);
    with_sched(|s| {
        let cur = s.current;
        s.reap_zombies_except(cur);
        // One that is only interrupted keeps its place and the rest of its turn.
        let turn_left = if s.outranked() { s.slice_remaining } else { 0 };

        let t = s.tasks.get_mut(&cur).expect("the running task is gone");
        t.context = *frame;
        if t.stack_overflowed() {
            panic!("task {cur} ({}) overflowed its {} byte stack, sp {:08x}",
                t.name, t.stack_size, frame.x[2]);
        }
        if t.state == TaskState::Running {
            t.state = TaskState::Ready;
            t.turn_left = turn_left;
            if cur != IDLE_TID {
                let place = if turn_left != 0 { 0 } else { s.ready.len() };
                s.ready.insert(place, cur);
            }
        }

        let next = policy::next_ready(s).unwrap_or(IDLE_TID);
        s.current = next;
        let t = s.tasks.get_mut(&next).unwrap();
        s.slice_remaining = match core::mem::take(&mut t.turn_left) {
            0 => QUANTUM_TICKS,
            left => left,
        };
        t.state = TaskState::Running;
        if next != cur {
            t.switches = t.switches.wrapping_add(1);
            SWITCHES.store(SWITCHES.load(Ordering::Relaxed).wrapping_add(1), Ordering::Relaxed);
            *frame = t.context;
            context::set_stack_guard(t.stack_base);
        }
    });
}

pub fn switches() -> u32 {
    SWITCHES.load(Ordering::Relaxed)
}

pub fn idle_ticks() -> u32 {
    IDLE_TICKS.load(Ordering::Relaxed)
}

/// The running task for a fatal report, which may have interrupted a holder
/// of the lock.
pub fn current_for_report() -> Tid {
    unsafe { SCHED.peek() }.as_ref().map_or(IDLE_TID, |s| s.current)
}

/// One line a task: what it is, its stack's high-water mark and its switches.
pub fn stacks_report() -> String {
    let rows: Vec<_> = with_sched(|s| {
        s.tasks
            .iter()
            .map(|(tid, t)| {
                (*tid, t.name.clone(), t.state, t.stack_high_water(), t.stack_size, t.switches)
            })
            .collect()
    })
    .unwrap_or_default();
    let mut out = String::from("  pid   tid state      used    size       sw name\n");
    for (tid, name, state, used, size, switches) in rows {
        let pid = process::PROCESS_TABLE.lock().pid_of_tid(tid);
        let pid = pid.map_or(String::from("-"), |p| alloc::format!("{p}"));
        let state = match state {
            TaskState::Ready => "ready",
            TaskState::Running => "run",
            TaskState::Blocked => "blocked",
            TaskState::Zombie => "zombie",
        };
        out += &alloc::format!("{pid:>5} {tid:5} {state:<7} {used:7} {size:7} {switches:8} {name}\n");
    }
    out
}
