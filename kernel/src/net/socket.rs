// SPDX-License-Identifier: GPL-3.0-or-later
//! Sockets as files, after EspressoWatch's kernel/src/vfs/socket.rs. A read or
//! a connect waits in the kernel, unless the socket was told not to.
//!
//! smoltcp's sockets each take one connection, so one that listens here has
//! several of them, for those that have not been accepted yet.

use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use smoltcp::iface::SocketHandle;
use smoltcp::socket::{icmp, tcp, udp};
use smoltcp::time::Duration;
use smoltcp::wire::{IpAddress, IpEndpoint, Ipv4Address};

use super::{wait, work, Net, GOODBYE_MS, NET};
use crate::arch::{sync::Mutex, timer::uptime_ms};
use crate::prelude::*;
use crate::vfs::{Inode, InodeKind};

const RECEIVE_TIMEOUT: u32 = 0x1006;
const NON_BLOCKING: u32 = 0x5421;
/// Less than the BL616 holds (bl616/src/wifi.c, HELD_MOST), or it would drop some.
const TCP_BUFFER: usize = 16 * 1024;
const PACKETS: usize = 16;
const PACKET_BYTES: usize = 16 * 1024;
const CONNECT_MS: u64 = 10_000;
/// Connections that a program has not accepted yet, and how long each may take
/// to be made and then to be accepted.
const WAITING_MOST: usize = 8;
const WAITING: Duration = Duration::from_secs(10);
/// An accepted one whose other side says nothing for so long is over. It is
/// asked for a sign of life every now and then.
const SILENT: Duration = Duration::from_secs(100);
const ASK: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Tcp,
    Udp,
    Icmp,
}

pub struct Socket {
    kind: Kind,
    handle: SocketHandle,
    remote: Mutex<Option<IpEndpoint>>,
    timeout_ms: AtomicU32,
    non_blocking: AtomicBool,
    /// Of TCP: bound to, or 0.
    port: AtomicU32,
    listens: AtomicBool,
}

fn tcp_socket() -> tcp::Socket<'static> {
    let buffer = || tcp::SocketBuffer::new(alloc::vec![0; TCP_BUFFER]);
    tcp::Socket::new(buffer(), buffer())
}

fn listener(port: u16) -> KResult<tcp::Socket<'static>> {
    let mut socket = tcp_socket();
    socket.set_timeout(Some(WAITING));
    socket.listen(port).map_err(|_| KError::InvalidArgument)?;
    Ok(socket)
}

impl Socket {
    pub fn open(kind: Kind) -> KResult<Arc<Socket>> {
        let mut guard = NET.lock();
        let net = guard.as_mut().ok_or(KError::NoNetwork)?;
        let handle = match kind {
            Kind::Tcp => net.sockets.add(tcp_socket()),
            Kind::Udp => {
                let buffer = || udp::PacketBuffer::new(
                    alloc::vec![udp::PacketMetadata::EMPTY; PACKETS], alloc::vec![0; PACKET_BYTES]);
                let mut socket = udp::Socket::new(buffer(), buffer());
                let _ = socket.bind(net.port());
                net.sockets.add(socket)
            }
            Kind::Icmp => {
                let buffer = || icmp::PacketBuffer::new(
                    alloc::vec![icmp::PacketMetadata::EMPTY; PACKETS], alloc::vec![0; PACKET_BYTES]);
                net.sockets.add(icmp::Socket::new(buffer(), buffer()))
            }
        };
        Ok(Self::new(kind, handle, None))
    }

    fn new(kind: Kind, handle: SocketHandle, remote: Option<IpEndpoint>) -> Arc<Socket> {
        Arc::new(Socket {
            kind,
            handle,
            remote: Mutex::new(remote),
            timeout_ms: AtomicU32::new(0),
            non_blocking: AtomicBool::new(false),
            port: AtomicU32::new(0),
            listens: AtomicBool::new(false),
        })
    }

    /// `attempt`, once if the socket was told not to wait.
    fn wait<T>(&self, timeout_ms: u64, mut attempt: impl FnMut(&mut Net) -> Option<KResult<T>>) -> KResult<T> {
        let once = self.non_blocking.load(Relaxed);
        wait((timeout_ms > 0).then(|| uptime_ms() + timeout_ms), |net| {
            attempt(net).or(once.then_some(Err(KError::WouldBlock)))
        })
    }

