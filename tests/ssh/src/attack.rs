// SPDX-License-Identifier: GPL-3.0-or-later
//! A client that knows the protocol and does not keep to it. It is written
//! apart from the server's code, except for the packets' cipher and the parts
//! of messages, which the real client proves.
use std::cell::Cell;

use curve25519_dalek::MontgomeryPoint;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier};
use sha2::{Digest, Sha256};
use ssh::{keys, kind::*, wire::{Reader, Writer}, Cipher, Connection, Random, TAG};

use crate::Rng;

thread_local!(static CHECKS: Cell<u32> = const { Cell::new(0) });

fn expect(what: &str, good: bool) {
    if !good {
        println!("FAIL: {what}");
        std::process::exit(1);
    }
    CHECKS.set(CHECKS.get() + 1);
}

const KEX: &[u8] = b"curve25519-sha256,ext-info-c,kex-strict-c-v00@openssh.com";
const CIPHERS: &[u8] = b"aes128-ctr,chacha20-poly1305@openssh.com";

struct Client {
    c: Connection,
    rng: Rng,
    host: keys::HostKey,
    authorized: Vec<[u8; 32]>,
    now: u64,
    /// From the server, not looked at yet.
    got: Vec<u8>,
    offer: Vec<u8>,
    their_offer: Vec<u8>,
    send: Option<Cipher>,
    receive: Option<Cipher>,
    sent: u32,
    received: u32,
    session: Option<[u8; 32]>,
}

fn key(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}

fn blob(key: &SigningKey) -> Vec<u8> {
    Writer::default().string(b"ssh-ed25519").string(key.verifying_key().as_bytes()).0
}

fn offer(kex: &[u8], ciphers: &[u8], guess: u8) -> Vec<u8> {
    let lists = [kex, b"rsa-sha2-512,ssh-ed25519", ciphers, ciphers, b"hmac-md5", b"hmac-md5", b"none", b"none", b"", b""];
    lists.iter().fold(Writer::message(KEXINIT).raw(&[3; 16]), |w, l| w.string(l)).byte(guess).number(0).0
}

impl Client {
    /// Key 1 may log in.
    fn new(seed: u64) -> Self {
        Self::renewing(seed, u64::MAX)
    }

    fn renewing(seed: u64, bytes: u64) -> Self {
        let mut rng = Rng(seed);
        let c = Connection::new(0, bytes, &mut rng);
        let authorized = vec![key(1).verifying_key().to_bytes()];
        let mut client = Self { c, rng, host: keys::HostKey::new(&[7; 32]), authorized, now: 0, got: vec![], offer: vec![],
            their_offer: vec![], send: None, receive: None, sent: 0, received: 0, session: None };
        client.take();
        let line = client.got.iter().position(|&b| b == b'\n').unwrap() + 1;
        expect("its first line", client.got.drain(..line).collect::<Vec<_>>() == b"SSH-2.0-EspressoTang\r\n");
        client
    }

    fn take(&mut self) {
        let n = self.c.output().len();
        self.got.extend(self.c.output());
        self.c.sent(n);
    }

    fn raw(&mut self, bytes: &[u8]) {
        self.c.input(bytes, self.now, &self.host, &self.authorized, &mut self.rng);
        self.take();
    }

    fn packet(&mut self, payload: &[u8]) -> Vec<u8> {
        let counted = if self.send.is_some() { 1 } else { 5 };
        let padding = 4 + (8 - (counted + payload.len() + 4) % 8) % 8;
        let mut p = Writer::default().number((1 + payload.len() + padding) as u32).byte(padding as u8).raw(payload).0;
        p.resize(p.len() + padding, 0);
        if let Some(cipher) = &self.send {
            p.resize(p.len() + TAG, 0);
            cipher.seal(self.sent, &mut p);
        }
        self.sent += 1;
        p
    }

    fn say(&mut self, w: Writer) {
        let p = self.packet(&w.0);
        self.raw(&p);
    }

