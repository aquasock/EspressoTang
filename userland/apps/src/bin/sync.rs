#![no_std]
#![no_main]

use libc::{println, sync};

#[no_mangle]
pub extern "C" fn main(_argc: i32, _argv: *const *const u8) -> i32 {
    let status = sync();
    if status < 0 {
        println!("sync: failed (errno {})", status);
        return 1;
    }
    0
}
