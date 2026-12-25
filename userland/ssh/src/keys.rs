// SPDX-License-Identifier: GPL-3.0-or-later
//! The server's own key, and those that may log in.

use alloc::string::String;
use alloc::vec::Vec;

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use sha2::{Digest, Sha256};

use crate::wire::{Reader, Writer};

pub const KIND: &[u8] = b"ssh-ed25519";
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub struct HostKey(SigningKey);

impl HostKey {
    pub fn new(secret: &[u8; 32]) -> Self {
        Self(SigningKey::from_bytes(secret))
    }

    /// The public half.
    pub fn blob(&self) -> Vec<u8> {
        Writer::default().string(KIND).string(self.0.verifying_key().as_bytes()).0
    }

    pub fn sign(&self, data: &[u8]) -> Vec<u8> {
        Writer::default().string(KIND).string(&self.0.sign(data).to_bytes()).0
    }

    /// As ssh shows it.
    pub fn fingerprint(&self) -> String {
        let mut text = String::from("SHA256:");
        for part in Sha256::digest(self.blob()).chunks(3) {
            let bits = part.iter().fold(0, |bits, &b| bits << 8 | b as u32) << (8 * (3 - part.len()));
            for i in 0..=part.len() {
                text.push(ALPHABET[(bits >> (18 - 6 * i) & 63) as usize] as char);
            }
        }
        text
    }
}

/// The key in a public half; nothing else may be there.
pub fn public(blob: &[u8]) -> Option<[u8; 32]> {
    let mut r = Reader(blob);
    let key = (r.string()? == KIND).then(|| r.string())??;
    r.end()?;
    key.try_into().ok()
}

pub fn signed(key: &[u8; 32], data: &[u8], signature: &[u8]) -> Option<()> {
    let mut r = Reader(signature);
    let bytes = (r.string()? == KIND).then(|| r.string())??;
    r.end()?;
    let signature = Signature::from_bytes(bytes.try_into().ok()?);
    VerifyingKey::from_bytes(key).ok()?.verify_strict(data, &signature).ok()
}

/// Whole groups of four without padding: a public half needs none.
fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for part in text.as_bytes().chunks(4) {
        if part.len() != 4 {
            return None;
        }
        let mut bits = 0;
        for c in part {
            bits = bits << 6 | ALPHABET.iter().position(|a| a == c)? as u32;
        }
        out.extend_from_slice(&bits.to_be_bytes()[1..]);
    }
    Some(out)
}

/// The keys in an authorized_keys file, and how many lines were passed over.
/// Among those are keys with options before them: an option may limit what its
/// key is for, which this server would not do.
pub fn authorized(file: &str) -> (Vec<[u8; 32]>, usize) {
    let lines = file.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#'));
    let (mut keys, mut others) = (Vec::new(), 0);
    for line in lines {
        let mut words = line.split_ascii_whitespace();
        let ours = words.next().is_some_and(|word| word.as_bytes() == KIND);
        match words.next().filter(|_| ours).and_then(base64).and_then(|blob| public(&blob)) {
            Some(key) => keys.push(key),
            None => others += 1,
        }
    }
    (keys, others)
}
