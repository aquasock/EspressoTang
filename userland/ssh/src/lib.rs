// SPDX-License-Identifier: GPL-3.0-or-later
//! The server's side of an SSH connection (RFC 4251 to 4254, 8709 and 8731):
//! bytes from the client go in, bytes for it come out, and between them is one
//! session on one console. It reads and writes nothing itself.
//!
//! One algorithm of each kind: curve25519-sha256, ssh-ed25519 and
//! chacha20-poly1305@openssh.com. Logging in is by key only. A client must know
//! OpenSSH's strict key exchange, against the Terrapin attack; OpenSSH has it
//! since 9.6.
#![no_std]

extern crate alloc;

use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::mem::{replace, take};

use curve25519_dalek::MontgomeryPoint;
use sha2::{Digest, Sha256};
use zeroize::Zeroize;

mod cipher;
pub mod keys;
pub mod wire;

pub use cipher::{Cipher, TAG};
use keys::HostKey;
use wire::{Reader, Writer};

pub const IDENT: &[u8] = b"SSH-2.0-EspressoTang";
const KEX: [&[u8]; 2] = [b"curve25519-sha256", b"curve25519-sha256@libssh.org"];
const STRICT_CLIENT: &[u8] = b"kex-strict-c-v00@openssh.com";
const CIPHER: &[u8] = b"chacha20-poly1305@openssh.com";
/// What a KEXINIT of ours lists: key exchange, host keys, ciphers and MACs each
/// way, compression each way, languages each way. The cipher has its own MAC;
/// the one named is there for clients that look for one, and is never used.
const OFFERS: [&[u8]; 10] = [
    b"curve25519-sha256,curve25519-sha256@libssh.org,kex-strict-s-v00@openssh.com",
    keys::KIND, CIPHER, CIPHER, b"hmac-sha2-256", b"hmac-sha2-256", b"none", b"none", b"", b"",
];
const USER: &[u8] = b"root";

const LOGIN_MS: u64 = 60_000;
const TRIES: u32 = 6;
/// Of authentication requests of any kind.
const REQUESTS: u32 = 20;
/// For the client to close its end.
const GOODBYE_MS: u64 = 3_000;
const RENEW_MS: u64 = 3_600_000;
pub const RENEW_BYTES: u64 = 1 << 30;

const IDENT_MOST: usize = 255;
/// Of a packet, without its length and tag.
const PACKET_MOST: usize = 35_000;
const WINDOW: u32 = 32 * 1024;
const DATA_MOST: u32 = 16 * 1024;
/// Waiting to be sent: when the console is held back, and when it is hopeless.
const OUTPUT_FULL: usize = 32 * 1024;
const OUTPUT_MOST: usize = 256 * 1024;
const SHOWN_MOST: usize = 4096;

pub mod kind {
    pub const DISCONNECT: u8 = 1;
    pub const UNIMPLEMENTED: u8 = 3;
    pub const DEBUG: u8 = 4;
    pub const SERVICE_REQUEST: u8 = 5;
    pub const SERVICE_ACCEPT: u8 = 6;
    pub const KEXINIT: u8 = 20;
    pub const NEWKEYS: u8 = 21;
    pub const ECDH_INIT: u8 = 30;
    pub const ECDH_REPLY: u8 = 31;
    pub const AUTH_REQUEST: u8 = 50;
    pub const AUTH_FAILURE: u8 = 51;
    pub const AUTH_SUCCESS: u8 = 52;
    pub const AUTH_KEY_OK: u8 = 60;
    pub const GLOBAL_REQUEST: u8 = 80;
    pub const REQUEST_FAILURE: u8 = 82;
    pub const CHANNEL_OPEN: u8 = 90;
    pub const CHANNEL_OPEN_CONFIRMATION: u8 = 91;
    pub const CHANNEL_OPEN_FAILURE: u8 = 92;
    pub const WINDOW_ADJUST: u8 = 93;
    pub const DATA: u8 = 94;
    pub const EXTENDED_DATA: u8 = 95;
    pub const EOF: u8 = 96;
    pub const CLOSE: u8 = 97;
    pub const CHANNEL_REQUEST: u8 = 98;
    pub const CHANNEL_SUCCESS: u8 = 99;
    pub const CHANNEL_FAILURE: u8 = 100;
}
use kind::*;

