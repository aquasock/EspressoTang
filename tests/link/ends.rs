// SPDX-License-Identifier: GPL-3.0-or-later
// The kernel's message code, for ctypes.
#[path = "../../kernel/src/link/frame.rs"]
mod frame;
#[path = "../../kernel/src/link/parts.rs"]
mod parts;
use frame::{Decoder, Event};

/// The frame's parts, each after its length's two bytes.
#[no_mangle]
pub extern "C" fn k_split(frame: *const u8, len: usize, count: *mut u8, out: *mut u8) -> usize {
    let mut at = 0;
    parts::split(unsafe { std::slice::from_raw_parts(frame, len) }, unsafe { &mut *count }, |part| unsafe {
        out.add(at).copy_from((part.len() as u16).to_le_bytes().as_ptr(), 2);
        out.add(at + 2).copy_from(part.as_ptr(), part.len());
        at += 2 + part.len();
    });
    at
}

#[no_mangle]
pub extern "C" fn k_joiner() -> *mut parts::Joiner {
    Box::into_raw(Box::new(parts::Joiner::new()))
}

#[no_mangle]
pub extern "C" fn k_join(j: *mut parts::Joiner, part: *const u8, len: usize, out: *mut u8) -> usize {
    match unsafe { (*j).take(std::slice::from_raw_parts(part, len)) } {
        Some(frame) => unsafe {
            out.copy_from(frame.as_ptr(), frame.len());
            frame.len()
        },
        None => 0,
    }
}

#[no_mangle]
pub extern "C" fn k_encode(kind: u8, data: *const u8, len: usize, out: *mut u8) -> usize {
    let data = unsafe { std::slice::from_raw_parts(data, len) };
    frame::encode(kind, data, unsafe { &mut *(out as *mut [u8; frame::WIRE]) })
}

/// For each byte: 0 nothing, 1 text, 2 damaged, or 3 and a message in `out`.
#[no_mangle]
pub extern "C" fn k_feed(d: *mut Decoder, byte: u8, out: *mut u8, len: *mut usize) -> u32 {
    let d = unsafe { &mut *d };
    match d.feed(byte) {
        Event::None => 0,
        Event::Text => 1,
        Event::Bad => 2,
        Event::Message(kind) => unsafe {
            *out = kind;
            out.add(1).copy_from(d.data().as_ptr(), d.data().len());
            *len = 1 + d.data().len();
            3
        },
    }
}

#[no_mangle]
pub extern "C" fn k_new() -> *mut Decoder {
    Box::into_raw(Box::new(Decoder::new()))
}
