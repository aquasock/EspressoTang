//! The link to the BL616, on the UART the console uses too.
//!
//! The kernel asks for messages with a sequence a terminal does not show. With
//! the BL616 as Sipeed's USB debugger nothing answers, and the UART stays a
//! plain console. When this project's firmware answers, everything on the wire is
//! in messages, the console's bytes among them, until the kernel stops.

mod frame;
mod parts;

use alloc::collections::VecDeque;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};

use crate::arch::{sync::Mutex, timer::uptime_ms};
use crate::prelude::*;
use crate::vfs::devfs::Device;
use crate::{console, input, net, random, scheduler};
use crate::scheduler::process;
use frame::{Decoder, Event, DATA_MAX, WIRE};
use parts::Joiner;
pub use parts::ETHERNET_MAX;

const HELLO: u8 = 0x01;
const BYE: u8 = 0x02;
const CONSOLE: u8 = 0x10;
const STATUS: u8 = 0x20;
const TAKEN: u8 = 0x21;
const COMMAND: u8 = 0x30;
const OUTPUT: u8 = 0x31;
const DONE: u8 = 0x32;
const KEYBOARD: u8 = 0x40;
const MOUSE: u8 = 0x41;
const PAD: u8 = 0x42;
const NETWORK: u8 = 0x50;
const FRAME: u8 = 0x51;
const ASK: &[u8] = b"\x1b_EspressoTang link 1\x1b\\";
const ANSWER_MS: u64 = 300;
/// The BL616 keeps at most 508 bytes under way; it hears this often of what has
/// been taken out of the FPGA's buffer, and at the end of every look.
const TELL_EVERY: u32 = 128;

static LINKED: AtomicBool = AtomicBool::new(false);

struct Link {
    decoder: Decoder,
    /// Bytes since HELLO, and of those what the BL616 was told.
    taken: u32,
    told: u32,
    joiner: Joiner,
    /// Until when a zero may start the answer to `ASK`.
    asked_until: u64,
    typed: VecDeque<u8>,
    status: Option<Vec<u8>>,
    command: Command,
}

/// The one that was last given to the BL616.
struct Command {
    number: u8,
    running: bool,
    output: VecDeque<u8>,
    code: u8,
}