/// Where the secrets come from.
pub trait Random {
    fn fill(&mut self, out: &mut [u8]);
}

/// Why a connection has to end. The number is SSH_MSG_DISCONNECT's.
type Bad = (u32, &'static str);
const PROTOCOL: u32 = 2;
const KEY_EXCHANGE_FAILED: u32 = 3;
const NOT_WHOLE: u32 = 5;
const BY_APPLICATION: u32 = 11;
const NO_MORE_METHODS: u32 = 14;
const MALFORMED: Bad = (PROTOCOL, "a message is not as it should be");
const OUT_OF_PLACE: Bad = (PROTOCOL, "a message is out of its place");

#[derive(PartialEq, Clone, Copy)]
enum Stage {
    /// The client's first line, and the first keys.
    Start,
    Service,
    Login,
    Open,
}

/// A change of keys.
enum Change {
    None,
    /// Ours has been sent, this KEXINIT.
    Asked(Vec<u8>),
    /// Theirs has come too; and whether what follows is a wrong guess of theirs.
    Agreed(Vec<u8>, Vec<u8>, bool),
    /// We use the new keys; these are for what the client sends once it does.
    Ours(Cipher),
}

#[derive(Default)]
struct Channel {
    /// The client's number for it, and what it can take.
    number: u32,
    window: u32,
    packet: u32,
    /// What it may still send, and how much of that is to be given back.
    ours: u32,
    taken: u32,
    shell: bool,
    closed: bool,
}

pub struct Connection {
    input: Vec<u8>,
    output: Vec<u8>,
    /// Held back during a change of keys.
    held: Vec<Vec<u8>>,
    ident: Vec<u8>,
    stage: Stage,
    change: Change,
    session: Option<[u8; 32]>,
    receive: Option<Cipher>,
    send: Option<Cipher>,
    /// Packets each way since the keys were changed, and bytes both ways.
    received: u32,
    sent: u32,
    bytes: u64,
    renew_bytes: u64,
    renewed_at: u64,
    began_at: u64,
    tries: u32,
    requests: u32,
    channel: Option<Channel>,
    size: Option<(u32, u32)>,
    typed: VecDeque<u8>,
    /// When to stop waiting for the client's goodbye.
    until: Option<u64>,
    over: Option<&'static str>,
}

/// The first of the client's that is one of ours (RFC 4253, section 7.1).
fn agreed(theirs: &[u8], ours: &[&[u8]]) -> bool {
    theirs.split(|&b| b == b',').any(|name| ours.contains(&name))
}

impl Connection {
    /// `renew_bytes` is for tests; see `RENEW_BYTES`.
    pub fn new(now: u64, renew_bytes: u64, random: &mut impl Random) -> Self {
        let mut c = Self {
            input: Vec::new(),
            output: [IDENT, b"\r\n"].concat(),
            held: Vec::new(),
            ident: Vec::new(),
            stage: Stage::Start,
            change: Change::None,
            session: None,
            receive: None,
            send: None,
            received: 0,
            sent: 0,
            bytes: 0,
            renew_bytes,
            renewed_at: now,
            began_at: now,
            tries: 0,
            requests: 0,
            channel: None,
            size: None,
            typed: VecDeque::new(),
            until: None,
            over: None,
        };
        c.ask_for_keys(random);
        c
    }

    // What the program around it uses.

    /// Bytes from the client.
    pub fn input(&mut self, bytes: &[u8], now: u64, host: &HostKey, authorized: &[[u8; 32]], random: &mut impl Random) {
        if self.over.is_some() {
            return;
        }
        self.input.extend_from_slice(bytes);
        let mut input = take(&mut self.input);
        let mut done = 0;
        let result = (|| {
            if self.ident.is_empty() {
                let Some(n) = self.first_line(&input)? else { return Ok(()) };
                done = n;
            }
            while self.over.is_none() {
                let Some(packet) = self.packet(&mut input[done..])? else { break };
                let (start, end, n) = packet;
                let payload = input[done + start..done + end].to_vec();
                done += n;
                self.message(&payload, now, host, authorized, random)?;
                self.received = self.received.wrapping_add(1);
                if payload[0] == NEWKEYS {
                    self.received = 0;
                }
                if self.output.len() > OUTPUT_MOST {
                    return Err((PROTOCOL, "too much is waiting to be read"));
                }
            }
            Ok(())
        })();
        input.drain(..done);
        self.input = input;
        if let Err((reason, text)) = result {
            self.disconnect(reason, text, random);
        }
    }

    /// To be called now and then.
    pub fn tick(&mut self, now: u64, random: &mut impl Random) {
        if self.over.is_some() {
        } else if self.stage != Stage::Open && now - self.began_at >= LOGIN_MS {
            self.disconnect(PROTOCOL, "too long without a login", random);
        } else if self.until.is_some_and(|until| now >= until) {
            self.over = Some("ended");
        } else if self.stage == Stage::Open && matches!(self.change, Change::None)
            && (self.bytes >= self.renew_bytes || now - self.renewed_at >= RENEW_MS) {
            self.ask_for_keys(random);
        }
    }

    /// Bytes for the client; `sent` says how many of them have gone.
    pub fn output(&self) -> &[u8] {
        &self.output
    }

    pub fn sent(&mut self, n: usize) {
        self.output.drain(..n);
    }

    /// Why nothing more comes of this one, once its output has gone.
    pub fn over(&self) -> Option<&'static str> {
        self.over
    }

    pub fn logged_in(&self) -> bool {
        self.stage == Stage::Open
    }

    /// Whether the client has asked for the console, and not left it.
    pub fn attached(&self) -> bool {
        self.over.is_none() && self.channel.as_ref().is_some_and(|c| c.shell && !c.closed)
    }

    /// Columns and rows of the client's terminal.
    pub fn size(&self) -> Option<(u32, u32)> {
        self.size
    }

    /// What the client's user has typed, up to so much of it.
    pub fn typed(&mut self, out: &mut [u8], random: &mut impl Random) -> usize {
        let n = self.typed.len().min(out.len());
        for (to, from) in out.iter_mut().zip(self.typed.drain(..n)) {
            *to = from;
        }
        self.give_back(n as u32, random);
        n
    }

    /// How much of the console's output can go to the client now.
    pub fn room(&self) -> usize {
        match &self.channel {
            Some(c) if self.attached() && !self.changing() && self.output.len() < OUTPUT_FULL =>
                (c.window.min(c.packet) as usize).min(SHOWN_MOST),
            _ => 0,
        }
    }

    /// No more than `room`.
    pub fn show(&mut self, text: &[u8], random: &mut impl Random) {
        let Some(c) = self.channel.as_mut().filter(|_| !text.is_empty()) else { return };
        c.window -= text.len() as u32;
        let message = Writer::message(DATA).number(c.number).string(text);
        self.send(message, random);
    }

    /// The console's session has ended.
    pub fn finish(&mut self, status: u32, now: u64, random: &mut impl Random) {
        if !self.attached() {
            return;
        }
        let c = self.channel.as_mut().unwrap();
        c.closed = true;
        let number = c.number;
        self.send(Writer::message(CHANNEL_REQUEST).number(number).string(b"exit-status").byte(0).number(status), random);
        self.send(Writer::message(EOF).number(number), random);
        self.send(Writer::message(CLOSE).number(number), random);
        self.until = Some(now + GOODBYE_MS);
    }

    /// End it from here, and tell the client's user why.
    pub fn end(&mut self, why: &'static str, random: &mut impl Random) {
        if self.over.is_none() {
            self.disconnect(BY_APPLICATION, why, random);
        }
    }

    // Packets.

    /// How long the client's first line is, if it is all there.
    fn first_line(&mut self, input: &[u8]) -> Result<Option<usize>, Bad> {
        let Some(end) = input.iter().take(IDENT_MOST).position(|&b| b == b'\n') else {
            return if input.len() < IDENT_MOST { Ok(None) } else { Err((PROTOCOL, "this is not SSH")) };
        };
        let line = input[..end].strip_suffix(b"\r").unwrap_or(&input[..end]);
        if !line.starts_with(b"SSH-2.0-") {
            return Err((PROTOCOL, "this is not SSH 2.0"));
        }
        self.ident = line.to_vec();
        Ok(Some(end + 1))
    }

    /// If the next packet is all there: its payload's start and end, and its own.
    fn packet(&self, input: &mut [u8]) -> Result<Option<(usize, usize, usize)>, Bad> {
        let Some(first) = input.first_chunk::<4>() else { return Ok(None) };
        let (length, tag) = match &self.receive {
            Some(cipher) => (cipher.length(self.received, *first), TAG),
            None => (u32::from_be_bytes(*first), 0),
        };
        let length = length as usize;
        let aligned = if tag > 0 { length % 8 == 0 } else { length % 8 == 4 };
        if !(8..=PACKET_MOST).contains(&length) || !aligned {
            return Err((NOT_WHOLE, "a packet is damaged"));
        }
        let n = 4 + length + tag;
        let Some(packet) = input.get_mut(..n) else { return Ok(None) };
        if let Some(cipher) = &self.receive {
            if !cipher.open(self.received, packet) {
                return Err((NOT_WHOLE, "a packet is damaged"));
            }
        }
        let padding = packet[4] as usize;
        // At least a type.
        if padding < 4 || 5 + 1 + padding > 4 + length {
            return Err(MALFORMED);
        }
        Ok(Some((5, 4 + length - padding, n)))
    }

    /// Whether ours is under way: until then only that may be sent.
    fn changing(&self) -> bool {
        matches!(self.change, Change::Asked(_) | Change::Agreed(..))
    }

    fn send(&mut self, message: Writer, random: &mut impl Random) {
        let payload = message.0;
        if self.changing() && payload[0] >= AUTH_REQUEST {
            self.held.push(payload);
            return;
        }
        let start = self.output.len();
        let counted = if self.send.is_some() { 1 } else { 5 };
        let padding = 4 + (8 - (counted + payload.len() + 4) % 8) % 8;
        self.output.extend_from_slice(&((1 + payload.len() + padding) as u32).to_be_bytes());
        self.output.push(padding as u8);
        self.output.extend_from_slice(&payload);
        let end = self.output.len();
        self.output.resize(end + padding, 0);
        random.fill(&mut self.output[end..]);
        if let Some(cipher) = &self.send {
            self.output.resize(end + padding + TAG, 0);
            cipher.seal(self.sent, &mut self.output[start..]);
        }
        self.sent = self.sent.wrapping_add(1);
        self.bytes += (self.output.len() - start) as u64;
    }

    fn disconnect(&mut self, reason: u32, text: &'static str, random: &mut impl Random) {
        self.send(Writer::message(DISCONNECT).number(reason).string(text.as_bytes()).string(b""), random);
        self.over = Some(text);
    }

    // Messages.

    fn message(&mut self, payload: &[u8], now: u64, host: &HostKey, authorized: &[[u8; 32]], random: &mut impl Random)
        -> Result<(), Bad>
    {
        self.bytes += payload.len() as u64;
        let mut r = Reader(&payload[1..]);
        match payload[0] {
            DISCONNECT => {
                self.over = Some("the client has gone");
                return Ok(());
            }
            KEXINIT => return self.their_offer(payload, random),
            ECDH_INIT..=49 if matches!(self.change, Change::Agreed(_, _, true)) => {
                if let Change::Agreed(_, _, guessed) = &mut self.change {
                    *guessed = false;
                }
                return Ok(());
            }
            ECDH_INIT => return self.exchange(&mut r, now, host, random),
            NEWKEYS => {
                let Change::Ours(cipher) = replace(&mut self.change, Change::None) else { return Err(OUT_OF_PLACE) };
                self.receive = Some(cipher);
                if self.stage == Stage::Start {
                    self.stage = Stage::Service;
                }
                return Ok(());
            }
            // Strict: nothing else at all before the first keys.
            _ if self.stage == Stage::Start => return Err(OUT_OF_PLACE),
            DISCONNECT..=DEBUG => return Ok(()),
            // Theirs has begun, so only that may come.
            _ if matches!(self.change, Change::Agreed(..) | Change::Ours(_)) => return Err(OUT_OF_PLACE),
            _ => {}
        }
        match (self.stage, payload[0]) {
            (Stage::Service, SERVICE_REQUEST) => {
                if r.string() != Some(b"ssh-userauth") {
                    return Err((7, "no such service"));
                }
                self.stage = Stage::Login;
                self.send(Writer::message(SERVICE_ACCEPT).string(b"ssh-userauth"), random);
            }
            (Stage::Login, AUTH_REQUEST) => return self.login(&mut r, authorized, random),
            // Several may be on their way when one succeeds (RFC 4252, 5.1).
            (Stage::Open, AUTH_REQUEST) => {}
            (Stage::Open, GLOBAL_REQUEST) => {
                r.string().ok_or(MALFORMED)?;
                if r.flag().ok_or(MALFORMED)? {
                    self.send(Writer::message(REQUEST_FAILURE), random);
                }
            }
            (Stage::Open, CHANNEL_OPEN) => return self.open(&mut r, random),
            (Stage::Open, WINDOW_ADJUST..=CHANNEL_REQUEST) => {
                // Ours is number 0.
                if r.number() != Some(0) || self.channel.is_none() {
                    return Err((PROTOCOL, "there is no such channel"));
                }
                return self.channel(payload[0], &mut r, now, random);
            }
            (Stage::Open, _) => self.send(Writer::message(UNIMPLEMENTED).number(self.received), random),
            _ => return Err(OUT_OF_PLACE),
        }
        Ok(())
    }

    fn ask_for_keys(&mut self, random: &mut impl Random) {
        let mut cookie = [0; 16];
        random.fill(&mut cookie);
        let offer = OFFERS.iter().fold(Writer::message(KEXINIT).raw(&cookie), |w, names| w.string(names));
        let offer = offer.byte(0).number(0).0;
        self.send(Writer(offer.clone()), random);
        self.change = Change::Asked(offer);
    }

    fn their_offer(&mut self, payload: &[u8], random: &mut impl Random) -> Result<(), Bad> {
        match self.change {
            Change::None if self.stage == Stage::Open => self.ask_for_keys(random),
            Change::Asked(_) => {}
            _ => return Err(OUT_OF_PLACE),
        }
        let mut r = Reader(&payload[1..]);
        r.raw(16).ok_or(MALFORMED)?;
        let mut lists: [&[u8]; 10] = [&[]; 10];
        for list in &mut lists {
            *list = r.string().ok_or(MALFORMED)?;
        }
        let guess = r.flag().ok_or(MALFORMED)?;
        r.number().ok_or(MALFORMED)?;
        if self.session.is_none() && !agreed(lists[0], &[STRICT_CLIENT]) {
            return Err((KEY_EXCHANGE_FAILED, "this client is too old: strict key exchange is needed"));
        }
        let none: &[u8] = b"none";
        let all = [(0, &KEX[..]), (1, &[keys::KIND][..]), (2, &[CIPHER][..]), (3, &[CIPHER][..]),
            (6, &[none][..]), (7, &[none][..])];
        if !all.iter().all(|&(i, ours)| agreed(lists[i], ours)) {
            return Err((KEY_EXCHANGE_FAILED, "no algorithm in common"));
        }
        let first = |i: usize| lists[i].split(|&b| b == b',').next();
        let wrong = guess && (first(0) != Some(KEX[0]) || first(1) != Some(keys::KIND));
        let Change::Asked(ours) = replace(&mut self.change, Change::None) else { unreachable!() };
        self.change = Change::Agreed(ours, payload.to_vec(), wrong);
        Ok(())
    }

    fn exchange(&mut self, r: &mut Reader, now: u64, host: &HostKey, random: &mut impl Random) -> Result<(), Bad> {
        let Change::Agreed(ours, theirs, _) = replace(&mut self.change, Change::None) else { return Err(OUT_OF_PLACE) };
        let point: [u8; 32] = r.string().and_then(|p| p.try_into().ok()).ok_or(MALFORMED)?;
        r.end().ok_or(MALFORMED)?;
        let mut secret = [0; 32];
        random.fill(&mut secret);
        let public = MontgomeryPoint::mul_base_clamped(secret).to_bytes();
        let mut shared = MontgomeryPoint(point).mul_clamped(secret).to_bytes();
        secret.zeroize();
        if shared == [0; 32] {
            return Err((KEY_EXCHANGE_FAILED, "a key that is none"));
        }
        let blob = host.blob();
        let mut secret = Writer::default().mpint(&shared).0;
        shared.zeroize();
        let hashed = Writer::default().string(&self.ident).string(IDENT).string(&theirs).string(&ours)
            .string(&blob).string(&point).string(&public).raw(&secret);
        let hash: [u8; 32] = Sha256::digest(&hashed.0).into();
        let mut hashed = hashed.0;
        hashed.zeroize();
        let session = *self.session.get_or_insert(hash);

        let key = |letter: u8| {
            let begin = Sha256::new().chain_update(&secret).chain_update(hash);
            let first = begin.clone().chain_update([letter]).chain_update(session).finalize();
            let second = begin.chain_update(first).finalize();
            let mut key = [0; 64];
            key[..32].copy_from_slice(&first);
            key[32..].copy_from_slice(&second);
            let cipher = Cipher::new(&key);
            key.zeroize();
            cipher
        };
        let (receive, send) = (key(b'C'), key(b'D'));
        secret.zeroize();

        self.send(Writer::message(ECDH_REPLY).string(&blob).string(&public).string(&host.sign(&hash)), random);
        self.send(Writer::message(NEWKEYS), random);
        self.send = Some(send);
        self.sent = 0;
        self.bytes = 0;
        self.renewed_at = now;
        self.change = Change::Ours(receive);
        for payload in take(&mut self.held) {
            self.send(Writer(payload), random);
        }
        Ok(())
    }

    fn login(&mut self, r: &mut Reader, authorized: &[[u8; 32]], random: &mut impl Random) -> Result<(), Bad> {
        let user = r.string().ok_or(MALFORMED)?;
        let service = r.string().ok_or(MALFORMED)?;
        let method = r.string().ok_or(MALFORMED)?;
        self.requests += 1;
        if method == b"publickey" {
            let is_signed = r.flag().ok_or(MALFORMED)?;
            let algorithm = r.string().ok_or(MALFORMED)?;
            let blob = r.string().ok_or(MALFORMED)?;
            let key = keys::public(blob).filter(|key| authorized.contains(key));
            let known = key.filter(|_| user == USER && service == b"ssh-connection" && algorithm == keys::KIND);
            match (known, is_signed) {
                (Some(_), false) => {
                    self.send(Writer::message(AUTH_KEY_OK).string(algorithm).string(blob), random);
                    return self.enough();
                }
                (Some(key), true) => {
                    let signature = r.string().ok_or(MALFORMED)?;
                    r.end().ok_or(MALFORMED)?;
                    let session = self.session.ok_or(OUT_OF_PLACE)?;
                    let data = Writer::default().string(&session).byte(AUTH_REQUEST).string(user).string(service)
                        .string(method).byte(1).string(algorithm).string(blob);
                    if keys::signed(&key, &data.0, signature).is_some() {
                        self.stage = Stage::Open;
                        self.send(Writer::message(AUTH_SUCCESS), random);
                        return Ok(());
                    }
                }
                _ => {}
            }
        }
        // Clients ask with "none" for the methods there are.
        if method != b"none" {
            self.tries += 1;
        }
        self.send(Writer::message(AUTH_FAILURE).string(b"publickey").byte(0), random);
        self.enough()
    }

    fn enough(&self) -> Result<(), Bad> {
        if self.tries >= TRIES || self.requests >= REQUESTS {
            return Err((NO_MORE_METHODS, "too many tries"));
        }
        Ok(())
    }

    // The session's channel.

    fn open(&mut self, r: &mut Reader, random: &mut impl Random) -> Result<(), Bad> {
        let what = r.string().ok_or(MALFORMED)?;
        let (Some(number), Some(window), Some(packet)) = (r.number(), r.number(), r.number()) else {
            return Err(MALFORMED);
        };
        // One in a connection's life: its number is never used again.
        if what != b"session" || self.channel.is_some() {
            let message = Writer::message(CHANNEL_OPEN_FAILURE).number(number).number(1);
            self.send(message.string(b"one session is all there is").string(b""), random);
            return Ok(());
        }
        self.channel = Some(Channel { number, window, packet, ours: WINDOW, ..Default::default() });
        let message = Writer::message(CHANNEL_OPEN_CONFIRMATION).number(number).number(0);
        self.send(message.number(WINDOW).number(DATA_MOST), random);
        Ok(())
    }

    fn give_back(&mut self, n: u32, random: &mut impl Random) {
        let Some(c) = self.channel.as_mut().filter(|c| !c.closed) else { return };
        c.taken += n;
        if c.taken >= WINDOW / 4 {
            c.ours += c.taken;
            let message = Writer::message(WINDOW_ADJUST).number(c.number).number(take(&mut c.taken));
            self.send(message, random);
        }
    }

    fn channel(&mut self, what: u8, r: &mut Reader, now: u64, random: &mut impl Random) -> Result<(), Bad> {
        let c = self.channel.as_mut().ok_or(MALFORMED)?;
        match what {
            WINDOW_ADJUST => c.window = c.window.saturating_add(r.number().ok_or(MALFORMED)?),
            DATA | EXTENDED_DATA => {
                if what == EXTENDED_DATA {
                    r.number().ok_or(MALFORMED)?;
                }
                let data = r.string().ok_or(MALFORMED)?;
                let n = data.len() as u32;
                c.ours = c.ours.checked_sub(n).ok_or((PROTOCOL, "more than the window holds"))?;
                if what == DATA && c.shell && !c.closed {
                    self.typed.extend(data);
                } else {
                    self.give_back(n, random);
                }
            }
            CLOSE => {
                if !replace(&mut c.closed, true) {
                    let message = Writer::message(CLOSE).number(c.number);
                    self.send(message, random);
                }
                self.typed.clear();
                self.until = Some(now + GOODBYE_MS);
            }
            CHANNEL_REQUEST => {
                let request = r.string().ok_or(MALFORMED)?;
                let answer = r.flag().ok_or(MALFORMED)?;
                let mut good = false;
                match request {
                    b"pty-req" | b"window-change" => {
                        if request == b"pty-req" {
                            r.string().ok_or(MALFORMED)?;
                        }
                        self.size = Some((r.number().ok_or(MALFORMED)?, r.number().ok_or(MALFORMED)?));
                        good = true;
                    }
                    b"shell" => good = !replace(&mut c.shell, true),
                    _ => {}
                }
                if answer && !c.closed {
                    let message = Writer::message(if good { CHANNEL_SUCCESS } else { CHANNEL_FAILURE }).number(c.number);
                    self.send(message, random);
                }
            }
            // Of the client's input: the session goes on.
            _ => {}
        }
        Ok(())
    }
}