    /// The server's next message.
    fn hear(&mut self) -> Option<Vec<u8>> {
        let first = *self.got.first_chunk::<4>()?;
        let (n, tag) = match &self.receive {
            Some(cipher) => (cipher.length(self.received, first), TAG),
            None => (u32::from_be_bytes(first), 0),
        };
        let mut p: Vec<u8> = self.got.drain(..4 + n as usize + tag).collect();
        if let Some(cipher) = &self.receive {
            expect("the server's packets are whole", cipher.open(self.received, &mut p));
        }
        self.received += 1;
        Some(p[5..4 + n as usize - p[4] as usize].to_vec())
    }

    fn heard(&mut self, kind: u8) -> bool {
        self.hear().is_some_and(|m| m[0] == kind)
    }

    /// The connection is refused with these words in the reason.
    fn refused(&mut self, what: &str, why: &str) {
        let over = self.c.over().is_some_and(|w| w.contains(why));
        expect(&format!("{what}: {:?} and not {why:?}", self.c.over()), over);
        expect("and no login", !self.c.logged_in() || why == "window" || why == "place" || why == "channel");
        let mut last = None;
        while let Some(m) = self.hear() {
            last = Some(m[0]);
        }
        expect("and it says so", last == Some(DISCONNECT));
        self.raw(b"more");
        expect("and nothing after", self.got.is_empty() && self.c.room() == 0 && !self.c.attached());
    }

    fn offers(&mut self, offer: Vec<u8>) {
        self.offer = offer.clone();
        self.say(Writer(offer));
    }

    fn hears_offer(&mut self) {
        self.their_offer = self.hear().unwrap();
        expect("its offer", self.their_offer[0] == KEXINIT);
    }

    /// Ours, and what it answers.
    fn exchanges(&mut self) {
        let secret = [9; 32];
        let ours = MontgomeryPoint::mul_base_clamped(secret).to_bytes();
        self.say(Writer::message(ECDH_INIT).string(&ours));
        let reply = self.hear().expect("a reply");
        expect("a reply", reply[0] == ECDH_REPLY);
        let mut r = Reader(&reply[1..]);
        let (host, theirs, signature) = (r.string().unwrap(), r.string().unwrap(), r.string().unwrap());
        let shared = MontgomeryPoint(theirs.try_into().unwrap()).mul_clamped(secret).to_bytes();
        let shared = Writer::default().mpint(&shared).0;
        let hash: [u8; 32] = Sha256::digest(Writer::default().string(b"SSH-2.0-Test").string(b"SSH-2.0-EspressoTang")
            .string(&self.offer).string(&self.their_offer).string(host).string(&ours).string(theirs).raw(&shared).0).into();
        let host_key = SigningKey::from_bytes(&[7; 32]).verifying_key();
        let signature = Signature::from_slice(&signature[signature.len() - 64..]).unwrap();
        expect("the host's signature", host_key.verify(&hash, &signature).is_ok());
        let session = *self.session.get_or_insert(hash);
        let keys = |letter: u8| {
            let one = Sha256::digest([&shared[..], &hash, &[letter], &session].concat());
            let two = Sha256::digest([&shared[..], &hash, &one].concat());
            Cipher::new(&[one, two].concat().try_into().unwrap())
        };
        expect("its new keys", self.heard(NEWKEYS));
        self.receive = Some(keys(b'D'));
        self.received = 0;
        self.say(Writer::message(NEWKEYS));
        self.send = Some(keys(b'C'));
        self.sent = 0;
    }

    fn keyed(seed: u64) -> Self {
        Self::new(seed).begin()
    }

    fn begin(mut self) -> Self {
        self.raw(b"SSH-2.0-Test\r\n");
        self.offers(offer(KEX, CIPHERS, 0));
        self.hears_offer();
        self.exchanges();
        self
    }

