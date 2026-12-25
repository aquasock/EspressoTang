// SPDX-License-Identifier: GPL-3.0-or-later
//! /dev/random. The seeds are from the BL616's generator, which sends one every
//! two seconds while it runs Wi-Fi; until there are enough, a read waits.

mod pool;

use crate::arch::{mtime, sync::Mutex};
use crate::prelude::*;
use crate::scheduler::{self, process};
use crate::vfs::devfs::Device;

static POOL: Mutex<pool::Pool> = Mutex::new(pool::Pool::new());
const LOOK_MS: u64 = 100;
/// At once, since the interrupts are masked meanwhile.
const MOST: usize = 256;

pub fn seed(seed: [u8; 8]) {
    POOL.lock().add(seed, mtime());
}

pub struct Random;

impl Device for Random {
    fn read(&self, _off: u64, buf: &mut [u8]) -> KResult<usize> {
        let n = buf.len().min(MOST);
        while !POOL.lock().read(&mut buf[..n]) {
            if process::caller_has_signal() {
                return Err(KError::Interrupted);
            }
            scheduler::sleep_ms(LOOK_MS);
        }
        Ok(n)
    }

    fn write(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }
}
