// SPDX-License-Identifier: GPL-3.0-or-later
//! sshd: the console for one user over the network, by SSH. init starts it when
//! there is a network. Logging in is by the keys in /root/.ssh/authorized_keys
//! only; without one there it does not run. The protocol is the ssh crate's.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use libc::{
    accept, address, bind, close, getpid, listen, mkdir, network_error, open, own_address, println, read, rename, seek,
    set_nonblocking, setpgid, sleep_ms, sockaddr_in, socket, sync, unlink, uptime_ms, winsize, write, Winsize, O_APPEND, O_CREATE,
    O_RDONLY, O_RDWR, O_TRUNC, O_WRONLY, SEEK_END, FIONBIO, ioctl,
};
use ssh::{keys, keys::HostKey, Connection, RENEW_BYTES};

const PORT: u16 = 22;
const AUTHORIZED: &str = "/root/.ssh/authorized_keys";
/// 32 secret bytes as 64 hexadecimal digits.
const HOST_KEY: &str = "/etc/ssh/ssh_host_ed25519_key";
const HOST_KEY_NEW: &str = "/etc/ssh/ssh_host_ed25519_key.new";
/// In memory, and begun again when it is as long as this.
const LOG: &str = "/tmp/sshd.log";
const LOG_MOST: isize = 64 * 1024;
const FILE_MOST: usize = 64 * 1024;

/// Logged in, or trying to. One more takes the place of the first that has been
/// trying for longer than a login takes, so that none can keep the others out by
/// saying nothing.
const CONNECTIONS: usize = 4;
const SLOW_MS: usize = 5_000;
const WAITING: i32 = 8;
/// Typed in a millisecond, as over USB.
const TYPED: usize = 64;
const EAGAIN: isize = -11;

/// The kernel's, a few at a time.
struct Random {
    fd: i32,
    bytes: [u8; 256],
    left: usize,
}

impl ssh::Random for Random {
    fn fill(&mut self, out: &mut [u8]) {
        for byte in out {
            if self.left == 0 {
                if read(self.fd, &mut self.bytes) != self.bytes.len() as isize {
                    // Never go on with less.
                    println!("sshd: no random numbers");
                    libc::exit(1);
                }
                self.left = self.bytes.len();
            }
            self.left -= 1;
            *byte = core::mem::take(&mut self.bytes[self.left]);
        }
    }
}

fn read_file(path: &str) -> Result<String, isize> {
    let fd = open(path, O_RDONLY);
    if fd < 0 {
        return Err(fd);
    }
    let (mut all, mut part) = (Vec::new(), [0; 1024]);
    let result = loop {
        match read(fd as i32, &mut part) {
            0 => break Ok(()),
            n if n < 0 => break Err(n),
            n => all.extend_from_slice(&part[..n as usize]),
        }
        if all.len() > FILE_MOST {
            break Err(-5);
        }
    };
    close(fd as i32);
    result.and_then(|()| String::from_utf8(all).map_err(|_| -5))
}

fn authorized() -> (Vec<[u8; 32]>, usize) {
    read_file(AUTHORIZED).map(|text| keys::authorized(&text)).unwrap_or_default()
}

fn from_hex(text: &str) -> Option<[u8; 32]> {
    let text = text.trim_end().as_bytes();
    let mut key = [0; 32];
    if text.len() != 64 {
        return None;
    }
    for (byte, pair) in key.iter_mut().zip(text.chunks(2)) {
        let digit = |c: u8| (c as char).to_digit(16);
        *byte = (digit(pair[0])? << 4 | digit(pair[1])?) as u8;
    }
    Some(key)
}

