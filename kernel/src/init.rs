//! Process 1: mounts, puts the built-in programs in /bin and keeps a shell on
//! the console.

use crate::arch::{context, interrupts};
use crate::fs::{exec, fat32::Fat32, procfs::ProcFs, ramfs::RamFs};
use crate::prelude::*;
use crate::scheduler::{self, process, PRIO_DEFAULT};
use crate::vfs::{self, FileSystem, OpenFlags};
use crate::{sd, share, starts, tty};

include!(concat!(env!("OUT_DIR"), "/programs.rs"));

/// Settings to start with. Those on the card are the user's to change.
const SETTINGS: &[(&str, &str)] = &[
    ("/etc/hostname", "espressotang\n"),
    ("/etc/passwd", "root:x:0:0:root:/root:/bin/sh\n"),
    ("/etc/group", "root:x:0:\n"),
    ("/etc/profile", "# Read by the shell when the system starts: only lines like these.\n\
        export PATH=/bin:/sd/bin\nexport TERM=xterm\n"),
];

pub fn write_file(path: &str, data: &[u8]) -> KResult<()> {
    let fd = vfs::open(path, OpenFlags(OpenFlags::WRONLY.0 | OpenFlags::CREATE.0 | OpenFlags::TRUNC.0))?;
    let written = (|| {
        let mut done = 0;
        while done < data.len() {
            done += vfs::write(fd, &data[done..])?;
        }
        Ok(())
    })();
    written.and(vfs::close(fd))
}

fn set_up() -> KResult<()> {
    vfs::mount("/", unsize!(RamFs::new() => dyn FileSystem))?;
    for dir in ["/bin", "/dev", "/etc", "/proc", "/root", "/tmp"] {
        vfs::mkdir(dir)?;
    }
    vfs::mount("/dev", unsize!(vfs::devfs::init()? => dyn FileSystem))?;
    vfs::mount("/proc", unsize!(Arc::new(ProcFs) => dyn FileSystem))?;
    vfs::seed_fd_table(process::get_current_pid().unwrap(), tty::console())?;
    for (name, data) in PROGRAMS {
        let path = alloc::format!("/bin/{name}");
        write_file(&path, data)?;
        vfs::chmod(&path, 0o755)?;
    }
    Ok(())
}

/// Have /root and /etc on the card, if it can be, and give them what they
/// lack. In memory otherwise. The programs in /bin stay the kernel's own.
fn set_up_home(card: bool) {
    if card {
        for (from, to) in [("/sd/root", "/root"), ("/sd/etc", "/etc"), ("/sd/bin", "")] {
            let ready = match vfs::mkdir(from) {
                Err(KError::AlreadyExists) | Ok(()) => vfs::readdir(from).map(drop),
                Err(e) => Err(e),
            };
            let ready = ready.and_then(|()| if to.is_empty() { Ok(()) } else { vfs::mount::bind(from, to) });
            if let Err(e) = ready {
                println!("{from} cannot be used: {e:?}");
            }
        }
    }
    for (path, text) in SETTINGS {
        let made = match vfs::stat(path) {
            Err(KError::NotFound) => write_file(path, text.as_bytes()),
            other => other.map(drop),
        };
        if let Err(e) = made {
            println!("{path}: {e:?}");
        }
    }
}

/// Stores what changed on the card, once it has been quiet.
fn keep_card(volume: usize) {
    let volume = unsafe { &*(volume as *const Fat32) };
    loop {
        scheduler::sleep_ms(250);
        volume.tick();
    }
}

/// The SD card's volume at /sd. The system does without one.
fn mount_card() -> bool {
    let mounted = (|| {
        let card = sd::start()?;
        let volume = Fat32::open()?;
        let size = volume.stat();
        if volume.unchecked() {
            println!("/sd was not finished with before: check the card on a PC");
        }
        vfs::mkdir("/sd")?;
        vfs::mount("/sd", unsize!(volume.clone() => dyn FileSystem))?;
        scheduler::spawn("sd", keep_card, Arc::into_raw(volume) as usize, 0, PRIO_DEFAULT)?;
        Ok::<_, KError>((card, size))
    })();
    match &mounted {
        Ok((high_speed, size)) => println!("SD card at /sd: {} MB, {} free{}",
            size.total_bytes / 1_000_000, (size.total_bytes - size.used_bytes) / 1_000_000,
            if *high_speed { ", high speed" } else { "" }),
        Err(e) => println!("no SD card at /sd: {e:?}"),
    }
    mounted.is_ok()
}

pub fn run(_: usize) {
    process::register_process("init", scheduler::current(), false, None);
    set_up().expect("the root filesystem");
    println!("stack guard {}", if context::stack_guard_on() { "on" } else { "ABSENT" });
    println!("{} programs in /bin", PROGRAMS.len());
    let card = mount_card();
    set_up_home(card);
    if card {
        starts::record();
    }
    loop {
        // With no environment, it reads /etc/profile.
        let shell = exec::prepare("/bin/sh", &["sh"], &[])
            .and_then(|p| process::start("/bin/sh", p.loaded, PRIO_DEFAULT));
        match shell {
            Ok(pid) => {
                let code = wait_for(pid);
                share::exited();
                println!("init: the shell ended with {code}; starting another");
                tty::set_foreground(0);
            }
            Err(e) => {
                println!("init: no shell: {e:?}");
                scheduler::sleep_ms(1000);
            }
        }
    }
}

/// Reap children, orphans among them, until `shell` is one.
fn wait_for(shell: process::Pid) -> i32 {
    loop {
        // The look and the block together, or an exit between them is missed.
        let child = interrupts::critical_section(|| {
            let child = process::take_zombie_child(1);
            if child.is_none() {
                scheduler::block_current_noswitch();
            }
            child
        });
        match child {
            Some((pid, code, image)) => {
                process::release_resources(pid, image);
                if pid == shell {
                    return code;
                }
            }
            None => scheduler::yield_now(),
        }
    }
}