    fn at_login(seed: u64) -> Self {
        Self::keyed(seed).ask()
    }

    fn ask(mut self) -> Self {
        self.say(Writer::message(SERVICE_REQUEST).string(b"ssh-userauth"));
        expect("logging in is offered", self.heard(SERVICE_ACCEPT));
        self
    }

    fn proof(&self, user: &[u8], service: &[u8], who: &[u8], by: &SigningKey, session: [u8; 32]) -> Writer {
        let request = Writer::message(AUTH_REQUEST).string(user).string(service).string(b"publickey").byte(1)
            .string(b"ssh-ed25519").string(who).0;
        let data = Writer::default().string(&session).raw(&request).0;
        let signature = Writer::default().string(b"ssh-ed25519").string(&by.sign(&data).to_bytes()).0;
        Writer(request).string(&signature)
    }

    fn logs_in(&mut self) {
        let good = self.proof(b"root", b"ssh-connection", &blob(&key(1)), &key(1), self.session.unwrap());
        self.say(good);
        expect("the right key logs in", self.heard(AUTH_SUCCESS) && self.c.logged_in());
    }

    fn opens(&mut self, window: u32, packet: u32) {
        self.say(Writer::message(CHANNEL_OPEN).string(b"session").number(5).number(window).number(packet));
        expect("a session", self.heard(CHANNEL_OPEN_CONFIRMATION));
        expect("no console yet", !self.c.attached() && self.c.room() == 0);
        self.say(Writer::message(CHANNEL_REQUEST).number(0).string(b"shell").byte(1));
        expect("a console", self.heard(CHANNEL_SUCCESS) && self.c.attached());
    }

    fn in_session(seed: u64) -> Self {
        let mut c = Self::at_login(seed);
        c.logs_in();
        c.opens(100_000, 32768);
        c
    }
}

fn before_keys(seed: u64) {
    let mut c = Client::new(seed);
    c.raw(b"GET / HTTP/1.0\r\n");
    c.hears_offer();
    c.refused("another protocol", "not SSH");
    let mut c = Client::new(seed);
    c.raw(&[b'x'; 300]);
    c.hears_offer();
    c.refused("a line without end", "not SSH");
    let mut c = Client::new(seed);
    c.raw(b"SSH-2.0-Te");
    c.raw(b"st\r\n");
    c.raw(&0x7fff_ffffu32.to_be_bytes());
    c.refused("a huge packet", "damaged");

    // Terrapin's way in: messages before the first keys, of whatever type.
    for kind in (2..=255).filter(|&k| k != KEXINIT) {
        let mut c = Client::new(seed);
        c.raw(b"SSH-2.0-Test\r\n");
        c.say(Writer::message(kind).string(b"").string(b""));
        c.refused(&format!("{kind} as the first"), "place");
        let mut c = Client::new(seed);
        c.raw(b"SSH-2.0-Test\r\n");
        c.offers(offer(KEX, CIPHERS, 0));
        if kind != ECDH_INIT {
            c.say(Writer::message(kind).string(b"").string(b""));
            c.refused(&format!("{kind} during the exchange"), "place");
        }
        // Between its new keys and ours.
        let mut c = Client::new(seed);
        c.raw(b"SSH-2.0-Test\r\n");
        c.offers(offer(KEX, CIPHERS, 0));
        c.hears_offer();
        let point = MontgomeryPoint::mul_base_clamped([9; 32]).to_bytes();
        c.say(Writer::message(ECDH_INIT).string(&point));
        if kind != NEWKEYS {
            c.say(Writer::message(kind).string(b"").string(b""));
            expect(&format!("{kind} before the keys are used"), c.c.over().is_some_and(|w| w.contains("place")));
            expect("no login", !c.c.logged_in());
        }
    }
    for (kex, ciphers, what, why) in [
        (&b"curve25519-sha256"[..], CIPHERS, "no strict exchange", "too old"),
        (b"diffie-hellman-group14-sha1,kex-strict-c-v00@openssh.com", CIPHERS, "another exchange", "in common"),
        (KEX, b"aes128-ctr,none", "another cipher", "in common"),
    ] {
        let mut c = Client::new(seed);
        c.raw(b"SSH-2.0-Test\r\n");
        c.offers(offer(kex, ciphers, 0));
        c.refused(what, why);
    }
    // Points that make the secret known to all: zero, one and one of order eight.
    let eight = [0xe0, 0xeb, 0x7a, 0x7c, 0x3b, 0x41, 0xb8, 0xae, 0x16, 0x56, 0xe3, 0xfa, 0xf1, 0x9f, 0xc4, 0x6a,
        0xda, 0x09, 0x8d, 0xeb, 0x9c, 0x32, 0xb1, 0xfd, 0x86, 0x62, 0x05, 0x16, 0x5f, 0x49, 0xb8, 0x00];
    let mut one = [0; 32];
    one[0] = 1;
    for point in [&[0; 32][..], &one, &eight, &[1; 31]] {
        let mut c = Client::new(seed);
        c.raw(b"SSH-2.0-Test\r\n");
        c.offers(offer(KEX, CIPHERS, 0));
        c.say(Writer::message(ECDH_INIT).string(point));
        c.refused("a bad point", if point.len() == 32 { "none" } else { "should be" });
    }
    // A guess that is wrong is passed over, and one that is right is not.
    let mut c = Client::new(seed);
    c.raw(b"SSH-2.0-Test\r\n");
    c.offers(offer(KEX, CIPHERS, 1));       // its first host key is not ours
    c.say(Writer::message(ECDH_INIT).string(b"a guess"));
    c.hears_offer();
    c.exchanges();
    let mut c = Client::new(seed);
    c.now = 59_999;
    c.c.tick(c.now, &mut c.rng);
    expect("a minute to log in", c.c.over().is_none());
    c.c.tick(60_000, &mut c.rng);
    c.take();
    c.hears_offer();
    c.refused("and no more", "too long");
}

