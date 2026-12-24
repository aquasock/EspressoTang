
use super::task::Tid;
use crate::fs::elf::{Image, LoadedElf};
use crate::arch::sync::Mutex;
use crate::prelude::*;
use alloc::collections::BTreeMap;

pub type Pid = u32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProcessState {
    Running,
    /// Alive, but not scheduled: the job is suspended.
    ///
    /// Distinct from `Zombie` because a stopped process has not finished, cannot be
    /// reaped, and can be resumed. Keeping it out of `Zombie` is what makes `wait`
    /// able to *report* a stop without consuming it, which is the whole mechanism a
    /// shell needs to say "stopped" and later run `fg`.
    Stopped,
    Zombie,
}

pub struct Process {
    pub pid: Pid,
    pub parent_pid: Option<Pid>,
    pub pgid: Pid,
    pub main_task: Tid,
    pub name: String,
    pub state: ProcessState,
    pub exit_code: i32,
    pub children: Vec<Pid>,

    /// The PSRAM slot this program's image occupies, for user processes.
    ///
    /// Replaces the old `elf_load_addr`/`elf_size` pair: nothing is allocated on
    /// the heap any more, the loader takes a slot out of the reserved region and
    /// whoever reaps the process hands it back. If this is not returned the slot is
    /// gone for the rest of the boot -- there are 32.
    pub image: Option<Image>,

    /// Working directory. Per process, not global: two sessions must be able to
    /// `cd` independently, and a child has to inherit its parent's cwd the way it
    /// inherits the fd table.
    ///
    /// Private, like `by_tid` and for the same reason. It has two writers -- `cwd_set`
    /// and `register_process`, which seeds it from the parent -- and once the VFS
    /// resolves relative paths against it, "this string is absolute and normalized"
    /// stops being a nicety and becomes something every path in the kernel depends on.
    /// An invariant with two writers is only as good as the discipline of the second;
    /// an invariant whose field cannot be named from outside this module has no third.
    ///
    /// It costs nothing: the only readers were already in here.
    cwd: String,
    root_dir: String,
    pub uid: u16,
    pub gid: u16,
    pub umask: u16,
    pub nice: i8,
    pub session_id: u32,

    pub pending_signals: u32,
    /// The signal that suspended this process, once `state` is `Stopped`.
    ///
    /// A shell reports it (`Stopped (signal)`), and `SIGCONT` clears it. Zero when
    /// the process is not stopped.
    pub stop_signal: i32,
    pub signal_handlers: [usize; 32],
    pub signal_restorers: [usize; 32],
    pub saved_signal_context: Option<crate::arch::trap::TrapFrame>,
}

unsafe impl Send for Process {}
unsafe impl Sync for Process {}

pub struct ProcessTable {
    pub table: BTreeMap<Pid, Process>,

    /// tid -> pid, the reverse of `Process::main_task`.
    ///
    /// Private, and inside ProcessTable rather than beside it, on purpose. Seven
    /// places used to walk `table` looking for `main_task == current_tid` -- an O(n)
    /// scan under a Mutex that disables interrupts, on the syscall path. A second
    /// `static` map would have fixed the cost and left the two free to drift, with a
    /// lock order to remember. Behind the same guard, mutated by the same methods,
    /// and unnameable from outside this module, they cannot.
    by_tid: BTreeMap<Tid, Pid>,

    pub next_pid: u32,
}

impl ProcessTable {
    /// The pid owning `tid`, if any.
    ///
    /// Takes the tid rather than reading it, so the caller keeps the existing lock
    /// order: `scheduler::current()` locks SCHED, and doing that from in here would
    /// nest PROCESS_TABLE -> SCHED on every syscall.
    pub fn pid_of_tid(&self, tid: Tid) -> Option<Pid> {
        self.by_tid.get(&tid).copied()
    }

    fn insert_process(&mut self, proc: Process) {
        self.by_tid.insert(proc.main_task, proc.pid);
        self.table.insert(proc.pid, proc);
    }

