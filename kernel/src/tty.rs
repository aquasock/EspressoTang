//! The console terminal, on the UART and the screen.
//!
//! The requests and the meaning of the foreground group are EspressoWatch's
//! (kernel/src/session.rs): with none, the shell owns the terminal, edits its
//! own line and polls; with one, that job does, its reads block, Ctrl-C and
//! Ctrl-Z are signals, and unless it asked for raw bytes its input is echoed
//! and handed over a line at a time.

use alloc::collections::VecDeque;

use crate::arch::sync::Mutex;
use crate::prelude::*;
use crate::scheduler::{self, process, task::Tid};
use crate::vfs::{Inode, InodeKind};
use crate::{arch, console, link, screen};

const TC_RAW: u32 = 0x7001;
const TC_WINSIZE: u32 = 0x7002;
const TC_ISATTY: u32 = 0x7004;
const TC_SETPGRP: u32 = 0x7006;
const TC_GETPGRP: u32 = 0x7007;
/// Linux's number; the count is the result.
const FIONREAD: u32 = 0x541b;

const CTRL_C: u8 = 0x03;
const CTRL_D: u8 = 0x04;
const CTRL_Z: u8 = 0x1a;
/// Three in a row go back to the boot ROM, whatever is running.
const CTRL_BACKSLASH: u8 = 0x1c;
const INPUT_MAX: usize = 64 * 1024;

/// The USB bridge passes on about 85 bytes a millisecond, a sixth of the UART's
/// rate, and drops what overflows its buffer of some 8 KB. So programs write no
/// faster than this, after a burst.
const BYTES_PER_MS: u64 = 64;
const BURST_MS: u64 = 4096 / BYTES_PER_MS;
const CHUNK: usize = 256;

struct Tty {
    /// Ready to be read.
    input: VecDeque<u8>,
    /// Typed by the foreground job's user, not yet ended.
    line: Vec<u8>,
    end_of_file: bool,
    waiters: Vec<Tid>,
    foreground: u32,
    raw: bool,
    escapes: u8,
    /// When the bridge will have passed on what was written, in microseconds.
    drained_at: u64,
}

static TTY: Mutex<Tty> = Mutex::new(Tty {
    input: VecDeque::new(),
    line: Vec::new(),
    end_of_file: false,
    waiters: Vec::new(),
    foreground: 0,
    raw: false,
    escapes: 0,
    drained_at: 0,
});

impl Tty {
    /// Account for `bytes` if the bridge has room for them.
    fn room(&mut self, bytes: usize) -> bool {
        let now = arch::mtime() / (arch::MTIME_HZ / 1_000_000);
        let from = self.drained_at.max(now);
        let room = from - now < BURST_MS * 1000;
        if room {
            self.drained_at = from + bytes as u64 * 1000 / BYTES_PER_MS;
        }
        room
    }

    /// Take one received byte; returns a signal for the foreground group.
    fn receive(&mut self, byte: u8) -> Option<i32> {
        self.escapes = if byte == CTRL_BACKSLASH { self.escapes + 1 } else { 0 };
        if self.escapes == 3 {
            crate::ktest::back_to_rom();
        }
        if self.foreground != 0 {
            match byte {
                CTRL_C => return Some(2),
                CTRL_Z => return Some(20),
                _ if !self.raw => {
                    self.edit(byte);
                    return None;
                }
                _ => {}
            }
        }
        if self.input.len() < INPUT_MAX {
            self.input.push_back(byte);
        }
        None
    }

    fn edit(&mut self, byte: u8) {
        match byte {
            b'\r' | b'\n' => {
                console::write_bytes(b"\r\n");
                self.line.push(b'\n');
                self.input.extend(self.line.drain(..));
            }
            0x08 | 0x7f => {
                if self.line.pop().is_some() {
                    console::write_bytes(b"\x08 \x08");
                }
            }
            CTRL_D if self.line.is_empty() => self.end_of_file = true,
            CTRL_D => self.input.extend(self.line.drain(..)),
            _ if self.line.len() < INPUT_MAX => {
                self.line.push(byte);
                console::write_bytes(&[byte]);
            }
            _ => {}
        }
    }
}

/// Take what the UART has received. The timer calls this every millisecond.
pub fn poll() {
    receive(link::read_byte);
    link::tell_taken();
}