fn before_login(seed: u64) {
    // Nothing but logging in gets anywhere.
    for kind in (5..=255).filter(|k| ![KEXINIT, SERVICE_REQUEST].contains(k)) {
        let mut c = Client::keyed(seed);
        c.say(Writer::message(kind).string(b"session").number(0).number(9999).number(9999));
        c.refused(&format!("{kind} before the service"), "place");
        if kind != AUTH_REQUEST {
            let mut c = Client::at_login(seed);
            c.say(Writer::message(kind).string(b"session").number(0).number(9999).number(9999));
            c.refused(&format!("{kind} before the login"), "place");
        }
    }
    let mut c = Client::keyed(seed);
    c.say(Writer::message(SERVICE_REQUEST).string(b"ssh-connection"));
    c.refused("the session's service first", "service");
    let mut c = Client::at_login(seed);
    c.say(Writer(offer(KEX, CIPHERS, 0)));
    c.refused("new keys before the login", "place");

    // Proofs that are none, six of them.
    let (mine, other) = (blob(&key(1)), key(2));
    type Proof<'a> = Box<dyn Fn(&Client) -> Writer + 'a>;
    let session = |c: &Client| c.session.unwrap();
    let wrong: Vec<(&str, Proof)> = vec![
        ("another key", Box::new(|c| c.proof(b"root", b"ssh-connection", &blob(&other), &other, session(c)))),
        ("the right key, signed by another", Box::new(|c| c.proof(b"root", b"ssh-connection", &mine, &other, session(c)))),
        ("a proof from another session", Box::new(|c| c.proof(b"root", b"ssh-connection", &mine, &key(1), [5; 32]))),
        ("another user", Box::new(|c| c.proof(b"admin", b"ssh-connection", &mine, &key(1), session(c)))),
        ("another service", Box::new(|c| c.proof(b"root", b"ssh-userauth", &mine, &key(1), session(c)))),
        ("a password", Box::new(|_| Writer::message(AUTH_REQUEST).string(b"root").string(b"ssh-connection")
            .string(b"password").byte(0).string(b"espresso"))),
        ("a proof for another user's name", Box::new(|c| {
            let mut w = c.proof(b"rooo", b"ssh-connection", &mine, &key(1), session(c)).0;
            w[8] = b't';
            Writer(w)
        })),
        ("a damaged signature", Box::new(|c| {
            let mut w = c.proof(b"root", b"ssh-connection", &mine, &key(1), session(c)).0;
            *w.last_mut().unwrap() ^= 0x80;
            Writer(w)
        })),
        ("keyboard-interactive", Box::new(|_| Writer::message(AUTH_REQUEST).string(b"root").string(b"ssh-connection")
            .string(b"keyboard-interactive").string(b"").string(b""))),
    ];
    for (what, proof) in &wrong {
        let mut c = Client::at_login(seed);
        for i in 1..=6 {
            let w = proof(&c);
            c.say(w);
            let answer = c.hear().unwrap();
            expect(what, answer == Writer::message(AUTH_FAILURE).string(b"publickey").byte(0).0 && !c.c.logged_in());
            expect("six tries", c.c.over().is_some() == (i == 6));
        }
        c.refused(what, "too many");
        // One of them does not spoil the next, which is right.
        let mut c = Client::at_login(seed);
        let w = proof(&c);
        c.say(w);
        expect(what, c.heard(AUTH_FAILURE));
        c.logs_in();
    }
    // Asking which key would do is not logging in, nor without end.
    let mut c = Client::at_login(seed);
    let question = |blob: &[u8]| Writer::message(AUTH_REQUEST).string(b"root").string(b"ssh-connection")
        .string(b"publickey").byte(0).string(b"ssh-ed25519").string(blob);
    c.say(question(&blob(&other)));
    expect("a key that would not do", c.heard(AUTH_FAILURE));
    for _ in 0..18 {
        c.say(question(&mine));
        expect("a key that would do", c.heard(AUTH_KEY_OK) && !c.c.logged_in() && c.c.over().is_none());
    }
    c.say(question(&mine));
    c.refused("questions without end", "too many");
    let mut c = Client::at_login(seed);
    for _ in 0..19 {
        c.say(Writer::message(AUTH_REQUEST).string(b"root").string(b"ssh-connection").string(b"none"));
        expect("no key", c.heard(AUTH_FAILURE) && !c.c.logged_in() && c.c.over().is_none());
    }
    c.now = 60_000;
    c.c.tick(c.now, &mut c.rng);
    c.take();
    c.refused("a minute at the login", "too long");
}