    /// Removes a process and returns it. The only way out of the table: both maps
    /// move together or neither does.
    fn remove_process(&mut self, pid: Pid) -> Option<Process> {
        let proc = self.table.remove(&pid)?;
        self.by_tid.remove(&proc.main_task);
        if let Some(parent) = proc.parent_pid {
            if let Some(p) = self.table.get_mut(&parent) {
                p.children.retain(|c| *c != pid);
            }
        }
        let reparent_to_init = pid != 1 && self.table.contains_key(&1);
        for &child_pid in &proc.children {
            if let Some(child_proc) = self.table.get_mut(&child_pid) {
                child_proc.parent_pid = if reparent_to_init { Some(1) } else { None };
            }
        }
        if reparent_to_init {
            if let Some(init_proc) = self.table.get_mut(&1) {
                for &child_pid in &proc.children {
                    if !init_proc.children.contains(&child_pid) {
                        init_proc.children.push(child_pid);
                    }
                }
            }
        }
        Some(proc)
    }
}

pub static PROCESS_TABLE: Mutex<ProcessTable> = Mutex::new(ProcessTable {
    table: BTreeMap::new(),
    by_tid: BTreeMap::new(),
    next_pid: 1,
});

pub fn get_current_pid() -> Option<Pid> {
    let tid = super::current();
    PROCESS_TABLE.lock().pid_of_tid(tid)
}

/// Detaches an exited child of `parent` and returns (pid, exit code, slot).
///
/// Exists so that sys_wait does not reach into the table itself. It was the one
/// place outside this module that removed a process, which made `by_tid` an
/// invariant maintained by discipline instead of by construction.
pub fn take_zombie_child(parent: Pid) -> Option<(Pid, i32, Option<Image>)> {
    take_zombie_child_matching(parent, 0)
}

pub fn take_zombie_child_matching(
    parent: Pid,
    target_pid: Pid,
) -> Option<(Pid, i32, Option<Image>)> {
    let mut pt = PROCESS_TABLE.lock();
    let child = pt
        .table
        .get(&parent)?
        .children
        .iter()
        .copied()
        .find(|&c| {
            (target_pid == 0 || c == target_pid)
                && pt
                    .table
                    .get(&c)
                    .map(|p| p.state == ProcessState::Zombie)
                    .unwrap_or(false)
        })?;
    let proc = pt.remove_process(child)?;
    Some((proc.pid, proc.exit_code, proc.image))
}

/// Whether `parent` has any children (or `target_pid` specifically when non-zero) left to wait for.
pub fn has_matching_child(parent: Pid, target_pid: Pid) -> bool {
    PROCESS_TABLE
        .lock()
        .table
        .get(&parent)
        .map(|p| {
            if target_pid == 0 {
                !p.children.is_empty()
            } else {
                p.children.contains(&target_pid)
            }
        })
        .unwrap_or(false)
}

/// The group of init and of the shell it starts.
pub const SHELL_GROUP: Pid = 1;

pub fn register_process(
    name: &str,
    tid: Tid,
    is_user: bool,
    image: Option<Image>,
) -> Pid {
    // Outside the lock: scheduler::current() takes SCHED, and this used to call it
    // while holding PROCESS_TABLE -- nesting the two for no reason.
    let current_tid = super::current();

    let mut pt = PROCESS_TABLE.lock();
    let pid = pt.next_pid;
    pt.next_pid += 1;

    // The cwd's second writer. It does not validate, and does not need to: both of its
    // sources are already valid. "/" is, and a parent's cwd is whatever cwd_set last
    // normalized into it -- or, inductively, what ITS parent was registered with. The
    // base case is every process with no parent, which gets the literal.
    //
    // That argument only holds while `cwd_set` and this are the only two writers, which
    // is what the private field buys and why it is private.
    //
    // Note this cannot call cwd_set to reuse its validation even if it wanted to: the
    // guard is already held here, and cwd_set takes it again.
    let parent_pid = pt.pid_of_tid(current_tid);
    let parent_ref = parent_pid.and_then(|p| pt.table.get(&p));
    // What the console's shell starts is a job from its first instruction, not
    // from when the shell gets round to setpgid.
    let pgid = parent_ref
        .filter(|p| !(p.pgid == SHELL_GROUP && p.parent_pid.is_some()))
        .map_or(pid, |p| p.pgid);
    let cwd = parent_ref
        .map(|p| p.cwd.clone())
        .unwrap_or_else(|| String::from("/"));
    let root_dir = parent_ref
        .map(|p| p.root_dir.clone())
        .unwrap_or_else(|| String::from("/"));
    let uid = parent_ref.map(|p| p.uid).unwrap_or(0);
    let gid = parent_ref.map(|p| p.gid).unwrap_or(0);
    let umask = parent_ref.map(|p| p.umask).unwrap_or(0o022);
    let nice = parent_ref.map(|p| p.nice).unwrap_or(0);
    let session_id = parent_ref.map(|p| p.session_id).unwrap_or(0);

    let proc = Process {
        pid,
        parent_pid,
        pgid,
        main_task: tid,
        name: String::from(name),
        state: ProcessState::Running,
        exit_code: 0,
        children: Vec::new(),
        image,
        cwd,
        root_dir,
        uid,
        gid,
        umask,
        nice,
        session_id,
        pending_signals: 0,
        stop_signal: 0,
        signal_handlers: [0; 32],
        signal_restorers: [0; 32],
        saved_signal_context: None,
    };

    pt.insert_process(proc);

    if let Some(p) = parent_pid {
        if let Some(parent_proc) = pt.table.get_mut(&p) {
            parent_proc.children.push(pid);
        }

        crate::vfs::clone_fd_table(p, pid);
    }

    if is_user {
        super::set_task_user(tid, true);
    }

    pid
}