    fn connect_tcp(&self, to: IpEndpoint) -> KResult<()> {
        let mut asked = false;
        let limit = match self.timeout_ms.load(Relaxed) {
            0 => CONNECT_MS,
            ms => ms as u64,
        };
        self.wait(limit, |net| {
            let port = net.port();
            let socket = net.sockets.get_mut::<tcp::Socket>(self.handle);
            match socket.state() {
                tcp::State::Established | tcp::State::CloseWait => Some(Ok(())),
                tcp::State::Closed if asked => Some(Err(KError::Refused)),
                tcp::State::Closed => {
                    asked = true;
                    socket.connect(net.interface.context(), to, port).err().map(|_| Err(KError::InvalidArgument))
                }
                _ => None,
            }
        })
    }
}

impl Inode for Socket {
    fn kind(&self) -> InodeKind {
        InodeKind::Device
    }

    fn size(&self) -> u64 {
        0
    }

    fn connect(&self, address: [u8; 4], port: u16) -> KResult<()> {
        if NET.lock().as_ref().map_or(true, |net| net.address.is_none()) {
            return Err(KError::NoNetwork);
        }
        let to = IpEndpoint::new(IpAddress::Ipv4(Ipv4Address::from(address)), port);
        if self.kind == Kind::Tcp {
            self.connect_tcp(to)?;
        }
        *self.remote.lock() = Some(to);
        Ok(())
    }

    /// For ICMP the number is the one that the replies carry.
    fn bind(&self, port: u16) -> KResult<()> {
        let mut guard = NET.lock();
        let net = guard.as_mut().ok_or(KError::NoNetwork)?;
        match self.kind {
            Kind::Tcp if port == 0 || self.listens.load(Relaxed) => Err(KError::InvalidArgument),
            Kind::Tcp => {
                self.port.store(port as u32, Relaxed);
                Ok(())
            }
            Kind::Udp => {
                let socket = net.sockets.get_mut::<udp::Socket>(self.handle);
                socket.close();
                socket.bind(port).map_err(|_| KError::InvalidArgument)
            }
            Kind::Icmp => net.sockets.get_mut::<icmp::Socket>(self.handle)
                .bind(icmp::Endpoint::Ident(port)).map_err(|_| KError::InvalidArgument),
        }
    }

    fn listen(&self, waiting: usize) -> KResult<()> {
        let port = self.port.load(Relaxed) as u16;
        if port == 0 {
            return Err(KError::InvalidArgument);
        }
        let new = (0..waiting.clamp(1, WAITING_MOST)).map(|_| listener(port)).collect::<KResult<Vec<_>>>()?;
        let mut guard = NET.lock();
        let net = guard.as_mut().ok_or(KError::NoNetwork)?;
        if self.listens.load(Relaxed) {
            return Ok(());
        }
        if net.listening.iter().any(|&(p, _)| p == port) {
            return Err(KError::Busy);
        }
        let waiting = new.into_iter().map(|socket| net.sockets.add(socket)).collect();
        net.listening.push((port, waiting));
        self.listens.store(true, Relaxed);
        Ok(())
    }

    fn accept(&self) -> KResult<(Arc<dyn Inode>, [u8; 4], u16)> {
        if !self.listens.load(Relaxed) {
            return Err(KError::InvalidArgument);
        }
        let port = self.port.load(Relaxed) as u16;
        let (handle, from) = self.wait(self.timeout_ms.load(Relaxed) as u64, |net| {
            let Net { sockets, listening, .. } = net;
            let (_, waiting) = listening.iter_mut().find(|(p, _)| *p == port)?;
            for i in 0..waiting.len() {
                let socket = sockets.get_mut::<tcp::Socket>(waiting[i]);
                let made = matches!(socket.state(), tcp::State::Established | tcp::State::CloseWait);
                if let (true, Some(from)) = (made, socket.remote_endpoint()) {
                    let next = match listener(port) {
                        Ok(next) => next,
                        Err(e) => return Some(Err(e)),
                    };
                    socket.set_timeout(Some(SILENT));
                    socket.set_keep_alive(Some(ASK));
                    // In the order they came, as nearly as can be told.
                    let handle = waiting.remove(i);
                    waiting.push(sockets.add(next));
                    return Some(Ok((handle, from)));
                }
            }
            None
        })?;
        let IpAddress::Ipv4(address) = from.addr;
        Ok((unsize!(Self::new(Kind::Tcp, handle, Some(from)) => dyn Inode), address.octets(), from.port))
    }