/// The one on the card, or a new one if there is none. One that cannot be read
/// is not replaced: clients would take the board for another.
fn host_key(random: &mut Random) -> Result<HostKey, String> {
    match read_file(HOST_KEY) {
        Ok(text) => return from_hex(&text).map(|key| HostKey::new(&key))
            .ok_or(format!("{HOST_KEY} is damaged; without that file a new key is made")),
        Err(-2) => {}
        Err(_) => return Err(format!("cannot read {HOST_KEY}")),
    }
    let mut key = [0; 32];
    ssh::Random::fill(random, &mut key);
    let mut text = String::new();
    for byte in key {
        text += &format!("{byte:02x}");
    }
    text.push('\n');
    mkdir("/etc/ssh");
    unlink(HOST_KEY_NEW);
    let fd = open(HOST_KEY_NEW, O_WRONLY | O_CREATE | O_TRUNC);
    let written = fd >= 0 && write(fd as i32, text.as_bytes()) == text.len() as isize;
    if fd >= 0 {
        close(fd as i32);
    }
    // On the card in full before it has its name.
    if !written || sync() < 0 || rename(HOST_KEY_NEW, HOST_KEY) < 0 || sync() < 0 {
        return Err(format!("cannot write {HOST_KEY}"));
    }
    Ok(HostKey::new(&key))
}

fn log(from: &sockaddr_in, what: &str) {
    let mut fd = open(LOG, O_WRONLY | O_CREATE | O_APPEND);
    if fd >= 0 && seek(fd as i32, 0, SEEK_END) > LOG_MOST {
        close(fd as i32);
        fd = open(LOG, O_WRONLY | O_CREATE | O_TRUNC);
    }
    if fd >= 0 {
        let [a, b, c, d] = from.sin_addr.to_ne_bytes();
        let line = format!("{} s: {a}.{b}.{c}.{d}: {what}\n", uptime_ms() / 1000);
        write(fd as i32, line.as_bytes());
        close(fd as i32);
    }
}

struct Peer {
    fd: i32,
    from: sockaddr_in,
    ssh: Connection,
    /// /dev/share, while it has the console.
    console: Option<i32>,
    logged_in: bool,
    since: usize,
    gone: bool,
    /// A line for the user before the console's.
    notice: String,
}

impl Peer {
    /// Whether anything went either way.
    fn exchange(&mut self, host: &HostKey, keys: &[[u8; 32]], random: &mut Random) -> bool {
        let mut busy = false;
        let mut bytes = [0; 4096];
        match read(self.fd, &mut bytes) {
            EAGAIN => {}
            n if n <= 0 => self.gone = true,
            n => {
                self.ssh.input(&bytes[..n as usize], uptime_ms() as u64, host, keys, random);
                busy = true;
            }
        }
        self.ssh.tick(uptime_ms() as u64, random);
        busy |= self.console(&mut bytes, random);
        while !self.ssh.output().is_empty() && !self.gone {
            match write(self.fd, self.ssh.output()) {
                EAGAIN => break,
                n if n <= 0 => self.gone = true,
                n => {
                    self.ssh.sent(n as usize);
                    busy = true;
                }
            }
        }
        busy
    }

    fn console(&mut self, bytes: &mut [u8], random: &mut Random) -> bool {
        if self.ssh.attached() && self.console.is_none() {
            let fd = open("/dev/share", O_RDWR);
            if fd < 0 {
                self.ssh.end("the console cannot be shared", random);
                return true;
            }
            ioctl(fd as i32, FIONBIO, 1);
            self.console = Some(fd as i32);
            // The console's own, which its programs keep to.
            let own = match winsize(1) {
                Winsize::Known(columns, rows) => Some((columns as u32, rows as u32)),
                _ => None,
            };
            if let (Some((own_columns, own_rows)), Some((columns, rows)), true) = (own, self.ssh.size(), self.ssh.size() != own) {
                self.notice = format!("[The console is {} columns by {} lines, this window {columns} by {rows}. \
                    Long lines look wrong in another width.]\r\n", own_columns, own_rows);
            }
        }
        let Some(fd) = self.console else { return false };
        let typed = self.ssh.typed(&mut bytes[..TYPED], random);
        if typed > 0 {
            write(fd, &bytes[..typed]);
            sleep_ms(1);
        }
        let room = self.ssh.room().min(bytes.len());
        if room == 0 {
            return typed > 0;
        }
        if !self.notice.is_empty() {
            let n = room.min(self.notice.len());
            self.ssh.show(&self.notice.as_bytes()[..n], random);
            self.notice.drain(..n);
            return true;
        }
        match read(fd, &mut bytes[..room]) {
            n if n > 0 => self.ssh.show(&bytes[..n as usize], random),
            0 => self.ssh.finish(0, uptime_ms() as u64, random),
            _ => return typed > 0,
        }
        true
    }