fn session(seed: u64) {
    // Messages that mean nothing are allowed once there are keys.
    let mut c = Client::at_login(seed);
    for kind in 2..=4 {
        c.say(Writer::message(kind).string(b"x"));
        expect("nothing said", c.got.is_empty() && c.c.over().is_none());
    }
    // A packet that is all padding, or more than all.
    for (length, padding) in [(16u32, 15u8), (16, 16), (16, 255), (16, 3), (8, 7)] {
        let mut c = Client::at_login(seed);
        let mut p = Writer::default().number(length).byte(padding).0;
        p.resize(4 + length as usize + TAG, 2);
        c.send.as_ref().unwrap().seal(c.sent, &mut p);
        c.raw(&p);
        c.refused("bad padding", "should be");
    }
    let mut c = Client::in_session(seed);
    // What is typed arrives, and the window comes back.
    let mut out = [0; 64];
    let mut left = 32 * 1024usize;
    let mut total = 0;
    for i in 0..200u32 {
        let part = vec![i as u8; 1000];
        c.say(Writer::message(DATA).number(0).string(&part));
        left -= part.len();
        let mut got: Vec<u8> = vec![];
        loop {
            let n = c.c.typed(&mut out, &mut c.rng);
            if n == 0 { break }
            got.extend(&out[..n]);
        }
        c.take();
        expect("what is typed", got == part);
        total += got.len();
        while let Some(m) = c.hear() {
            expect("the window back", m[..5] == [WINDOW_ADJUST, 0, 0, 0, 5]);
            left += u32::from_be_bytes(m[5..9].try_into().unwrap()) as usize;
        }
    }
    expect("all but a little is back", total == 200_000 && left > 24 * 1024 - 1000 && left <= 32 * 1024);
    // What is shown keeps to the client's window.
    let mut shown = 0;
    while c.c.room() > 0 {
        let n = c.c.room();
        c.c.show(&vec![b'x'; n], &mut c.rng);
        c.take();
        expect("shown", c.hear().unwrap().len() == 9 + n);
        shown += n;
    }
    expect("the client's window", shown == 100_000);
    c.say(Writer::message(WINDOW_ADJUST).number(0).number(10));
    expect("ten more", c.c.room() == 10);
    // Other things that clients ask for.
    for (what, answer) in [(&b"exec"[..], CHANNEL_FAILURE), (b"subsystem", CHANNEL_FAILURE), (b"env", CHANNEL_FAILURE),
        (b"shell", CHANNEL_FAILURE), (b"auth-agent-req@openssh.com", CHANNEL_FAILURE)] {
        c.say(Writer::message(CHANNEL_REQUEST).number(0).string(what).byte(1).string(b"sh"));
        expect("a request", c.heard(answer));
    }
    c.say(Writer::message(CHANNEL_REQUEST).number(0).string(b"pty-req").byte(1).string(b"xterm").number(120).number(40)
        .number(0).number(0).string(b""));
    expect("a terminal", c.heard(CHANNEL_SUCCESS) && c.c.size() == Some((120, 40)));
    for what in [&b"session"[..], b"direct-tcpip", b"x11"] {
        c.say(Writer::message(CHANNEL_OPEN).string(what).number(6).number(1000).number(1000));
        expect("a second channel", c.heard(CHANNEL_OPEN_FAILURE));
    }
    c.say(Writer::message(GLOBAL_REQUEST).string(b"tcpip-forward").byte(1).string(b"").number(80));
    expect("a forwarded port", c.heard(REQUEST_FAILURE));
    c.say(Writer::message(GLOBAL_REQUEST).string(b"no-more-sessions@openssh.com").byte(0));
    c.say(Writer::message(199));
    let mut answer = c.hear().unwrap();
    let count = answer.split_off(1);
    expect("an unknown message", answer == [UNIMPLEMENTED] && count == (c.sent - 1).to_be_bytes());
    // The shell exits.
    c.c.finish(3, 0, &mut c.rng);
    c.take();
    expect("the status", c.hear().unwrap().ends_with(&3u32.to_be_bytes()));
    expect("the end", c.heard(EOF) && c.heard(CLOSE) && !c.c.attached());
    c.say(Writer::message(CLOSE).number(0));
    expect("said once", c.hear().is_none() && c.c.over().is_none());
    c.c.tick(3000, &mut c.rng);
    expect("and over", c.c.over().is_some());

    let mut c = Client::in_session(seed);
    c.say(Writer::message(DATA).number(0).string(&[0; 30_000]));
    c.say(Writer::message(DATA).number(0).string(&[0; 3_000]));
    c.refused("more than the window", "window");
    let mut c = Client::in_session(seed);
    c.say(Writer::message(DATA).number(1).string(b"x"));
    c.refused("another channel", "channel");
    let mut c = Client::in_session(seed);
    c.say(Writer::message(DISCONNECT).number(11).string(b"").string(b""));
    expect("the client's goodbye", c.c.over().is_some() && !c.c.attached() && c.c.output().is_empty());
}

