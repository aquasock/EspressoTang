#![no_std]
#![no_main]

use libc::{arg, join, lstat, println, unlink, Directory, StatBuf, PATH_MAX};

fn remove_tree(path: &str, recursive: bool, dir_ok: bool, force: bool, depth: usize) -> i32 {
    if depth > 12 || path == "/" || path == "." || path == ".." {
        if !force {
            println!("rm: refusing to remove '{}'", path);
        }
        return 1;
    }
    let mut st = StatBuf::zeroed();
    if lstat(path, &mut st) < 0 {
        if force {
            return 0;
        }
        println!("rm: cannot remove '{}': No such file or directory", path);
        return 1;
    }
    if st.kind == 2 {
        // Directory
        if !recursive && !dir_ok {
            println!("rm: cannot remove '{}': Is a directory", path);
            return 1;
        }
        if recursive {
            // What cannot be removed keeps the directory from it, which is said below.
            if let Ok(directory) = Directory::read(path) {
                for (_, name) in directory.entries() {
                    let mut buf = [0u8; PATH_MAX];
                    match join(path, name, &mut buf) {
                        Some(sub) => {
                            let _ = remove_tree(sub, true, true, force, depth + 1);
                        }
                        None => println!("rm: '{}/{}': the path is too long", path, name),
                    }
                }
            }
        }
    }
    if unlink(path) < 0 {
        if !force {
            println!("rm: cannot remove '{}'", path);
            return 1;
        }
    }
    0
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    let mut recursive = false;
    let mut force = false;
    let mut dir_ok = false;
    let mut targets = [""; 24];
    let mut nt = 0usize;

    let mut i = 1;
    while i < argc {
        let a = unsafe { arg(argv, i) };
        if a == "--help" {
            println!("Usage: rm [-f] [-r|-R] [-d] FILE...");
            return 0;
        } else if a == "--recursive" {
            recursive = true;
        } else if a == "--force" {
            force = true;
        } else if a == "--dir" {
            dir_ok = true;
        } else if a.starts_with('-') && a.len() > 1 {
            for &b in &a.as_bytes()[1..] {
                match b {
                    b'r' | b'R' => recursive = true,
                    b'f' => force = true,
                    b'd' => dir_ok = true,
                    b'v' => {}
                    _ => {}
                }
            }
        } else if nt < targets.len() {
            targets[nt] = a;
            nt += 1;
        }
        i += 1;
    }

    if nt == 0 {
        if force {
            return 0;
        }
        println!("usage: rm [-rf] FILE...");
        return 1;
    }

    let mut status = 0;
    for k in 0..nt {
        if remove_tree(targets[k], recursive, dir_ok, force, 0) != 0 {
            status = 1;
        }
    }
    status
}
