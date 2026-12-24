#![no_std]
#![no_main]

use libc::{arg, close, open, print, println, read};

const O_RDONLY: u32 = 1;

/// The first 32 bits of the fractional part of `n`'s square or cube root.
const fn root_bits(n: u64, cube: bool) -> u32 {
    // The largest r with r^k <= n * 2^(32 k), from the top bit down.
    let mut r: u128 = 0;
    let mut bit = 36;
    while bit > 0 {
        bit -= 1;
        let t = r | 1 << bit;
        let fits = if cube { t * t * t <= (n as u128) << 96 } else { t * t <= (n as u128) << 64 };
        if fits {
            r = t;
        }
    }
    r as u32
}

/// The constants of FIPS 180-4, from the first 64 primes.
const fn constants() -> ([u32; 8], [u32; 64]) {
    let (mut h, mut k) = ([0; 8], [0; 64]);
    let (mut n, mut found) = (2, 0);
    while found < 64 {
        let mut d = 2;
        while n % d != 0 {
            d += 1;
        }
        if d == n {
            if found < 8 {
                h[found] = root_bits(n, false);
            }
            k[found] = root_bits(n, true);
            found += 1;
        }
        n += 1;
    }
    (h, k)
}

const START: [u32; 8] = constants().0;
static K: [u32; 64] = constants().1;

fn block(h: &mut [u32; 8], data: &[u8]) {
    let mut w = [0u32; 64];
    for (w, b) in w.iter_mut().zip(data.chunks_exact(4)) {
        *w = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    }
    for i in 16..64 {
        let (a, b) = (w[i - 15], w[i - 2]);
        w[i] = w[i - 16]
            .wrapping_add(a.rotate_right(7) ^ a.rotate_right(18) ^ a >> 3)
            .wrapping_add(w[i - 7])
            .wrapping_add(b.rotate_right(17) ^ b.rotate_right(19) ^ b >> 10);
    }
    let mut s = *h;
    for (k, w) in K.iter().zip(w) {
        let [a, b, c, d, e, f, g, last] = s;
        let t = last
            .wrapping_add(e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25))
            .wrapping_add(e & f ^ !e & g)
            .wrapping_add(*k)
            .wrapping_add(w);
        let u = (a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22))
            .wrapping_add(a & b ^ a & c ^ b & c);
        s = [t.wrapping_add(u), a, b, c, d.wrapping_add(t), e, f, g];
    }
    for (h, s) in h.iter_mut().zip(s) {
        *h = h.wrapping_add(s);
    }
}

fn sum(fd: i32) -> Option<[u32; 8]> {
    static mut BUF: [u8; 32768 + 128] = [0; 32768 + 128];
    let buf = unsafe { &mut *(&raw mut BUF) };
    let mut h = START;
    let (mut total, mut held) = (0u64, 0);
    loop {
        let n = read(fd, &mut buf[held..32768]);
        if n < 0 {
            return None;
        }
        total += n as u64;
        held += n as usize;
        if n == 0 {
            break;
        }
        let whole = held / 64 * 64;
        buf[..whole].chunks_exact(64).for_each(|b| block(&mut h, b));
        buf.copy_within(whole..held, 0);
        held -= whole;
    }
    // A one bit, zeros, and the length in bits fill the last block or two.
    let end = if held < 56 { 64 } else { 128 };
    buf[held..end].fill(0);
    buf[held] = 0x80;
    buf[end - 8..end].copy_from_slice(&(total * 8).to_be_bytes());
    buf[..end].chunks_exact(64).for_each(|b| block(&mut h, b));
    Some(h)
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    let mut status = 0;
    for i in 1..argc.max(2) {
        let path = if argc < 2 { "-" } else { unsafe { arg(argv, i) } };
        let fd = if path == "-" { 0 } else { open(path, O_RDONLY) as i32 };
        let result = if fd < 0 { None } else { sum(fd) };
        match result {
            Some(h) => {
                h.iter().for_each(|w| print!("{:08x}", w));
                println!("  {}", path);
            }
            None => {
                println!("sha256sum: cannot read '{}'", path);
                status = 1;
            }
        }
        if fd > 0 {
            let _ = close(fd);
        }
    }
    status
}
