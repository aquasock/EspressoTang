// SPDX-License-Identifier: GPL-3.0-or-later
//! TCP/IP, by smoltcp, on the Ethernet frames that the BL616 passes on from
//! Wi-Fi. One task does all of its work; programs wait for it.
//!
//! The shape is EspressoWatch's (kernel/src/drivers/wifi_queue.rs): smoltcp sees
//! two queues in memory, so nothing waits for the radio while the lock is held.

pub mod socket;

use alloc::collections::VecDeque;
use alloc::format;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use smoltcp::iface::{Config, Interface, PollResult, SocketHandle, SocketSet};
use smoltcp::phy::{Device as Phy, DeviceCapabilities, Medium, RxToken, TxToken};
use smoltcp::socket::{dhcpv4, dns, tcp};
use smoltcp::time::Instant;
use smoltcp::wire::{DnsQueryType, EthernetAddress, IpAddress, IpCidr, Ipv4Address, Ipv4Cidr};

use crate::arch::{sync::Mutex, timer::uptime_ms};
use crate::link;
use crate::prelude::*;
use crate::scheduler::{self, process, task::Tid};
use crate::vfs::devfs::Device;

/// Of what has not been worked on yet, either way.
const FRAMES: usize = 64;
const DNS_SERVERS: usize = 3;
/// How long a closed connection may take to say goodbye.
const GOODBYE_MS: u64 = 10_000;
const RESOLVE_MS: u64 = 12_000;

struct Queues {
    received: VecDeque<Vec<u8>>,
    to_send: VecDeque<Vec<u8>>,
}

struct Received(Vec<u8>);
struct Sending<'a>(&'a mut VecDeque<Vec<u8>>);

impl RxToken for Received {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        f(&self.0)
    }
}

impl TxToken for Sending<'_> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        let mut frame = alloc::vec![0; len];
        let result = f(&mut frame);
        self.0.push_back(frame);
        result
    }
}

impl Phy for Queues {
    type RxToken<'a> = Received;
    type TxToken<'a> = Sending<'a>;

    fn receive(&mut self, _now: Instant) -> Option<(Received, Sending<'_>)> {
        if self.to_send.len() >= FRAMES {
            return None;
        }
        Some((Received(self.received.pop_front()?), Sending(&mut self.to_send)))
    }

    fn transmit(&mut self, _now: Instant) -> Option<Sending<'_>> {
        (self.to_send.len() < FRAMES).then_some(Sending(&mut self.to_send))
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut capabilities = DeviceCapabilities::default();
        capabilities.medium = Medium::Ethernet;
        capabilities.max_transmission_unit = link::ETHERNET_MAX;
        capabilities
    }
}

struct Net {
    queues: Queues,
    interface: Interface,
    sockets: SocketSet<'static>,
    dhcp: SocketHandle,
    dns: SocketHandle,
    up: bool,
    address: Option<Ipv4Cidr>,
    router: Option<Ipv4Address>,
    servers: Vec<IpAddress>,
    /// Closed connections, and until when each may linger.
    closing: Vec<(SocketHandle, u64)>,
    /// Ports that programs listen on, each with the sockets that wait there for
    /// a connection, or have one that has not been accepted yet.
    listening: Vec<(u16, Vec<SocketHandle>)>,
    next_port: u16,
}

/// What the BL616 last said, and what it has received.
struct Inbox {
    up: bool,
    mac: [u8; 6],
    seed: u64,
    known: bool,
    frames: VecDeque<Vec<u8>>,
}

static NET: Mutex<Option<Net>> = Mutex::new(None);
static INBOX: Mutex<Inbox> =
    Mutex::new(Inbox { up: false, mac: [0; 6], seed: 0, known: false, frames: VecDeque::new() });
static WAITERS: Mutex<Vec<Tid>> = Mutex::new(Vec::new());
static TASK: AtomicU32 = AtomicU32::new(0);
static WORK: AtomicBool = AtomicBool::new(false);
static DROPPED: AtomicU32 = AtomicU32::new(0);
static FRAMES_IN: AtomicU32 = AtomicU32::new(0);
static FRAMES_OUT: AtomicU32 = AtomicU32::new(0);

fn count(what: &AtomicU32) {
    what.store(what.load(Relaxed).wrapping_add(1), Relaxed);
}

/// Have the task look again now.
fn work() {
    WORK.store(true, Relaxed);
    scheduler::unblock_task(TASK.load(Relaxed) as Tid);
    scheduler::set_need_resched();
}

/// From the link: whether Wi-Fi is joined, its address, and eight random bytes.
/// It says so every two seconds.
pub fn state(up: bool, mac: &[u8; 6], seed: [u8; 8]) {
    let changed = {
        let mut inbox = INBOX.lock();
        // The time is mixed in, so the BL616 alone does not choose the numbers.
        // They hide the start of connections; keys are made from /dev/random.
        inbox.seed = inbox.seed.rotate_left(13) ^ u64::from_le_bytes(seed) ^ crate::arch::mtime();
        let changed = inbox.up != up || inbox.known && inbox.mac != *mac;
        inbox.up = up;
        inbox.mac = *mac;
        inbox.known |= up;
        changed
    };
    if changed {
        work();
    }
}

