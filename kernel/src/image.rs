//! /dev/kernel: the running kernel as the file the boot ROM starts from the SD
//! card (fpga/core/boot/card.h), the same bytes as tools/kernel_file.py makes.

use crate::arch::sync::Mutex;
use crate::prelude::*;
use crate::vfs::devfs::Device;

pub const HEAD: usize = 512;
pub const MAGIC: [u8; 4] = *b"ETK1";

extern "C" {
    static __text_start: u8;
    static __data_start: u8;
    static __data_end: u8;
    static __data_copy: u8;
}

pub struct Image;

/// The image's checksum, once it has been worked out.
static CHECKSUM: Mutex<Option<u32>> = Mutex::new(None);

/// The kernel as it was loaded: its code and constants, which do not change,
/// and the copy of its data that start.S made.
fn parts() -> (&'static [u8], &'static [u8]) {
    let at = |symbol: *const u8| symbol as usize;
    let (start, data, end) = (&raw const __text_start, at(&raw const __data_start), at(&raw const __data_end));
    unsafe {
        (core::slice::from_raw_parts(start, data - at(start)),
         core::slice::from_raw_parts(&raw const __data_copy, end - data))
    }
}

/// IEEE CRC-32, inverted before and after.
pub fn crc32(crc: u32, bytes: &[u8]) -> u32 {
    bytes.iter().fold(crc, |crc, &b| {
        (0..8).fold(crc ^ b as u32, |c, _| c >> 1 ^ (0xedb8_8320 & (c & 1).wrapping_neg()))
    })
}

fn head() -> [u8; HEAD] {
    let (code, data) = parts();
    let known = *CHECKSUM.lock();
    let checksum = known.unwrap_or_else(|| !crc32(crc32(!0, code), data));
    *CHECKSUM.lock() = Some(checksum);
    let base = code.as_ptr() as u32;
    let mut head = [0; HEAD];
    head[..4].copy_from_slice(&MAGIC);
    let words = [base, (code.len() + data.len()) as u32, base, checksum];
    for (to, word) in head[4..].chunks_exact_mut(4).zip(words) {
        to.copy_from_slice(&word.to_le_bytes());
    }
    let sum = !crc32(!0, &head[..20]);
    head[20..24].copy_from_slice(&sum.to_le_bytes());
    head
}

impl Device for Image {
    fn read(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        let head = if off < HEAD as u64 { head() } else { [0; HEAD] };
        let (code, data) = parts();
        let (mut skip, mut got) = (off as usize, 0);
        for part in [&head[..], code, data] {
            let rest = part.get(skip..).unwrap_or(&[]);
            skip = skip.saturating_sub(part.len());
            let n = rest.len().min(buf.len() - got);
            buf[got..got + n].copy_from_slice(&rest[..n]);
            got += n;
        }
        Ok(got)
    }

    fn write(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::PermissionDenied)
    }
}
