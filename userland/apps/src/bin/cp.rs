#![no_std]
#![no_main]

use libc::{
    arg, chmod, close, join, lstat, mkdir, open, println, read, readlink, stat, symlink, write,
    Directory, StatBuf, PATH_MAX, O_CREATE, O_RDONLY, O_TRUNC, O_WRONLY,
};

fn copy_one(src: &str, dst: &str, recursive: bool, preserve: bool, depth: usize) -> i32 {
    if depth > 10 {
        println!("cp: '{}' is too deep", src);
        return 1;
    }
    let mut st = StatBuf::zeroed();
    if lstat(src, &mut st) < 0 {
        println!("cp: cannot stat '{}'", src);
        return 1;
    }
    if st.kind == 4 {
        let mut lbuf = [0u8; 96];
        let n = readlink(src, &mut lbuf);
        if n > 0 {
            if let Ok(target) = core::str::from_utf8(&lbuf[..n as usize]) {
                if symlink(target, dst) >= 0 {
                    return 0;
                }
            }
        }
        return 1;
    }
    if st.kind == 2 {
        if !recursive {
            println!("cp: -r not specified; omitting directory '{}'", src);
            return 1;
        }
        let mut dst_st = StatBuf::zeroed();
        if stat(dst, &mut dst_st) < 0 && mkdir(dst) < 0 {
            println!("cp: cannot create directory '{}'", dst);
            return 1;
        }
        if preserve {
            let _ = chmod(dst, st.mode as u32);
        }
        let directory = match Directory::read(src) {
            Ok(directory) => directory,
            Err(_) => {
                println!("cp: cannot read '{}'", src);
                return 1;
            }
        };
        let mut rc = 0;
        for (_, name) in directory.entries() {
            let mut sbuf = [0u8; PATH_MAX];
            let mut tbuf = [0u8; PATH_MAX];
            if let (Some(sp), Some(dp)) = (join(src, name, &mut sbuf), join(dst, name, &mut tbuf)) {
                rc |= copy_one(sp, dp, true, preserve, depth + 1);
            } else {
                println!("cp: '{}/{}' to '{}': the path is too long", src, name, dst);
                rc = 1;
            }
        }
        return rc;
    }

    // One file by two names, as /etc and /sd/etc have: copying would empty it.
    let mut dst_st = StatBuf::zeroed();
    if stat(dst, &mut dst_st) >= 0 && dst_st.kind == 1 && dst_st.ino == st.ino {
        println!("cp: '{}' and '{}' are the same file", src, dst);
        return 1;
    }
    let sfd = open(src, O_RDONLY);
    if sfd < 0 {
        println!("cp: cannot open '{}'", src);
        return 1;
    }
    let dfd = open(dst, O_WRONLY | O_CREATE | O_TRUNC);
    if dfd < 0 {
        close(sfd as i32);
        println!("cp: cannot create '{}'", dst);
        return 1;
    }
    static mut BUF: [u8; 32768] = [0; 32768];
    let buf = unsafe { &mut *(&raw mut BUF) };
    let mut status = 0;
    loop {
        let n = read(sfd as i32, buf);
        if n < 0 {
            status = 1;
            break;
        }
        if n == 0 {
            break;
        }
        let mut written = 0usize;
        while written < n as usize {
            let w = write(dfd as i32, &buf[written..n as usize]);
            if w <= 0 {
                status = 1;
                break;
            }
            written += w as usize;
        }
        if status != 0 {
            break;
        }
    }
    close(sfd as i32);
    if close(dfd as i32) < 0 {
        status = 1;
    }
    if status != 0 {
        println!("cp: error copying '{}' to '{}'", src, dst);
    }
    if status == 0 && preserve {
        let _ = chmod(dst, st.mode as u32);
    }
    status
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    let mut recursive = false;
    let mut preserve = false;
    let mut paths = [""; 16];
    let mut np = 0usize;

    for i in 1..argc {
        let a = unsafe { arg(argv, i) };
        if a == "-h" || a == "--help" {
            println!("Usage: cp [-r|-R] [-p] SOURCE... DEST");
            return 0;
        } else if a.starts_with('-') && a.len() > 1 {
            for &b in &a.as_bytes()[1..] {
                match b {
                    b'r' | b'R' | b'a' => {
                        recursive = true;
                        if b == b'a' {
                            preserve = true;
                        }
                    }
                    b'p' => preserve = true,
                    _ => {}
                }
            }
        } else if np < paths.len() {
            paths[np] = a;
            np += 1;
        }
    }

    if np < 2 {
        println!("usage: cp [-r] [-p] SOURCE... DEST");
        return 1;
    }

    let dst = paths[np - 1];
    let mut dst_st = StatBuf::zeroed();
    let dst_is_dir = stat(dst, &mut dst_st) >= 0 && dst_st.kind == 2;

    if np > 2 && !dst_is_dir {
        println!("cp: target '{}' is not a directory", dst);
        return 1;
    }

    let mut status = 0;
    for k in 0..(np - 1) {
        let src = paths[k];
        if dst_is_dir {
            let base = src.trim_end_matches('/').rsplit('/').next().unwrap_or(src);
            let mut dbuf = [0u8; PATH_MAX];
            if let Some(full_dst) = join(dst, base, &mut dbuf) {
                status |= copy_one(src, full_dst, recursive, preserve, 0);
            } else {
                println!("cp: '{}' to '{}': the path is too long", src, dst);
                status = 1;
            }
        } else if copy_one(src, dst, recursive, preserve, 0) != 0 {
            status = 1;
        }
    }
    status
}