pub fn get_pgid(pid: Pid) -> Option<Pid> {
    PROCESS_TABLE.lock().table.get(&pid).map(|p| p.pgid)
}

pub fn set_pgid(pid: Pid, pgid: Pid) -> KResult<()> {
    let mut pt = PROCESS_TABLE.lock();
    if let Some(proc) = pt.table.get_mut(&pid) {
        proc.pgid = pgid;
        Ok(())
    } else {
        Err(KError::NotFound)
    }
}

pub fn caller_paths() -> Option<(String, String)> {
    let pid = get_current_pid()?;
    PROCESS_TABLE
        .lock()
        .table
        .get(&pid)
        .map(|p| (p.cwd.clone(), p.root_dir.clone()))
}

pub fn caller_creds() -> (u16, u16) {
    match get_current_pid() {
        Some(pid) => PROCESS_TABLE
            .lock()
            .table
            .get(&pid)
            .map(|p| (p.uid, p.gid))
            .unwrap_or((0, 0)),
        None => (0, 0),
    }
}

pub const fn nice_to_prio(nice: i8) -> u8 {
    let p = 20i32 - (nice as i32);
    if p < 1 {
        1
    } else if p > 40 {
        40
    } else {
        p as u8
    }
}

pub fn caller_nice() -> i8 {
    match get_current_pid() {
        Some(pid) => PROCESS_TABLE
            .lock()
            .table
            .get(&pid)
            .map(|p| p.nice)
            .unwrap_or(0),
        None => 0,
    }
}

pub fn caller_umask() -> u16 {
    match get_current_pid() {
        Some(pid) => PROCESS_TABLE
            .lock()
            .table
            .get(&pid)
            .map(|p| p.umask)
            .unwrap_or(0o022),
        None => 0o022,
    }
}

pub fn set_caller_umask(new_mask: u16) -> u16 {
    let masked = new_mask & 0o0777;
    match get_current_pid() {
        Some(pid) => {
            let mut pt = PROCESS_TABLE.lock();
            if let Some(proc) = pt.table.get_mut(&pid) {
                let old = proc.umask;
                proc.umask = masked;
                old
            } else {
                0o022
            }
        }
        None => 0o022,
    }
}

pub fn get_process_nice(target_pid: Pid) -> KResult<i8> {
    let resolved = if target_pid == 0 {
        get_current_pid().ok_or(KError::NotFound)?
    } else {
        target_pid
    };
    PROCESS_TABLE
        .lock()
        .table
        .get(&resolved)
        .map(|p| p.nice)
        .ok_or(KError::NotFound)
}

pub fn set_process_nice(target_pid: Pid, req_nice: i8) -> KResult<()> {
    let caller_pid = get_current_pid();
    let clamped = req_nice.clamp(-20, 19);
    let target = if target_pid == 0 {
        caller_pid.ok_or(KError::NotFound)?
    } else {
        target_pid
    };

    // Preserve lock ordering: inspect/mutate PROCESS_TABLE first, drop it, then update SCHED.
    let tid = {
        let mut pt = PROCESS_TABLE.lock();
        let caller_uid = caller_pid
            .and_then(|cp| pt.table.get(&cp))
            .map(|p| p.uid)
            .unwrap_or(0);
        let proc = pt.table.get_mut(&target).ok_or(KError::NotFound)?;
        if caller_uid != 0 {
            if proc.uid != caller_uid || clamped < proc.nice {
                return Err(KError::PermissionDenied);
            }
        }
        proc.nice = clamped;
        proc.main_task
    };
    super::set_task_priority(tid, nice_to_prio(clamped));
    Ok(())
}