    fn over(&self) -> bool {
        self.gone || self.ssh.over().is_some() && self.ssh.output().is_empty()
    }

    fn close(self) {
        log(&self.from, self.ssh.over().unwrap_or("the connection was closed"));
        if let Some(fd) = self.console {
            close(fd);
        }
        close(self.fd);
    }
}

fn serve(listener: i32, host: HostKey, random: &mut Random) -> ! {
    let mut peers: Vec<Peer> = Vec::new();
    let mut keys = Vec::new();
    loop {
        let mut busy = false;
        if peers.len() <= CONNECTIONS {
            let mut from = address([0; 4], 0);
            let fd = accept(listener, &mut from);
            if fd >= 0 {
                set_nonblocking(fd as i32, true);
                // As the file is now.
                keys = authorized().0;
                let ssh = Connection::new(uptime_ms() as u64, RENEW_BYTES, random);
                peers.push(Peer { fd: fd as i32, from, ssh, console: None, logged_in: false,
                    since: uptime_ms(), gone: false, notice: String::new() });
                busy = true;
            }
        }
        if peers.len() > CONNECTIONS {
            let slow = |peer: &&mut Peer| !peer.logged_in && uptime_ms() - peer.since > SLOW_MS;
            if let Some(peer) = peers.iter_mut().filter(slow).min_by_key(|peer| peer.since) {
                peer.ssh.end("too slow, and others are waiting", random);
            }
        }
        let mut newest = None;
        for (i, peer) in peers.iter_mut().enumerate() {
            busy |= peer.exchange(&host, &keys, random);
            if peer.ssh.logged_in() && !peer.logged_in {
                peer.logged_in = true;
                log(&peer.from, "logged in");
                newest = Some(i);
            }
        }
        // One at a time: whoever comes takes the place of who is there, whose
        // connection may be dead.
        if let Some(newest) = newest {
            for (i, peer) in peers.iter_mut().enumerate() {
                if i != newest && peer.logged_in {
                    peer.ssh.end("another login has taken the console", random);
                    peer.exchange(&host, &keys, random);
                    // It may not read any more.
                    peer.gone = true;
                }
            }
        }
        while let Some(i) = peers.iter().position(Peer::over) {
            peers.swap_remove(i).close();
        }
        if !busy {
            sleep_ms(if peers.is_empty() { 50 } else { 3 });
        }
    }
}

fn start() -> Result<(i32, HostKey, Random), String> {
    let (keys, others) = authorized();
    if keys.is_empty() {
        return Err(format!("no ssh-ed25519 key in {AUTHORIZED}, so nobody could log in"));
    }
    if others > 0 {
        println!("sshd: {} lines of {} are not used: only plain ssh-ed25519 keys are", others, AUTHORIZED);
    }
    let fd = socket(2, 1, 0);
    let ready = if fd < 0 { fd } else {
        match bind(fd as i32, &address([0; 4], PORT)) {
            0 => listen(fd as i32, WAITING),
            error => error,
        }
    };
    if ready < 0 {
        return Err(String::from(if ready == -16 { "it runs already" } else { network_error(ready) }));
    }
    set_nonblocking(fd as i32, true);
    let source = open("/dev/random", O_RDONLY);
    if source < 0 {
        return Err(String::from("no /dev/random"));
    }
    let mut random = Random { fd: source as i32, bytes: [0; 256], left: 0 };
    let host = host_key(&mut random)?;
    Ok((fd as i32, host, random))
}

#[no_mangle]
pub extern "C" fn main(_argc: i32, _argv: *const *const u8) -> i32 {
    // Not the shell's group, whose signals are not for it.
    setpgid(getpid(), getpid());
    match start() {
        Ok((listener, host, mut random)) => {
            // Its own keys first: this waits for the first random numbers.
            let mut first = [0; 1];
            ssh::Random::fill(&mut random, &mut first);
            let [a, b, c, d] = own_address().unwrap_or_default();
            // On a line of its own, whatever is being typed.
            println!("\nsshd: ssh root@{}.{}.{}.{}, host key {}", a, b, c, d, host.fingerprint());
            serve(listener, host, &mut random)
        }
        Err(why) => {
            println!("\nsshd: {}", why);
            1
        }
    }
}
