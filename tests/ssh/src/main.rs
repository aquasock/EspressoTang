// SPDX-License-Identifier: GPL-3.0-or-later
//! The board's SSH code on the PC.
//!
//!     ssh-test serve AUTHORIZED_KEYS RENEW_BYTES   for a real client; says its port
//!     ssh-test attack ROUNDS                       a client that does wrong
//!
//! Its console: a line typed comes back; `flood N` gives N lines, `exit` ends.
mod attack;

use std::io::{ErrorKind, Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

use ssh::{keys, Connection};

pub struct Rng(pub u64);

/// Not random at all: it is a test.
impl ssh::Random for Rng {
    fn fill(&mut self, out: &mut [u8]) {
        for byte in out {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            *byte = (self.0 >> 56) as u8;
        }
    }
}

struct Console {
    line: Vec<u8>,
    shown: Vec<u8>,
    exited: bool,
}

impl Console {
    fn typed(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if byte != b'\r' && byte != b'\n' {
                self.line.push(byte);
                continue;
            }
            let line = String::from_utf8_lossy(&std::mem::take(&mut self.line)).into_owned();
            if line == "exit" {
                self.exited = true;
            } else if let Some(n) = line.strip_prefix("flood ") {
                (0..n.parse::<u32>().unwrap()).for_each(|i| self.shown.extend(format!("line {i}\r\n").bytes()));
            } else {
                self.shown.extend(format!("got {line}\r\n").bytes());
            }
        }
    }
}

fn serve(file: &str, renew: u64) {
    let (authorized, others) = keys::authorized(&std::fs::read_to_string(file).unwrap());
    let host = keys::HostKey::new(&[7; 32]);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    println!("{} {} {} {others}", listener.local_addr().unwrap().port(), host.fingerprint(), authorized.len());
    let start = Instant::now();
    let mut rng = Rng(start.elapsed().as_nanos() as u64 + std::process::id() as u64);
    loop {
        let (mut peer, _) = listener.accept().unwrap();
        peer.set_nonblocking(true).unwrap();
        let now = || start.elapsed().as_millis() as u64;
        let mut c = Connection::new(now(), renew, &mut rng);
        let mut console = Console { line: vec![], shown: vec![], exited: false };
        let mut buffer = [0; 4096];
        let mut gone = false;
        while !gone && !(c.over().is_some() && c.output().is_empty()) {
            let mut idle = true;
            match peer.read(&mut buffer) {
                Ok(0) => gone = true,
                Ok(n) => {
                    c.input(&buffer[..n], now(), &host, &authorized, &mut rng);
                    idle = false;
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(_) => gone = true,
            }
            c.tick(now(), &mut rng);
            let n = c.typed(&mut buffer[..64], &mut rng);
            console.typed(&buffer[..n]);
            let n = c.room().min(console.shown.len());
            c.show(&console.shown[..n], &mut rng);
            console.shown.drain(..n);
            if console.exited && console.shown.is_empty() {
                c.finish(0, now(), &mut rng);
            }
            match peer.write(c.output()) {
                Ok(sent) => c.sent(sent),
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(_) => gone = true,
            }
            if idle && n == 0 {
                std::thread::sleep(Duration::from_micros(200));
            }
        }
        println!("ended: {}", c.over().unwrap_or("closed by the client"));
    }
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.iter().map(|s| s.as_str()).collect::<Vec<_>>()[..] {
        ["serve", file, renew] => serve(file, renew.parse().unwrap()),
        ["attack", rounds] => attack::run(rounds.parse().unwrap()),
        _ => panic!("see the top of main.rs"),
    }
}