pub fn fault_caller_info() -> (Pid, u16, String) {
    let tid = super::current();
    let pt = PROCESS_TABLE.lock();
    if let Some(pid) = pt.pid_of_tid(tid) {
        if let Some(p) = pt.table.get(&pid) {
            return (pid, p.uid, p.name.clone());
        }
    }
    (0, 0, String::from("user"))
}

/// Reports a stopped child without consuming it, and clears the record.
///
/// Returns `(pid, stop_signal)`. The stop is cleared as it is reported because a
/// shell that has been told once should not be told again on the next `wait`; the
/// process itself is untouched and still stopped, so a second `wait` blocks until
/// something new happens rather than repeating the old news.
pub fn take_stopped_child_matching(parent: Pid, target_pid: Pid) -> Option<(Pid, i32)> {
    let mut pt = PROCESS_TABLE.lock();
    let child = pt.table.get(&parent)?.children.iter().copied().find(|&c| {
        (target_pid == 0 || c == target_pid)
            && pt
                .table
                .get(&c)
                .map(|p| p.state == ProcessState::Stopped && p.stop_signal != 0)
                .unwrap_or(false)
    })?;
    let proc = pt.table.get_mut(&child)?;
    let sig = proc.stop_signal;
    proc.stop_signal = 0;
    Some((child, sig))
}

/// Closes an exiting process's file descriptors as it becomes a zombie, the way
/// Linux's `exit_files` runs in `do_exit` before the parent is notified, instead
/// of leaving them open until the parent reaps it.
///
/// Waiting for the reap deadlocks the `popen` pattern: a parent reading a
/// child's output to EOF before calling `waitpid` never sees EOF, because the
/// exited child still holds the pipe's write end until that `waitpid`. The
/// shell's `$(...)` hit exactly this. Only the fd table is released here; the
/// image slot, heap and frame-sender slot stay until reap because the zombie's
/// task is still running on its stack. `release_resources` still calls
/// `cleanup_process_fds`, which finds the table gone and returns, so paths
/// that end a process without passing through here keep the old behaviour.
pub fn close_files_at_exit(pid: Pid) {
    crate::vfs::cleanup_process_fds(pid);
}

pub fn terminate_current_on_fault(code: i32) {
    let current_tid = super::current();
    super::mark_zombie(code);
    let (exiting_pid, parent_to_wake) = {
        let mut pt = PROCESS_TABLE.lock();
        let current_pid = pt.pid_of_tid(current_tid);
        let parent_pid = match current_pid.and_then(|pid| pt.table.get_mut(&pid)) {
            Some(proc) => {
                proc.state = ProcessState::Zombie;
                proc.exit_code = code;
                proc.parent_pid
            }
            None => None,
        };
        (
            current_pid,
            parent_pid
                .and_then(|p| pt.table.get(&p))
                .map(|p| p.main_task),
        )
    };
    if let Some(pid) = exiting_pid {
        close_files_at_exit(pid);
    }
    if let Some(parent_tid) = parent_to_wake {
        super::unblock_task(parent_tid);
    }
    super::set_need_resched();
}

pub fn set_caller_creds(uid: u16, gid: u16) -> KResult<()> {
    let pid = get_current_pid().ok_or(KError::NotFound)?;
    let mut pt = PROCESS_TABLE.lock();
    let proc = pt.table.get_mut(&pid).ok_or(KError::NotFound)?;
    if proc.uid != 0 && (proc.uid != uid || proc.gid != gid) {
        return Err(KError::PermissionDenied);
    }
    proc.uid = uid;
    proc.gid = gid;
    Ok(())
}

pub fn get_ppid(pid: Pid) -> Pid {
    PROCESS_TABLE
        .lock()
        .table
        .get(&pid)
        .and_then(|p| p.parent_pid)
        .unwrap_or(0)
}

pub fn has_pending_signals(pid: Pid) -> bool {
    PROCESS_TABLE
        .lock()
        .table
        .get(&pid)
        .map(|p| p.pending_signals != 0)
        .unwrap_or(false)
}

