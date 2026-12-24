#![no_std]
#![no_main]

use libc::{arg, find_program, getenv, println, PATH_MAX};

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    if argc < 2 {
        println!("usage: which <program>");
        return 1;
    }
    let name = unsafe { arg(argv, 1) };
    let path = getenv("PATH").unwrap_or("/bin");
    match find_program(name, path, &mut [0; PATH_MAX]) {
        Some(found) => {
            println!("{}", found);
            0
        }
        None => {
            println!("which: no {} in ({})", name, path);
            1
        }
    }
}