/// From the link: the BL616 has gone, or started again.
pub fn lost() {
    let was = core::mem::take(&mut INBOX.lock().up);
    if was {
        work();
    }
}

/// From the link: a frame from the network.
pub fn received(frame: &[u8]) {
    let mut inbox = INBOX.lock();
    if inbox.frames.len() >= FRAMES {
        count(&DROPPED);
        return;
    }
    inbox.frames.push_back(frame.to_vec());
    drop(inbox);
    count(&FRAMES_IN);
    work();
}

fn now() -> Instant {
    Instant::from_millis(uptime_ms() as i64)
}

impl Net {
    fn new(mac: [u8; 6], seed: u64) -> Self {
        let mut queues = Queues { received: VecDeque::new(), to_send: VecDeque::new() };
        let mut config = Config::new(EthernetAddress(mac).into());
        config.random_seed = seed;
        let interface = Interface::new(config, &mut queues, now());
        let mut sockets = SocketSet::new(Vec::new());
        let dhcp = sockets.add(dhcpv4::Socket::new());
        let dns = sockets.add(dns::Socket::new(&[], Vec::new()));
        Self {
            queues,
            interface,
            sockets,
            dhcp,
            dns,
            up: false,
            address: None,
            router: None,
            servers: Vec::new(),
            closing: Vec::new(),
            listening: Vec::new(),
            next_port: (seed >> 32) as u16,
        }
    }

    fn port(&mut self) -> u16 {
        self.next_port = self.next_port.wrapping_add(1);
        49152 + self.next_port % 16384
    }

    fn configure(&mut self, config: Option<(Ipv4Cidr, Option<Ipv4Address>, Vec<IpAddress>)>) {
        let (address, router, servers) = config.map_or((None, None, Vec::new()), |(a, r, s)| (Some(a), r, s));
        self.interface.update_ip_addrs(|all| {
            all.clear();
            if let Some(address) = address {
                let _ = all.push(IpCidr::Ipv4(address));
            }
        });
        let routes = self.interface.routes_mut();
        routes.remove_default_ipv4_route();
        if let Some(router) = router {
            let _ = routes.add_default_ipv4_route(router);
        }
        self.sockets.get_mut::<dns::Socket>(self.dns).update_servers(&servers);
        (self.address, self.router, self.servers) = (address, router, servers);
    }

    /// Returns whether a program may find something new.
    fn step(&mut self) -> bool {
        let mut changed = false;
        {
            let mut inbox = INBOX.lock();
            if inbox.up != self.up {
                self.up = inbox.up;
                changed = true;
            }
            if EthernetAddress(inbox.mac) != self.interface.hardware_addr().ethernet_or_panic() {
                self.interface.set_hardware_addr(EthernetAddress(inbox.mac).into());
            }
            self.queues.received.append(&mut inbox.frames);
        }
        if changed {
            self.configure(None);
            self.sockets.get_mut::<dhcpv4::Socket>(self.dhcp).reset();
        }
        if !self.up {
            self.queues.received.clear();
            self.queues.to_send.clear();
        } else if self.interface.poll(now(), &mut self.queues, &mut self.sockets) == PollResult::SocketStateChanged {
            changed = true;
        }
        match self.sockets.get_mut::<dhcpv4::Socket>(self.dhcp).poll() {
            Some(dhcpv4::Event::Configured(config)) => {
                let servers = config.dns_servers.iter().take(DNS_SERVERS).map(|&s| s.into()).collect();
                let (address, router) = (config.address, config.router);
                self.configure(Some((address, router, servers)));
                changed = true;
            }
            Some(dhcpv4::Event::Deconfigured) => {
                self.configure(None);
                changed = true;
            }
            None => {}
        }
        let Self { sockets, closing, listening, .. } = self;
        // Connections that were given up before a program took them.
        for (port, waiting) in listening {
            for &handle in waiting.iter() {
                let socket = sockets.get_mut::<tcp::Socket>(handle);
                if socket.state() == tcp::State::Closed {
                    let _ = socket.listen(*port);
                }
            }
        }
        closing.retain(|&(handle, until)| {
            let state = sockets.get::<tcp::Socket>(handle).state();
            let over = matches!(state, tcp::State::Closed | tcp::State::TimeWait) || uptime_ms() > until;
            if over {
                sockets.remove(handle);
            }
            !over
        });
        changed
    }

    fn delay_ms(&mut self) -> u64 {
        if !self.up {
            return 1000;
        }
        self.interface.poll_delay(now(), &self.sockets).map_or(1000, |d| d.total_millis().min(1000))
    }
}

trait Ethernet {
    fn ethernet_or_panic(self) -> EthernetAddress;
}

