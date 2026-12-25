// SPDX-License-Identifier: GPL-3.0-or-later
//! chacha20-poly1305@openssh.com, as OpenSSH's PROTOCOL.chacha20poly1305 has
//! it. After EspressoOS's ssh/crypt.rs, MIT, Copyright (c) 2026 Jorge Gaspar
//! Beltre Rivera.

use chacha20::cipher::{KeyIvInit, StreamCipher, StreamCipherSeek};
use chacha20::ChaCha20Legacy;
use poly1305::{universal_hash::KeyInit, Poly1305};
use subtle::ConstantTimeEq;
use zeroize::Zeroize;

pub const TAG: usize = 16;

pub struct Cipher {
    /// For the contents and for the length.
    main: [u8; 32],
    length: [u8; 32],
}

fn stream(key: &[u8; 32], count: u32) -> ChaCha20Legacy {
    ChaCha20Legacy::new(key.into(), &(count as u64).to_be_bytes().into())
}

impl Cipher {
    pub fn new(key: &[u8; 64]) -> Self {
        let (mut main, mut length) = ([0; 32], [0; 32]);
        main.copy_from_slice(&key[..32]);
        length.copy_from_slice(&key[32..]);
        Self { main, length }
    }

    /// Of the packet with this count; not proven to be right yet.
    pub fn length(&self, count: u32, mut bytes: [u8; 4]) -> u32 {
        stream(&self.length, count).apply_keystream(&mut bytes);
        u32::from_be_bytes(bytes)
    }

    /// What is to be used once, for this packet's tag and for its contents.
    fn once(&self, count: u32) -> (Poly1305, ChaCha20Legacy) {
        let mut contents = stream(&self.main, count);
        let mut key = [0; 32];
        contents.apply_keystream(&mut key);
        contents.seek(64u32);
        let tag = Poly1305::new(&key.into());
        key.zeroize();
        (tag, contents)
    }

    /// `packet` is a length, contents and room for the tag.
    pub fn seal(&self, count: u32, packet: &mut [u8]) {
        let end = packet.len() - TAG;
        let (tag, mut contents) = self.once(count);
        stream(&self.length, count).apply_keystream(&mut packet[..4]);
        contents.apply_keystream(&mut packet[4..end]);
        let tag = tag.compute_unpadded(&packet[..end]);
        packet[end..].copy_from_slice(&tag);
    }

    /// Whether `packet` is whole; only then its contents are made readable.
    #[must_use]
    pub fn open(&self, count: u32, packet: &mut [u8]) -> bool {
        let end = packet.len() - TAG;
        let (tag, mut contents) = self.once(count);
        if !bool::from(tag.compute_unpadded(&packet[..end]).as_slice().ct_eq(&packet[end..])) {
            return false;
        }
        contents.apply_keystream(&mut packet[4..end]);
        true
    }
}

impl Drop for Cipher {
    fn drop(&mut self) {
        self.main.zeroize();
        self.length.zeroize();
    }
}
