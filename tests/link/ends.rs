// SPDX-License-Identifier: GPL-3.0-or-later
// The kernel's message code, for ctypes.
#[path = "../../kernel/src/link/frame.rs"]
mod frame;
use frame::{Decoder, Event};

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