impl Ethernet for smoltcp::wire::HardwareAddress {
    /// The only kind there is with only the Ethernet medium compiled in.
    fn ethernet_or_panic(self) -> EthernetAddress {
        let smoltcp::wire::HardwareAddress::Ethernet(address) = self;
        address
    }
}

fn run(_: usize) {
    let mut parts = 0;
    loop {
        WORK.store(false, Relaxed);
        let mut changed = false;
        let mut delay = 1000;
        let mut to_send = VecDeque::new();
        {
            let mut net = NET.lock();
            if net.is_none() {
                let inbox = INBOX.lock();
                if inbox.known {
                    *net = Some(Net::new(inbox.mac, inbox.seed));
                }
            }
            if let Some(net) = net.as_mut() {
                changed = net.step();
                delay = net.delay_ms();
                core::mem::swap(&mut to_send, &mut net.queues.to_send);
            }
        }
        if changed {
            WAITERS.lock().drain(..).for_each(scheduler::unblock_task);
        }
        // Not under the lock: this waits for the UART.
        for frame in to_send {
            count(&FRAMES_OUT);
            link::send_frame(&frame, &mut parts);
        }
        crate::arch::interrupts::critical_section(|| {
            if !WORK.load(Relaxed) && delay > 0 {
                scheduler::sleep_ms_noswitch(delay);
            }
        });
        scheduler::yield_now();
    }
}

pub fn start() {
    let tid = scheduler::spawn_blocked("net", run, 0, 32 * 1024, scheduler::PRIO_DEFAULT + 5).expect("net");
    TASK.store(tid as u32, Relaxed);
    scheduler::unblock_task(tid);
}

/// Try `attempt` until it gives something, the deadline passes or a signal
/// comes.
fn wait<T>(until: Option<u64>, mut attempt: impl FnMut(&mut Net) -> Option<KResult<T>>) -> KResult<T> {
    let mut first = true;
    loop {
        {
            let mut guard = NET.lock();
            let net = guard.as_mut().ok_or(KError::NoNetwork)?;
            if let Some(result) = attempt(net) {
                drop(guard);
                work();
                return result;
            }
            if process::caller_has_signal() {
                return Err(KError::Interrupted);
            }
            let left = until.map_or(1000, |until| until.saturating_sub(uptime_ms()));
            if left == 0 {
                return Err(KError::Timeout);
            }
            let tid = scheduler::current();
            let mut waiters = WAITERS.lock();
            waiters.retain(|&t| t != tid);
            waiters.push(tid);
            scheduler::sleep_ms_noswitch(left.min(1000));
        }
        if core::mem::take(&mut first) {
            work();
        }
        scheduler::yield_now();
    }
}

/// Whether there is an address.
pub fn ready() -> bool {
    NET.lock().as_ref().is_some_and(|net| net.address.is_some())
}

/// The IPv4 address of a name.
pub fn resolve(name: &str) -> KResult<[u8; 4]> {
    let mut query = None;
    let result = wait(Some(uptime_ms() + RESOLVE_MS), |net| {
        if net.address.is_none() || net.servers.is_empty() {
            return Some(Err(KError::NoNetwork));
        }
        let socket = net.sockets.get_mut::<dns::Socket>(net.dns);
        let Some(handle) = query else {
            return match socket.start_query(net.interface.context(), name, DnsQueryType::A) {
                Ok(handle) => {
                    query = Some(handle);
                    None
                }
                Err(_) => Some(Err(KError::InvalidArgument)),
            };
        };
        match socket.get_query_result(handle) {
            Err(dns::GetQueryResultError::Pending) => None,
            Err(dns::GetQueryResultError::Failed) => {
                query = None;
                Some(Err(KError::NotFound))
            }
            Ok(all) => {
                query = None;
                let IpAddress::Ipv4(address) = *all.first()?;
                Some(Ok(address.octets()))
            }
        }
    });
    if let (Some(handle), Some(net)) = (query, NET.lock().as_mut()) {
        net.sockets.get_mut::<dns::Socket>(net.dns).cancel_query(handle);
    }
    result
}

/// /dev/net: the address, and what is known of the network.
pub struct NetDevice;

impl Device for NetDevice {
    fn read(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        if off != 0 {
            return Ok(0);
        }
        let mut text = String::new();
        if let Some(net) = NET.lock().as_ref() {
            if let Some(address) = net.address {
                text += &format!("address: {address}\n");
            } else if net.up {
                text += "address: none yet\n";
            }
            if let Some(router) = net.router {
                text += &format!("router: {router}\n");
            }
            for server in &net.servers {
                text += &format!("names from: {server}\n");
            }
        }
        text += &format!("packets: {} in, {} out, {} dropped\n",
            FRAMES_IN.load(Relaxed), FRAMES_OUT.load(Relaxed), DROPPED.load(Relaxed));
        let n = text.len().min(buf.len());
        buf[..n].copy_from_slice(&text.as_bytes()[..n]);
        Ok(n)
    }

    fn write(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }
}