fn new_keys(seed: u64) {
    // The client's wish, with things on the way in both directions.
    let mut c = Client::in_session(seed);
    for _ in 0..3 {
        c.offers(offer(KEX, CIPHERS, 0));
        c.hears_offer();
        expect("the console waits", c.c.room() == 0);
        c.exchanges();
        expect("and goes on", c.c.room() == 4096);
        c.say(Writer::message(DATA).number(0).string(b"typed"));
        let mut out = [0; 9];
        expect("typed after", c.c.typed(&mut out, &mut c.rng) == 5 && &out[..5] == b"typed");
    }
    // Only the exchange, once it has begun.
    c.offers(offer(KEX, CIPHERS, 0));
    c.hears_offer();
    c.say(Writer::message(DATA).number(0).string(b"typed"));
    c.refused("data in the exchange", "place");
    let mut c = Client::in_session(seed);
    c.offers(offer(KEX, CIPHERS, 0));
    c.hears_offer();
    for kind in 2..=4 {
        c.say(Writer::message(kind).string(b"x"));
        expect("nothing said, later", c.got.is_empty() && c.c.over().is_none());
    }
    c.say(Writer::message(ECDH_INIT).string(&MontgomeryPoint::mul_base_clamped([9; 32]).to_bytes()));
    c.say(Writer::message(DATA).number(0).string(b"typed"));
    expect("data with the old keys", c.c.over().is_some_and(|w| w.contains("place")));
    // The server's wish: what was sent before the client knew is taken.
    let mut c = Client::renewing(seed, 20_000).begin().ask();
    c.logs_in();
    c.opens(1 << 20, 32768);
    let mut changes = 0;
    for i in 0..60 {
        let n = c.c.room();
        c.c.show(&vec![i; n], &mut c.rng);
        c.c.tick(0, &mut c.rng);
        c.take();
        expect("shown", c.hear().unwrap()[0] == DATA);
        if c.c.room() == 0 {
            c.hears_offer();
            c.say(Writer::message(DATA).number(0).string(&[1; 9000]));
            c.say(Writer::message(GLOBAL_REQUEST).string(b"keepalive@openssh.com").byte(1));
            let mut out = [0; 9000];
            expect("typed meanwhile", c.c.typed(&mut out, &mut c.rng) == 9000);
            c.take();
            expect("the answers wait", c.hear().is_none());
            c.offers(offer(KEX, CIPHERS, 0));
            c.exchanges();
            expect("and then come", c.heard(REQUEST_FAILURE) && c.heard(WINDOW_ADJUST));
            changes += 1;
        }
    }
    expect("several times", changes >= 8);
    let mut c = Client::in_session(seed);
    c.c.tick(3_599_999, &mut c.rng);
    expect("an hour", c.c.room() > 0);
    c.c.tick(3_600_000, &mut c.rng);
    expect("is the most", c.c.room() == 0);
}