static LINK: Mutex<Link> = Mutex::new(Link {
    decoder: Decoder::new(),
    taken: 0,
    told: 0,
    joiner: Joiner::new(),
    asked_until: 0,
    typed: VecDeque::new(),
    status: None,
    command: Command { number: 0, running: false, output: VecDeque::new(), code: 0 },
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
    /// What was held or running there is so no more.
    fn lost(&mut self) {
        LINKED.store(false, Ordering::Relaxed);
        input::release();
        net::lost();
        if core::mem::take(&mut self.command.running) {
            self.command.output.extend(b"the BL616 has started again\n");
            self.command.code = 1;
        }
    }

    fn ask(&mut self) {
        self.lost();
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
        self.taken = self.taken.wrapping_add(1);
        match self.decoder.feed(byte) {
            Event::None => {}
            Event::Text => {
                self.typed.push_back(byte);
                // The BL616 thinks the kernel has gone.
                if linked {
                    self.ask();
                }
            }
            Event::Message(HELLO) => {
                LINKED.store(true, Ordering::Relaxed);
                self.taken = 0;
                self.tell();
            }
            Event::Message(CONSOLE) if linked => self.typed.extend(self.decoder.data()),
            Event::Message(STATUS) if linked => self.status = Some(self.decoder.data().to_vec()),
            Event::Message(kind) if linked => self.message(kind),
            Event::Message(_) | Event::Bad => {}
        }
    }

    fn tell(&mut self) {
        self.told = self.taken;
        send(TAKEN, &self.taken.to_le_bytes());
    }

    fn message(&mut self, kind: u8) {
        let Self { decoder, typed, command, joiner, .. } = self;
        match (kind, decoder.data()) {
            (KEYBOARD, report) => input::keyboard(report, |byte| typed.push_back(byte)),
            (MOUSE, data) => input::mouse(data),
            (PAD, data) => input::pad(data),
            (FRAME, part) => {
                if let Some(frame) = joiner.take(part) {
                    net::received(frame);
                }
            }
            (NETWORK, &[up, a, b, c, d, e, f, _signal, ref seed @ ..]) if seed.len() == 8 => {
                let seed = seed.try_into().unwrap();
                random::seed(seed);
                net::state(up != 0, &[a, b, c, d, e, f], seed);
            }
            (OUTPUT, [number, text @ ..]) if command.running && *number == command.number => {
                if command.output.len() < OUTPUT_MAX {
                    command.output.extend(text);
                }
            }
            (DONE, [number, code]) if command.running && *number == command.number => {
                command.running = false;
                command.code = *code;
            }
            _ => {}
        }
    }
}

/// The next byte typed.
pub fn read_byte() -> Option<u8> {
    let mut link = LINK.lock();
    while link.typed.is_empty() {
        let Some(byte) = console::read_uart() else {
            let typed = &mut link.typed;
            input::tick(|byte| typed.push_back(byte));
            break;
        };
        link.receive(byte);
        if link.taken.wrapping_sub(link.told) >= TELL_EVERY && LINKED.load(Ordering::Relaxed) {
            link.tell();
        }
    }
    link.typed.pop_front()
}

/// Tell the BL616 how much room there is, if that has changed.
pub fn tell_taken() {
    let mut link = LINK.lock();
    if link.taken != link.told && LINKED.load(Ordering::Relaxed) {
        link.tell();
    }
}

/// An Ethernet frame for the network; dropped if the BL616 is not there.
/// `count` is the caller's, from one frame to the next.
pub fn send_frame(frame: &[u8], count: &mut u8) {
    parts::split(frame, count, |part| {
        crate::arch::interrupts::critical_section(|| {
            if LINKED.load(Ordering::Relaxed) {
                send(FRAME, part);
            }
        });
    });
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

fn linked() -> bool {
    if !LINKED.load(Ordering::Relaxed) {
        start();
        return wait(|| LINKED.load(Ordering::Relaxed));
    }
    true
}

fn status() -> Option<Vec<u8>> {
    for _ in 0..2 {
        if !linked() {
            return None;
        }
        LINK.lock().status = None;
        crate::arch::interrupts::critical_section(|| send(STATUS, &[]));
        if wait(|| LINK.lock().status.is_some()) {
            return LINK.lock().status.clone();
        }
        // Nothing: ask again from the start.
        LINK.lock().lost();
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

/// /dev/bluetooth: a command for the BL616 is written, and then its output read
/// until it ends. Its status is what the ioctl gives.
pub struct Bluetooth;

const BT_CODE: u32 = 0x7101;
/// Of output nobody reads, this much is kept.
const OUTPUT_MAX: usize = 64 * 1024;

impl Bluetooth {
    fn send(number: u8, text: &[u8]) {
        let mut data = [0; DATA_MAX];
        data[0] = number;
        data[1..1 + text.len()].copy_from_slice(text);
        crate::arch::interrupts::critical_section(|| send(COMMAND, &data[..1 + text.len()]));
    }
}

impl Bluetooth {
    fn give(text: &[u8]) -> KResult<()> {
        if text.len() >= DATA_MAX {
            return Err(KError::InvalidArgument);
        }
        if !linked() {
            return Err(KError::NotFound);
        }
        let number = {
            let command = &mut LINK.lock().command;
            command.number = command.number.wrapping_add(1);
            command.running = true;
            command.output.clear();
            command.code = 1;
            command.number
        };
        Self::send(number, text);
        Ok(())
    }
}

/// A command of the kernel's own, that ends at once and well.
pub fn command(text: &str) -> KResult<()> {
    if LINK.lock().command.running {
        return Err(KError::Busy);
    }
    Bluetooth::give(text.as_bytes())?;
    if !wait(|| !LINK.lock().command.running) {
        LINK.lock().command.running = false;
        return Err(KError::Timeout);
    }
    let command = &mut LINK.lock().command;
    if command.code == 0 {
        return Ok(());
    }
    let said: Vec<u8> = command.output.drain(..).collect();
    // Firmware from before these commands says what it knows instead.
    if said.starts_with(b"core: ") {
        print!("{}", String::from_utf8_lossy(&said));
    }
    Err(KError::NotSupported)
}

/// One whose answer nobody will be there for. With interrupts masked.
pub fn command_last(text: &str) {
    Bluetooth::send(0, text.as_bytes());
}

impl Device for Bluetooth {
    fn read(&self, _off: u64, buf: &mut [u8]) -> KResult<usize> {
        loop {
            crate::tty::poll();
            {
                let command = &mut LINK.lock().command;
                let n = command.output.len().min(buf.len());
                if n > 0 || !command.running || buf.is_empty() {
                    buf.iter_mut().zip(command.output.drain(..n)).for_each(|(to, from)| *to = from);
                    return Ok(n);
                }
            }
            if process::caller_has_signal() {
                // Nobody waits for it now. One that only watches ends.
                let number = {
                    let command = &mut LINK.lock().command;
                    command.running = false;
                    command.number
                };
                Self::send(number, &[]);
                return Err(KError::Interrupted);
            }
            scheduler::sleep_ms(10);
        }
    }

    fn write(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        Self::give(buf)?;
        Ok(buf.len())
    }

    fn ioctl(&self, cmd: u32, _arg: usize) -> KResult<usize> {
        match cmd {
            BT_CODE => Ok(LINK.lock().command.code as usize),
            _ => Err(KError::NotSupported),
        }
    }
}
