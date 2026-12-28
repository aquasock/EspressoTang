// SPDX-License-Identifier: GPL-3.0-or-later
//! /dev/core: give the FPGA to another core, from a file on the SD card that
//! tools/core_file.py made.
//!
//! The kernel goes with the core it runs on, so the BL616 does it
//! (bl616/src/core.c). It has no file systems: it is told which sectors the file
//! is in. The system is back when the FPGA loads its flash again.
//!
//! TinySNES is all in its core, which gets a game and what was saved in it. TinyNES's and TinyGBC's cores get more files: the player, from tools/player_file.py, a game,
//! and what was saved in it. The BL616 hands them over, keeps what is saved, and has
//! the FPGA load its flash when the game is over (bl616/src/play.c).

use alloc::vec;
use core::fmt::Write;

use crate::arch::{self, interrupts};
use crate::image::crc32;
use crate::prelude::*;
use crate::scheduler::{self, process, PRIO_DEFAULT};
use crate::vfs::devfs::Device;
use crate::vfs::{self, OpenFlags};
use crate::{console, link, restart, screen};

const HEAD: usize = 512;
const CORE: [u8; 4] = *b"ETC1";
const PROGRAM: [u8; 4] = *b"ETP1";
/// The GW5AST-138's.
const IDCODE: u32 = 0x0001_081b;
const CHUNK: usize = 32 << 10;
/// Places in one message.
const TOGETHER: usize = 6;
/// The BL616 reads the file twice, once before it touches the FPGA.
const WAIT_MS: u64 = 20_000;
const SHOW_MS: u64 = 3_000;

type Places = Vec<(u32, u32)>;

/// Check a core's or a program's file as the BL616 will, and find out where it is.
fn look(path: &str, magic: [u8; 4]) -> KResult<Places> {
    let fd = vfs::open(path, OpenFlags::RDONLY)?;
    let found = (|| {
        let inode = vfs::get_inode(fd)?;
        let size = inode.size() as usize;
        let mut part = vec![0; CHUNK];
        let (mut at, mut sum, mut expected) = (0, !0, 0);
        while at < size {
            let to = if at == 0 { HEAD } else { CHUNK };
            let n = inode.read_at(at as u64, &mut part[..to])?;
            if at == 0 {
                let word = |i: usize| u32::from_le_bytes(part[4 * i..4 * i + 4].try_into().unwrap());
                if n != HEAD || part[..4] != magic || word(4) != !crc32(!0, &part[..16])
                    || word(1) as usize != size - HEAD || magic == CORE && word(3) != IDCODE {
                    return Err(KError::Corrupt);
                }
                expected = word(2);
            } else if n == 0 {
                return Err(KError::Corrupt);
            } else {
                sum = crc32(sum, &part[..n]);
            }
            at += n;
            // A system call has interrupts masked: let the others run.
            scheduler::yield_now();
        }
        if at == 0 || !sum != expected {
            return Err(KError::Corrupt);
        }
        inode.places()
    })();
    let _ = vfs::close(fd);
    found
}

/// Say to the BL616 where the file is that it was last told of.
fn say(places: &Places) -> KResult<()> {
    for some in places.chunks(TOGETHER) {
        let mut line = String::from("core add");
        for (first, count) in some {
            let _ = write!(line, " {first} {count}");
        }
        link::command(&line)?;
    }
    Ok(())
}

