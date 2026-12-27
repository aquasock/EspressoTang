//! Process 1: mounts, puts the built-in programs in /bin and keeps a shell on
//! the console.

use crate::arch::{context, interrupts};
use crate::fs::{exec, fat32::Fat32, procfs::ProcFs, ramfs::RamFs};
use crate::prelude::*;
use crate::scheduler::{self, process, PRIO_DEFAULT};
use crate::vfs::{self, FileSystem, OpenFlags};
use crate::{i2c, net, screen, sd, share, starts, tty};
use crate::arch::timer::uptime_ms;

include!(concat!(env!("OUT_DIR"), "/programs.rs"));

/// Settings to start with. Those on the card are the user's to change.
const SETTINGS: &[(&str, &str)] = &[
    ("/etc/hostname", "espressotang\n"),
    ("/etc/passwd", "root:x:0:0:root:/root:/bin/sh\n"),
    ("/etc/group", "root:x:0:\n"),
    ("/etc/profile", "# Read by the shell when the system starts: only lines like these.\n\
        export PATH=/bin:/sd/bin\nexport TERM=xterm\n"),
];

/// How often init looks whether there is a network.
const LOOK_MS: u64 = 500;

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

/// What to run before the shell, this once: a line for the program's path and one
/// for each argument. A program that has the FPGA given to another core leaves it.
const NEXT: &str = "/etc/next";
const NEXT_MOST: usize = 1024;
/// As the last line in it, it is what the user waits for.
const LAUNCHER: &str = "/bin/launcher";

/// It is gone before it is used, so that it cannot stop every start.
fn take_next() -> Option<String> {
    let fd = vfs::open(NEXT, OpenFlags::RDONLY).ok()?;
    let mut text = alloc::vec![0; NEXT_MOST];
    let read = vfs::read(fd, &mut text);
    let _ = vfs::close(fd);
    if let Err(e) = vfs::unlink(NEXT).and_then(|()| vfs::sync()) {
        println!("{NEXT} cannot be removed, and is not used: {e:?}");
        return None;
    }
    text.truncate(read.ok()?);
    String::from_utf8(text).ok()
}

/// The launcher's "Autostart", in its settings, which are JSON. What
/// cannot be read is no.
fn launcher_wanted() -> bool {
    const SETTINGS: &str = "/sd/retro-go/config/launcher.json";
    const KEY: &str = "\"StartWithBoard\"";
    let Ok(fd) = vfs::open(SETTINGS, OpenFlags::RDONLY) else { return false };
    let mut text = alloc::vec![0; 4096];
    let read = vfs::read(fd, &mut text);
    let _ = vfs::close(fd);
    text.truncate(read.unwrap_or(0));
    let Ok(text) = core::str::from_utf8(&text) else { return false };
    let Some((_, after)) = text.split_once(KEY) else { return false };
    let Some(value) = after.trim_start().strip_prefix(':') else { return false };
    let end = value.find([',', '}']).unwrap_or(value.len());
    matches!(value[..end].trim(), "1" | "true")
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

/// Runs a program before the shell, until it ends.
fn run_first(argv: &[&str], server: &mut Server) {
    let path = argv.first().copied().unwrap_or("");
    match exec::prepare(path, argv, &[]).and_then(|p| process::start(path, p.loaded, PRIO_DEFAULT)) {
        Ok(pid) => {
            // A job of its own, as the shell would make it, for Ctrl-C.
            let _ = process::set_pgid(pid, pid);
            tty::set_foreground(pid);
            wait_for(pid, server);
            share::exited();
            tty::set_foreground(0);
        }
        Err(e) => println!("init: {path}: {e:?}"),
    }
}

pub fn run(_: usize) {
    process::register_process("init", scheduler::current(), false, None);
    set_up().expect("the root filesystem");
    println!("stack guard {}", if context::stack_guard_on() { "on" } else { "ABSENT" });
    println!("{} programs in /bin", PROGRAMS.len());
    i2c::clock::start();         // before the card, whose files take the time
    let card = mount_card();
    set_up_home(card);
    if card {
        starts::record();
    }
    let mut server = Server::default();
    // The screen is black so far, and stays so on the way to the launcher.
    if let Some(text) = take_next() {
        let argv: Vec<_> = text.lines().collect();
        if argv.last() != Some(&LAUNCHER) {
            screen::show_console();
        }
        run_first(&argv, &mut server);
    } else if card && launcher_wanted() {
        // tools/one_wire.py looks for this, and presses Ctrl-C.
        println!("init: the launcher first; Ctrl-C or its Quit for the shell");
        run_first(&[LAUNCHER], &mut server);
    }
    screen::show_console();
    loop {
        // With no environment, it reads /etc/profile.
        let shell = exec::prepare("/bin/sh", &["sh"], &[])
            .and_then(|p| process::start("/bin/sh", p.loaded, PRIO_DEFAULT));
        match shell {
            Ok(pid) => {
                let code = wait_for(pid, &mut server);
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

/// The SSH server, which init starts once there is a network. Bluetooth mode has
/// none.
#[derive(Default)]
struct Server {
    pid: Option<process::Pid>,
    not_before: u64,
    /// It said why, or was told to stop.
    stopped: bool,
}

impl Server {
    const PATH: &'static str = "/bin/sshd";
    const AGAIN_MS: u64 = 10_000;

    fn look(&mut self) {
        if self.stopped || self.pid.is_some() || uptime_ms() < self.not_before || !net::ready() {
            return;
        }
        self.not_before = uptime_ms() + Self::AGAIN_MS;
        match exec::prepare(Self::PATH, &["sshd"], &[])
            .and_then(|p| process::start(Self::PATH, p.loaded, PRIO_DEFAULT)) {
            Ok(pid) => self.pid = Some(pid),
            Err(e) => println!("init: no sshd: {e:?}"),
        }
    }

    fn ended(&mut self, code: i32) {
        self.pid = None;
        // By itself, having said why; or by `kill`, SIGINT, SIGKILL or SIGTERM.
        self.stopped = matches!(code, 0..=2 | -2 | -9 | -15);
        if !self.stopped {
            println!("init: sshd ended with {code}; starting it again");
        }
    }
}

/// Reap children, orphans among them, until `shell` is one.
fn wait_for(shell: process::Pid, server: &mut Server) -> i32 {
    loop {
        server.look();
        // The look and the block together, or an exit between them is missed.
        let child = interrupts::critical_section(|| {
            let child = process::take_zombie_child(1);
            if child.is_none() {
                scheduler::sleep_ms_noswitch(LOOK_MS);
            }
            child
        });
        match child {
            Some((pid, code, image)) => {
                process::release_resources(pid, image);
                if pid == shell {
                    return code;
                }
                if Some(pid) == server.pid {
                    server.ended(code);
                }
            }
            None => scheduler::yield_now(),
        }
    }
}
