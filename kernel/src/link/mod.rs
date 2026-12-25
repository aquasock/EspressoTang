//! The link to the BL616, on the UART the console uses too.
//!
//! The kernel asks for messages with a sequence a terminal does not show. With
//! the BL616 as Sipeed's USB debugger nothing answers, and the UART stays a
//! plain console. When this project's firmware answers, everything on the wire is
//! in messages, the console's bytes among them, until the kernel stops.

mod frame;

use alloc::collections::VecDeque;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};

use crate::arch::{sync::Mutex, timer::uptime_ms};
use crate::prelude::*;
use crate::vfs::devfs::Device;
use crate::{console, scheduler};
use frame::{Decoder, Event, DATA_MAX, WIRE};

const HELLO: u8 = 0x01;
const BYE: u8 = 0x02;
const CONSOLE: u8 = 0x10;
const STATUS: u8 = 0x20;
const ASK: &[u8] = b"\x1b_EspressoTang link 1\x1b\\";
const ANSWER_MS: u64 = 300;

static LINKED: AtomicBool = AtomicBool::new(false);

struct Link {
    decoder: Decoder,
    /// Until when a zero may start the answer to `ASK`.
    asked_until: u64,
    typed: VecDeque<u8>,
    status: Option<Vec<u8>>,
}

static LINK: Mutex<Link> = Mutex::new(Link {
    decoder: Decoder::new(),
    asked_until: 0,
    typed: VecDeque::new(),
    status: None,
});

struct Wire(UnsafeCell<[u8; WIRE]>);
/// Used with interrupts masked only.
unsafe impl Sync for Wire {}
static WIRE_OUT: Wire = Wire(UnsafeCell::new([0; WIRE]));

/// With interrupts masked. Takes no lock, for a trap report's sake.
fn send(kind: u8, data: &[u8]) {
    let wire = unsafe { &mut *WIRE_OUT.0.get() };
    let len = frame::encode(kind, data, wire);
    console::put_all(&wire[..len]);
}

/// The console's bytes. With interrupts masked.
pub fn write(bytes: &[u8]) {
    if LINKED.load(Ordering::Relaxed) {
        bytes.chunks(DATA_MAX).for_each(|part| send(CONSOLE, part));
    } else {
        console::put_all(bytes);
    }
}

/// Go back to plain text, before the kernel stops.
pub fn close() {
    crate::arch::interrupts::critical_section(|| {
        if LINKED.load(Ordering::Relaxed) {
            send(BYE, &[]);
            LINKED.store(false, Ordering::Relaxed);
        }
    });
}

impl Link {
    fn ask(&mut self) {
        LINKED.store(false, Ordering::Relaxed);
        self.decoder = Decoder::new();
        self.asked_until = uptime_ms() + ANSWER_MS;
        console::put_all(ASK);
    }

    fn receive(&mut self, byte: u8) {
        let linked = LINKED.load(Ordering::Relaxed);
        if !linked && uptime_ms() >= self.asked_until {
            self.typed.push_back(byte);
            return;
        }
        match self.decoder.feed(byte) {
            Event::None => {}
            Event::Text => {
                self.typed.push_back(byte);
                // The BL616 thinks the kernel has gone.
                if linked {
                    self.ask();
                }
            }
            Event::Message(HELLO) => LINKED.store(true, Ordering::Relaxed),
            Event::Message(CONSOLE) if linked => self.typed.extend(self.decoder.data()),
            Event::Message(STATUS) if linked => self.status = Some(self.decoder.data().to_vec()),
            Event::Message(_) | Event::Bad => {}
        }
    }
}

/// The next byte typed.
pub fn read_byte() -> Option<u8> {
    let mut link = LINK.lock();
    while link.typed.is_empty() {
        let byte = console::read_uart()?;
        link.receive(byte);
    }
    link.typed.pop_front()
}

pub fn start() {
    LINK.lock().ask();
}

fn wait(what: impl Fn() -> bool) -> bool {
    let end = uptime_ms() + ANSWER_MS;
    while !what() {
        if uptime_ms() > end {
            return false;
        }
        scheduler::sleep_ms(5);
        crate::tty::poll();
    }
    true
}

fn status() -> Option<Vec<u8>> {
    for _ in 0..2 {
        if !LINKED.load(Ordering::Relaxed) {
            start();
            if !wait(|| LINKED.load(Ordering::Relaxed)) {
                return None;
            }
        }
        LINK.lock().status = None;
        crate::arch::interrupts::critical_section(|| send(STATUS, &[]));
        if wait(|| LINK.lock().status.is_some()) {
            return LINK.lock().status.clone();
        }
        // Nothing: ask again from the start.
        LINKED.store(false, Ordering::Relaxed);
    }
    None
}

/// /dev/bl616: how the BL616 is.
pub struct Bl616;

impl Device for Bl616 {
    fn read(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        // One read has it all; a small buffer gets the start.
        if off != 0 {
            return Ok(0);
        }
        let text = status().unwrap_or_else(|| b"bl616: no answer; it is the USB debugger, or has no firmware\n".to_vec());
        let n = text.len().min(buf.len());
        buf[..n].copy_from_slice(&text[..n]);
        Ok(n)
    }

    fn write(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }
}