/// A task of its own, a moment later, so that who asked can say goodbye.
fn go(_: usize) {
    scheduler::sleep_ms(500);
    // From here on nothing else runs, so nothing uses the card any more.
    let masked = interrupts::disable();
    if let Err(e) = vfs::sync() {
        interrupts::restore(masked);
        return println!("core: not done, the card could not be written: {e:?}");
    }
    println!("\nthe FPGA gets another core; RECONFIG brings this system back");
    link::command_last("core go");
    console::finish_uart();
    // On the way from the launcher to a game nobody is to see it, unless it fails.
    if !screen::is_black() {
        screen::show_last();
    }
    // This core ends here, or the BL616 says why not.
    let wait = |ms| {
        let start = arch::mtime();
        let mut said = false;
        while arch::millis_since(start) < ms {
            if let Some(byte) = console::read_uart() {
                if byte == b'\n' {
                    println!();
                    return true;
                }
                if said || byte == b'c' {
                    said = true;
                    print!("{}", byte as char);
                }
            }
        }
        false
    };
    if !wait(WAIT_MS) {
        println!("core: no word from the BL616");
    }
    println!("restarting with the card's kernel");
    console::finish();
    wait(SHOW_MS);
    restart::with_card()
}

fn whole(path: &str) -> KResult<(Places, u64)> {
    let fd = vfs::open(path, OpenFlags::RDONLY)?;
    let found = vfs::get_inode(fd).and_then(|inode| Ok((inode.places()?, inode.size())));
    let _ = vfs::close(fd);
    found
}

/// Written by root: the path of a core's file, or a line each for it, a program, a
/// game, the game's battery save and its save state, "-" for none but the core and the game; then
/// "resume" for the game to go on from that state, "clock" with the file of the cartridge's
/// clock, and "settings" with what the player is to have as its settings, in hex, as wanted.
/// The BL616 tells whose what it keeps is by the CRC-32 of the game's path, or of the one after
/// "of" if the file was made of another.
pub struct CoreDevice;

impl Device for CoreDevice {
    fn read(&self, _off: u64, _buf: &mut [u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }

    fn write(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        if process::caller_creds().0 != 0 {
            return Err(KError::PermissionDenied);
        }
        let text = core::str::from_utf8(buf).map_err(|_| KError::InvalidArgument)?.trim_end_matches('\n');
        let mut paths: Vec<&str> = text.split('\n').collect();
        let options = paths.split_off(paths.len().min(5));
        let fits = |option: &&str| match option.split_once(' ') {
            Some(("settings", hex)) => hex.len() <= 128 && hex.bytes().all(|b| b.is_ascii_hexdigit()),
            Some(("clock" | "of", path)) => path.starts_with('/'),
            _ => *option == "resume" && paths[4] != "-",
        };
        if !options.iter().all(fits) {
            return Err(KError::InvalidArgument);
        }
        if !matches!(paths.len(), 1 | 5) || paths.iter().enumerate().any(|(i, path)| !path.starts_with('/') && (matches!(i, 0 | 2) || *path != "-")) {
            return Err(KError::InvalidArgument);
        }
        // What is still to be written may be this file.
        vfs::sync()?;
        let core = look(paths[0], CORE)?;
        let mut more = Vec::new();
        if let [program, game, battery, state] = paths[1..] {
            if program != "-" {
                more.push((String::from("core program"), look(program, PROGRAM)?));
            }
            let (places, size) = whole(game)?;
            let of = options.iter().find_map(|option| option.strip_prefix("of ")).unwrap_or(game);
            more.push((alloc::format!("core game {size} {:08x}", !crc32(!0, of.as_bytes())), places));
            let clock = options.iter().find_map(|option| option.strip_prefix("clock ")).unwrap_or("-");
            for (name, path) in [("battery", battery), ("state", state), ("clock", clock)] {
                if path != "-" {
                    let (places, size) = whole(path)?;
                    more.push((alloc::format!("core {name} {size}"), places));
                }
            }
        }
        link::command("core begin")?;
        say(&core)?;
        for (line, places) in &more {
            link::command(line)?;
            say(places)?;
        }
        for option in options.iter().filter(|option| !option.starts_with("clock ") && !option.starts_with("of ")) {
            link::command(&alloc::format!("core {option}"))?;
        }
        scheduler::spawn("core", go, 0, 0, PRIO_DEFAULT + 10)?;
        Ok(buf.len())
    }
}