/// Queues `sig` for process `pid` and wakes its main task, the same way a
/// terminal `Ctrl+C` delivers `SIGINT` to its foreground job. Returns false
/// for an unknown pid or an invalid signal number.
pub fn deliver_signal_to_pid(pid: Pid, sig: i32) -> bool {
    if pid == 0 || sig <= 0 || sig >= 32 {
        return false;
    }
    let mut pt = PROCESS_TABLE.lock();
    let task = match pt.table.get_mut(&pid) {
        Some(proc) => {
            proc.raise(sig);
            proc.main_task
        }
        None => return false,
    };
    drop(pt);
    crate::scheduler::unblock_task(task);
    crate::scheduler::set_need_resched();
    true
}

pub fn root_set(path: &str) -> KResult<()> {
    let norm = crate::vfs::mount::normalize(path)?;
    let inode = crate::vfs::mount::resolve(&norm)?;
    if inode.kind() != crate::vfs::InodeKind::Dir {
        return Err(KError::NotADirectory);
    }

    let pid = get_current_pid().ok_or(KError::NotFound)?;
    let mut pt = PROCESS_TABLE.lock();
    let proc = pt.table.get_mut(&pid).ok_or(KError::NotFound)?;
    if proc.uid != 0 {
        return Err(KError::PermissionDenied);
    }
    proc.root_dir.clear();
    proc.root_dir.push_str(&norm);
    let inside = if norm == "/" {
        true
    } else {
        proc.cwd == norm
            || (proc.cwd.starts_with(&norm)
                && proc.cwd.as_bytes().get(norm.len()) == Some(&b'/'))
    };
    if !inside {
        proc.cwd = norm;
    }
    Ok(())
}

/// The calling process's working directory, visible relative to its `root_dir`.
pub fn cwd_get() -> String {
    match caller_paths() {
        Some((cwd, root)) => {
            if root == "/" || root.is_empty() {
                cwd
            } else if let Some(rel) = cwd.strip_prefix(&root) {
                if rel.is_empty() {
                    String::from("/")
                } else {
                    String::from(rel)
                }
            } else {
                String::from("/")
            }
        }
        None => String::from("/"),
    }
}

/// Sets the calling process's working directory, normalizing and validating `path`.
///
/// This used to take an already-absolute path on trust, documented and unenforced.
/// That was survivable while the cwd was a shell-local nicety: a bad one made `pwd`
/// lie and nothing else. It stops being survivable when the VFS resolves relative
/// paths against it, because then it is an input to every path resolution in the
/// kernel -- and it would fail open, not closed. `mount::resolve` never re-checks
/// absoluteness after normalize, and `split_components` splits "tmp/foo" into exactly
/// the same components as "/tmp/foo", so a relative cwd would resolve against the root
/// and silently hit the wrong file rather than erroring.
///
/// The normalize MUST stay outside the lock. It reads as a stylistic choice today and
/// it is not: once normalize consults the cwd for relative paths, it calls
/// `cwd_of_caller`, which takes PROCESS_TABLE. Doing that under this function's own
/// guard is same-lock reentry, and this Mutex answers that by wedging the core with
/// interrupts off -- no panic, no message. The guard is bound to a name rather than
/// left as an `if let` scrutinee temporary for the same reason: so that its lifetime
/// is something you can see instead of something you have to know.
pub fn cwd_set(path: &str) -> KResult<()> {
    // Outside the lock. Not a style preference -- see above.
    let norm = crate::vfs::mount::normalize(path)?;
    debug_assert!(
        norm.starts_with('/'),
        "normalize returned a relative path; the cwd would resolve against the root"
    );

    let pid = get_current_pid().ok_or(KError::NotFound)?;
    let mut pt = PROCESS_TABLE.lock();
    let proc = pt.table.get_mut(&pid).ok_or(KError::NotFound)?;
    proc.cwd.clear();
    proc.cwd.push_str(&norm);
    Ok(())
}

/// Returns a removed process's image slot, heap and fd table to their owners,
/// and releases the resources other subsystems hold on its behalf (frame
/// sender slot, emulator mode, audio playback ownership). Every reaping path
/// must use this so a process killed by a signal restores them just as a
/// clean exit does.
pub(crate) fn release_resources(pid: Pid, image: Option<Image>) {
    drop(image);
    crate::user_heap::free_all(pid);
    crate::vfs::cleanup_process_fds(pid);
    // Its children are init's now, and some may have ended already.
    let init = PROCESS_TABLE.lock().table.get(&1).map(|p| p.main_task);
    if let Some(tid) = init {
        super::unblock_task(tid);
    }
}

