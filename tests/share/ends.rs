// SPDX-License-Identifier: GPL-3.0-or-later
// The kernel's kept output and random numbers, for ctypes.
#[path = "../../kernel/src/random/pool.rs"]
mod pool;
#[path = "../../kernel/src/ring.rs"]
mod ring;
use std::slice::{from_raw_parts, from_raw_parts_mut};

type Ring = ring::Ring<256>;

#[no_mangle]
pub extern "C" fn r_new() -> *mut Ring {
    Box::into_raw(Box::new(Ring::new()))
}

#[no_mangle]
pub extern "C" fn r_write(r: &mut Ring, data: *const u8, len: usize) {
    r.write(unsafe { from_raw_parts(data, len) });
}

#[no_mangle]
pub extern "C" fn r_recent(r: &Ring, most: usize) -> u64 {
    r.recent(most)
}

/// The bytes read, or -1 if some were gone.
#[no_mangle]
pub extern "C" fn r_read(r: &Ring, place: &mut u64, until: u64, out: *mut u8, len: usize) -> isize {
    match r.read(place, until.min(r.total()), unsafe { from_raw_parts_mut(out, len) }) {
        (0, true) => -1,
        (_, true) => -2,
        (n, false) => n as isize,
    }
}

#[no_mangle]
pub extern "C" fn p_new() -> *mut pool::Pool {
    Box::into_raw(Box::new(pool::Pool::new()))
}

#[no_mangle]
pub extern "C" fn p_add(p: &mut pool::Pool, seed: u64, time: u64) {
    p.add(seed.to_le_bytes(), time);
}

#[no_mangle]
pub extern "C" fn p_read(p: &mut pool::Pool, out: *mut u8, len: usize) -> bool {
    p.read(unsafe { from_raw_parts_mut(out, len) })
}
