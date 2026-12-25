// SPDX-License-Identifier: GPL-3.0-or-later
//! Secret random bytes from seeds, by SHA-256. What was given out does not tell
//! what comes next, and the state does not tell what was given out.

use sha2::{Digest, Sha256};

/// Eight random bytes each. Six are 256 bits and one to spare: the network code
/// starts from one of them, and its choices can be seen from outside.
pub const SEEDS: u32 = 6;

pub struct Pool {
    state: [u8; 32],
    seeds: u32,
    last: [u8; 8],
}

fn hash(purpose: &[u8], parts: [&[u8]; 3]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(purpose);
    parts.iter().for_each(|part| hasher.update(part));
    hasher.finalize().into()
}

impl Pool {
    pub const fn new() -> Self {
        Self { state: [0; 32], seeds: 0, last: [0; 8] }
    }

    /// The time counts for nothing but is mixed in. Nor do zeros count, which
    /// the BL616 sends if its generator fails, or the same seed again.
    pub fn add(&mut self, seed: [u8; 8], time: u64) {
        if seed != [0; 8] && seed != self.last {
            self.seeds = self.seeds.saturating_add(1);
        }
        self.last = seed;
        self.state = hash(b"seed", [&self.state, &seed, &time.to_le_bytes()]);
    }

    pub fn ready(&self) -> bool {
        self.seeds >= SEEDS
    }

    /// False, and nothing, before enough seeds.
    pub fn read(&mut self, out: &mut [u8]) -> bool {
        if !self.ready() {
            return false;
        }
        for (i, part) in out.chunks_mut(32).enumerate() {
            part.copy_from_slice(&hash(b"give", [&self.state, &(i as u64).to_le_bytes(), &[]])[..part.len()]);
        }
        self.state = hash(b"next", [&self.state, &[], &[]]);
        true
    }
}