/// Make a loaded program a child of the caller and let it run.
pub fn start(name: &str, loaded: LoadedElf, priority: u8) -> KResult<Pid> {
    let entry: fn(usize) = unsafe { core::mem::transmute(loaded.entry) };
    let tid = super::spawn_blocked(name, entry, loaded.args, layout::DEFAULT_STACK_SIZE, priority)?;
    let pid = register_process(name, tid, true, Some(loaded.image));
    super::unblock_task(tid);
    Ok(pid)
}

pub fn deliver_signal_to_pgid(pgid: Pid, sig: i32) {
    let members: Vec<Pid> = {
        let pt = PROCESS_TABLE.lock();
        pt.table.values().filter(|p| p.pgid == pgid).map(|p| p.pid).collect()
    };
    for pid in members {
        deliver_signal_to_pid(pid, sig);
    }
}

impl Process {
    /// Mark a signal as waiting. One that resumes does so here, not when the
    /// program next runs, so a parent waiting from now on cannot be told of a
    /// stop that is over.
    pub fn raise(&mut self, sig: i32) {
        self.pending_signals |= 1 << sig;
        if (sig == 9 || sig == 18) && self.state == ProcessState::Stopped {
            self.state = ProcessState::Running;
            self.stop_signal = 0;
        }
    }
}

/// Whether the caller has a signal waiting, which ends a blocking call.
pub fn caller_has_signal() -> bool {
    let tid = super::current();
    let pt = PROCESS_TABLE.lock();
    pt.pid_of_tid(tid).and_then(|pid| pt.table.get(&pid)).is_some_and(|p| {
        // Inside a handler, others that have one wait for it to return.
        (0..32).any(|s| {
            p.pending_signals & 1 << s != 0
                && (p.signal_handlers[s] == 0 || p.saved_signal_context.is_none())
        })
    })
}

/// Whether `[ptr, end)` starts inside the caller's image; its end if so.
pub fn caller_image_end(ptr: usize) -> Option<usize> {
    let pid = get_current_pid()?;
    PROCESS_TABLE.lock().table.get(&pid)?.image.as_ref()?.end_of(ptr)
}

const SIG_IGN: usize = 1;

/// Act on the running program's signals, at the end of a trap that is about to
/// return to its own code. Returns true if the caller must look again: the
/// task was stopped or killed, or a handler was entered.
pub fn check_signals(frame: &mut crate::arch::trap::TrapFrame) -> bool {
    if !super::current_task_is_user() || crate::arch::trap::in_kernel_text(frame.mepc) {
        return false;
    }
    let tid = super::current();
    let mut pt = PROCESS_TABLE.lock();
    let Some(proc) = pt.pid_of_tid(tid).and_then(|pid| pt.table.get_mut(&pid)) else {
        return false;
    };
    // A stopped task can still be woken by an old deadline or an event.
    if proc.state == ProcessState::Stopped {
        drop(pt);
        super::block_task(tid);
        return true;
    }
    if proc.pending_signals == 0 {
        return false;
    }
    let sig = proc.pending_signals.trailing_zeros() as usize;
    let handler = proc.signal_handlers[sig];
    if handler == SIG_IGN {
        proc.pending_signals &= !(1 << sig);
        return true;
    }
    if handler == 0 {
        proc.pending_signals &= !(1 << sig);
        match sig {
            19 | 20 => {
                proc.state = ProcessState::Stopped;
                proc.stop_signal = sig as i32;
                let parent = proc.parent_pid.and_then(|p| pt.table.get(&p)).map(|p| p.main_task);
                drop(pt);
                super::block_task(tid);
                if let Some(t) = parent {
                    super::unblock_task(t);
                }
            }
            2 | 3 | 9 | 13 | 15 => {
                drop(pt);
                terminate_current_on_fault(-(sig as i32));
            }
            _ => {}
        }
        return true;
    }
    if proc.saved_signal_context.is_some() {
        return false;
    }
    proc.pending_signals &= !(1 << sig);
    proc.saved_signal_context = Some(*frame);
    frame.mepc = handler as u32;
    frame.x[10] = sig as u32;
    frame.x[1] = proc.signal_restorers[sig] as u32;
    frame.x[2] &= !15;
    true
}