fn damage(seed: u64, rounds: u32) {
    let mut r = Rng(seed);
    let mut random = |n: usize| {
        let mut b = [0; 8];
        r.fill(&mut b);
        (u64::from_le_bytes(b) % n as u64) as usize
    };
    for _ in 0..rounds {
        // One bit of a packet, wherever it is; and in pieces.
        let mut c = Client::in_session(seed);
        let mut p = c.packet(&Writer::message(DATA).number(0).string(b"rm -r /sd\r").0);
        let bit = random(p.len() * 8);
        p[bit / 8] ^= 1 << (bit % 8);
        p.extend(vec![0; 40_000]);
        for part in p.chunks(1 + random(20_000)) {
            c.raw(part);
        }
        let mut out = [0; 64];
        expect("nothing damaged is typed", c.c.typed(&mut out, &mut c.rng) == 0 && c.c.over().is_some());
        // A packet twice, or one left out.
        let mut c = Client::in_session(seed);
        let p = c.packet(&Writer::message(DATA).number(0).string(b"y").0);
        if random(2) == 0 {
            c.raw(&p);
        }
        let q = c.packet(&Writer::message(DATA).number(0).string(b"y").0);
        let once = c.c.typed(&mut out, &mut c.rng) == 1;
        c.raw(if once { &p } else { &q });
        expect("nor again, nor after a gap", c.c.typed(&mut out, &mut c.rng) == 0 && c.c.over().is_some());
        // Good packets with anything in them, at every stage: no panic, no login.
        let mut c = match random(5) {
            0 => {
                let mut c = Client::new(seed);
                c.raw(b"SSH-2.0-Test\r\n");
                c
            }
            1 => Client::keyed(seed),
            2 | 3 => Client::at_login(seed),
            _ => Client::in_session(seed),
        };
        let was = c.c.logged_in();
        for _ in 0..30 {
            let session = c.session.unwrap_or_default();
            let good = [
                offer(KEX, CIPHERS, 0),
                c.proof(b"root", b"ssh-connection", &blob(&key(1)), &key(2), session).0,
                Writer::message(CHANNEL_REQUEST).number(0).string(b"pty-req").byte(1).string(b"x").number(1).number(1).0,
                Writer::message(DATA).number(0).string(b"abc").0,
                Writer::message(WINDOW_ADJUST).number(0).number(u32::MAX).0,
                Writer::message(CHANNEL_OPEN).string(b"session").number(1).number(1).number(1).0,
                vec![random(256) as u8; 1 + random(60)],
            ];
            let mut m = good[random(good.len())].clone();
            for _ in 0..random(3) {
                let at = random(m.len());
                m[at] = random(256) as u8;
            }
            m.truncate(1 + random(m.len() + 20));
            c.say(Writer(m));
            c.c.typed(&mut out, &mut c.rng);
            let n = c.c.room();
            c.c.show(&vec![0; n], &mut c.rng);
            c.c.tick(0, &mut c.rng);
            c.take();
            expect("no login", was || !c.c.logged_in());
            if c.c.over().is_some() { break }
        }
    }
}