    fn read_at(&self, _off: u64, buf: &mut [u8]) -> KResult<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let remote = *self.remote.lock();
        self.wait(self.timeout_ms.load(Relaxed) as u64, |net| match self.kind {
            Kind::Tcp => {
                let socket = net.sockets.get_mut::<tcp::Socket>(self.handle);
                match socket.recv_slice(buf) {
                    Ok(0) => None,
                    Ok(n) => Some(Ok(n)),
                    Err(tcp::RecvError::Finished) => Some(Ok(0)),
                    Err(tcp::RecvError::InvalidState) => Some(Err(KError::IoError)),
                }
            }
            // From the one it is connected to; others' are dropped.
            Kind::Udp => loop {
                match net.sockets.get_mut::<udp::Socket>(self.handle).recv_slice(buf) {
                    Ok((n, from)) if remote.is_none_or(|r| r == from.endpoint) => break Some(Ok(n)),
                    Ok(_) | Err(udp::RecvError::Truncated) => {}
                    Err(udp::RecvError::Exhausted) => break None,
                }
            },
            Kind::Icmp => match net.sockets.get_mut::<icmp::Socket>(self.handle).recv_slice(buf) {
                Ok((n, _)) => Some(Ok(n)),
                Err(_) => None,
            },
        })
    }

    fn write_at(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        let to = (*self.remote.lock()).ok_or(KError::InvalidArgument)?;
        self.wait(0, |net| {
            if net.address.is_none() && self.kind != Kind::Tcp {
                return Some(Err(KError::NoNetwork));
            }
            let full = match self.kind {
                Kind::Tcp => {
                    return match net.sockets.get_mut::<tcp::Socket>(self.handle).send_slice(buf) {
                        Ok(0) if !buf.is_empty() => None,
                        Ok(n) => Some(Ok(n)),
                        Err(_) => Some(Err(KError::BrokenPipe)),
                    };
                }
                Kind::Udp => net.sockets.get_mut::<udp::Socket>(self.handle).send_slice(buf, to)
                    .err().map(|e| e == udp::SendError::BufferFull),
                Kind::Icmp => net.sockets.get_mut::<icmp::Socket>(self.handle).send_slice(buf, to.addr)
                    .err().map(|e| e == icmp::SendError::BufferFull),
            };
            match full {
                None => Some(Ok(buf.len())),
                Some(true) if buf.len() <= PACKET_BYTES => None,
                Some(_) => Some(Err(KError::InvalidArgument)),
            }
        })
    }

    fn ioctl(&self, cmd: u32, arg: usize) -> KResult<usize> {
        match cmd {
            RECEIVE_TIMEOUT => self.timeout_ms.store(arg as u32, Relaxed),
            NON_BLOCKING => self.non_blocking.store(arg != 0, Relaxed),
            _ => return Err(KError::NotSupported),
        }
        Ok(0)
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        if let Some(net) = NET.lock().as_mut() {
            let port = self.port.load(Relaxed) as u16;
            if self.listens.load(Relaxed) {
                if let Some(i) = net.listening.iter().position(|&(p, _)| p == port) {
                    for handle in net.listening.swap_remove(i).1 {
                        net.sockets.get_mut::<tcp::Socket>(handle).abort();
                        net.closing.push((handle, uptime_ms() + GOODBYE_MS));
                    }
                }
            }
            if self.kind == Kind::Tcp {
                net.sockets.get_mut::<tcp::Socket>(self.handle).close();
                net.closing.push((self.handle, uptime_ms() + GOODBYE_MS));
            } else {
                net.sockets.remove(self.handle);
            }
        }
        work();
    }
}
