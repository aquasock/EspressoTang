//! The console on HDMI: what the UART's console says, in Lumen at twice its
//! size, 90 columns by 35 lines at 1280x720, with 10 pixels left free on every
//! side for displays that cut the edges off.
//!
//! Writing only changes the terminal's grid. A task draws what differs into the
//! page that is not shown and has the FPGA change pages between frames. While a
//! program has the screen (fb.rs) that task leaves it alone.
//!
//! A start shows black until init knows whether the launcher comes first, and then
//! until that has the screen, so that no text is seen on the way to it. The launcher
//! has the same on the way to a game.

mod arrows;
mod boxes;
mod draw;
mod fb;
mod lumen;
mod term;

use core::cell::UnsafeCell;

use portable_atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use crate::arch::{self, interrupts};
use crate::scheduler;
use term::{Cell, Term};
pub use fb::ScreenNode;
pub use term::{COLS, ROWS};

const CTRL: *mut u32 = 0xE801_0000 as *mut u32;
const STATUS: *const u32 = 0xE801_0004 as *const u32;
const BASE: *mut u32 = 0xE801_000C as *mut u32;
const LATE: *const u32 = 0xE801_0010 as *const u32;

const SHOW: u32 = 1 << 0;
/// A page asked for is not shown yet.
const PENDING: u32 = 1 << 1;

/// In the 16 MiB the heap leaves (link.ld).
const PAGES: [usize; 2] = [0x7f00_0000, 0x7f40_0000];
const PERIOD_MS: u64 = 20;
/// What should have taken the screen by then has not: show why.
const BLACK_MS: u32 = 15_000;

struct Bare<T>(UnsafeCell<T>);
unsafe impl<T> Sync for Bare<T> {}

/// Touched only with interrupts masked, by `write` and `Display::draw`.
static TERM: Bare<Term> = Bare(UnsafeCell::new(Term::new()));
/// A fault in `write` reports without coming back to it.
static WRITING: AtomicBool = AtomicBool::new(false);

/// Until `show_console`, or a program has had the screen.
static BLACK: AtomicBool = AtomicBool::new(true);
static BLACK_SINCE_MS: AtomicU32 = AtomicU32::new(0);

struct Display {
    /// What each page has; nothing is known of one that is not `known`.
    drawn: [[[Cell; COLS]; ROWS]; 2],
    known: [bool; 2],
    next: [[Cell; COLS]; ROWS],
    changes: u32,
    longest_us: u32,
}

/// The screen task's, until `show_last`.
static DISPLAY: Bare<Display> = Bare(UnsafeCell::new(Display {
    drawn: [[[Cell::BLANK; COLS]; ROWS]; 2],
    known: [false; 2],
    next: [[Cell::BLANK; COLS]; ROWS],
    changes: 0,
    longest_us: 0,
}));

pub fn write(bytes: &[u8]) {
    interrupts::critical_section(|| {
        if !WRITING.swap(true, Relaxed) {
            unsafe { (*TERM.0.get()).feed(bytes) };
            WRITING.store(false, Relaxed);
        }
    });
}

fn pending() -> bool {
    unsafe { STATUS.read_volatile() & PENDING != 0 }
}

impl Display {
    /// The pages are not as they were left: draw all of them.
    fn forget(&mut self) {
        self.known = [false; 2];
        self.changes = 0;
    }

    /// Draw what changed, and ask for the page it is on.
    fn draw(&mut self) {
        let changed = interrupts::critical_section(|| {
            let term = unsafe { &*TERM.0.get() };
            let changed = term.changes != self.changes;
            if changed {
                self.changes = term.changes;
                term.copy_to(&mut self.next);
            }
            changed
        });
        if !changed {
            return;
        }
        let start = arch::mtime();
        let back = (unsafe { BASE.read_volatile() } as usize == PAGES[0]) as usize;
        let page = unsafe {
            core::slice::from_raw_parts_mut(PAGES[back] as *mut u32, draw::WIDTH * draw::HEIGHT)
        };
        let all = !self.known[back];
        if all {
            page.fill(draw::rgb(Cell::BLANK.bg));
        }
        for (y, (line, drawn)) in self.next.iter().zip(&mut self.drawn[back]).enumerate() {
            for (x, (&cell, drawn)) in line.iter().zip(drawn).enumerate() {
                if all || cell != *drawn {
                    draw::cell(page, x, y, cell);
                    *drawn = cell;
                }
            }
        }
        self.known[back] = true;
        arch::write_back_cache();
        unsafe { BASE.write_volatile(PAGES[back] as u32) };
        let us = (arch::mtime() - start) / (arch::MTIME_HZ / 1_000_000);
        self.longest_us = self.longest_us.max(us as u32);
    }
}

/// Turns the picture on once there is one, so what was in the memory is never
/// seen. A kernel started after another finds it on.
fn enable() {
    unsafe { CTRL.write_volatile(SHOW) };
}

fn run(_: usize) {
    let display = unsafe { &mut *DISPLAY.0.get() };
    loop {
        if now_ms().wrapping_sub(BLACK_SINCE_MS.load(Relaxed)) > BLACK_MS {
            show_console();
        }
        if !BLACK.load(Relaxed) && !pending() {
            fb::unless_taken(|as_left| {
                if !as_left {
                    display.forget();
                }
                if display.changes != 0 {
                    enable();
                }
                display.draw();
            });
        }
        scheduler::sleep_ms(PERIOD_MS);
    }
}

pub fn is_black() -> bool {
    BLACK.load(Relaxed)
}

/// The console may be seen from now on.
pub fn show_console() {
    BLACK.store(false, Relaxed);
}

fn now_ms() -> u32 {
    arch::millis_since(0) as u32
}

fn show_black() {
    BLACK_SINCE_MS.store(now_ms(), Relaxed);
    BLACK.store(true, Relaxed);
    unsafe { CTRL.write_volatile(0) };
}

pub fn start() {
    // The picture is on after another kernel.
    show_black();
    scheduler::spawn("screen", run, 0, 0, scheduler::PRIO_DEFAULT).expect("screen");
}

/// Show the kernel's last words: whatever it was doing, it does not go on.
pub fn show_last() {
    static LAST: AtomicBool = AtomicBool::new(false);
    interrupts::disable();
    // A second time is a fault in here.
    if LAST.swap(true, Relaxed) {
        return;
    }
    let shown = || {
        let start = arch::mtime();
        while pending() && arch::millis_since(start) < 50 {}
    };
    let display = unsafe { &mut *DISPLAY.0.get() };
    shown();
    // The task may have been in the middle of a page.
    display.forget();
    display.draw();
    shown();
    enable();
}

pub fn report() {
    let late = unsafe { LATE.read_volatile() };
    let longest = unsafe { &*DISPLAY.0.get() }.longest_us;
    println!("screen: {late} lines late, longest drawing {longest} us");
}