fn files() {
    // RFC 4251, section 5, and the edge of it.
    for (bytes, hex) in [(&[][..], &[0, 0, 0, 0][..]), (&[0, 0], &[0, 0, 0, 0]), (&[0x80], &[0, 0, 0, 2, 0, 0x80]),
        (&[0, 0x7f, 1], &[0, 0, 0, 2, 0x7f, 1]), (&[0, 0xff], &[0, 0, 0, 2, 0, 0xff])] {
        expect("a number's bytes", Writer::default().mpint(bytes).0 == hex);
    }
    let one = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIIqI4910CfGV/VLbLTy6XXLKZwm/HZQSG/N0iAG0D29c";
    let is = |file: &str, keys: usize, others: usize| {
        let (k, o) = keys::authorized(file);
        expect(&format!("the keys in {file:?}: {} and {o}", k.len()), k.len() == keys && o == others
            && k.iter().all(|&k| k == key(1).verifying_key().to_bytes()));
    };
    is("", 0, 0);
    is(one, 1, 0);
    is(&format!("# mine\r\n\r\n  {one} me@pc\r\n{one}\n"), 2, 0);
    is(&format!("from=\"10.0.0.1\" {one}\nrestrict {one}\n"), 0, 2);
    is(&one[..one.len() - 1], 0, 1);
    is(&one[..one.len() - 4], 0, 1);
    is(&format!("{one}AAAA"), 0, 1);
    is(&one.replace("AAAAC3", "AAAAC4"), 0, 1);
    is("ssh-rsa AAAAB3NzaC1yc2E= x\nssh-ed25519\n", 0, 2);
}

pub fn run(rounds: u32) {
    files();
    for seed in 1..=3 {
        before_keys(seed);
        before_login(seed);
        session(seed);
        new_keys(seed);
        damage(seed, rounds);
    }
    println!("{} checks passed", CHECKS.get());
}