/// From /dev/share. Nobody far away can stop the system: the boot ROM has no
/// network.
pub fn typed(bytes: &[u8]) {
    let mut bytes = bytes.iter().copied().filter(|&b| b != CTRL_BACKSLASH);
    receive(|| bytes.next());
}

fn receive(mut next: impl FnMut() -> Option<u8>) {
    let mut signal = None;
    let group = {
        let mut tty = TTY.lock();
        while let Some(byte) = next() {
            signal = tty.receive(byte).or(signal);
        }
        if !tty.input.is_empty() || tty.end_of_file {
            tty.waiters.drain(..).for_each(scheduler::unblock_task);
        }
        tty.foreground
    };
    if let Some(sig) = signal {
        console::write_bytes(if sig == 2 { b"^C\r\n" } else { b"^Z\r\n" });
        process::deliver_signal_to_pgid(group, sig);
    }
}

pub fn set_foreground(pgid: u32) {
    let mut tty = TTY.lock();
    tty.foreground = pgid;
    // A job that was stopped while it read a password does not turn it back.
    tty.raw = false;
    tty.end_of_file = false;
    tty.waiters.drain(..).for_each(scheduler::unblock_task);
    if pgid == 0 {
        // Typed ahead of the shell's next prompt.
        let Tty { input, line, .. } = &mut *tty;
        input.extend(line.drain(..));
    }
}

struct Console;

pub fn console() -> Arc<dyn Inode> {
    unsize!(Arc::new(Console) => dyn Inode)
}

impl Inode for Console {
    fn kind(&self) -> InodeKind {
        InodeKind::Device
    }

    fn size(&self) -> u64 {
        0
    }

    fn read_at(&self, _off: u64, buf: &mut [u8]) -> KResult<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            poll();
            let group = process::get_current_pid().and_then(process::get_pgid);
            let is_shell = group == Some(process::SHELL_GROUP);
            let mut tty = TTY.lock();
            // Another job waits until it is given the terminal.
            let ours = group == Some(tty.foreground) || is_shell && tty.foreground == 0;
            if ours && !tty.input.is_empty() {
                let whole_line = tty.foreground != 0 && !tty.raw;
                let mut n = 0;
                while n < buf.len() {
                    let Some(byte) = tty.input.pop_front() else { break };
                    buf[n] = byte;
                    n += 1;
                    if whole_line && byte == b'\n' {
                        break;
                    }
                }
                return Ok(n);
            }
            if ours && core::mem::take(&mut tty.end_of_file) {
                return Ok(0);
            }
            if ours && is_shell {
                return Err(KError::WouldBlock);
            }
            if process::caller_has_signal() {
                return Err(KError::Interrupted);
            }
            let tid = scheduler::current();
            tty.waiters.retain(|&t| t != tid);
            tty.waiters.push(tid);
            scheduler::block_current_noswitch();
            drop(tty);
            scheduler::yield_now();
        }
    }

    fn write_at(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        let mut done = 0;
        for part in buf.chunks(CHUNK) {
            while !TTY.lock().room(part.len()) {
                if process::caller_has_signal() {
                    return if done > 0 { Ok(done) } else { Err(KError::Interrupted) };
                }
                scheduler::sleep_ms(1);
            }
            if TTY.lock().raw {
                console::write_bytes(part);
            } else {
                for line in part.split_inclusive(|&b| b == b'\n') {
                    let text = line.strip_suffix(b"\n");
                    console::write_bytes(text.unwrap_or(line));
                    if text.is_some() {
                        console::write_bytes(b"\r\n");
                    }
                }
            }
            done += part.len();
        }
        Ok(done)
    }

    fn truncate(&self, _len: u64) -> KResult<()> {
        Ok(())
    }

    fn ioctl(&self, cmd: u32, arg: usize) -> KResult<usize> {
        match cmd {
            TC_RAW => TTY.lock().raw = arg != 0,
            // The screen's. Nothing says how large a serial line's far end is.
            TC_WINSIZE => return Ok(screen::ROWS << 16 | screen::COLS),
            TC_ISATTY => return Ok(1),
            TC_SETPGRP => set_foreground(arg as u32),
            TC_GETPGRP => return Ok(TTY.lock().foreground as usize),
            FIONREAD => {
                poll();
                return Ok(TTY.lock().input.len());
            }
            _ => return Err(KError::NotSupported),
        }
        Ok(0)
    }
}
