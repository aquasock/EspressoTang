//! /sd/starts.txt: a line for every start of the system, the last hundred, so
//! that one nobody watched can be seen later.

use crate::arch::timer;
use crate::init::write_file;
use crate::prelude::*;
use crate::vfs::{self, file::SeekFrom, OpenFlags};

const FILE: &str = "/sd/starts.txt";
const NEW: &str = "/sd/starts.new";
const LINES: usize = 100;
/// More than the hundred lines take.
const TAIL: u64 = 8192;

/// The end of the file; nothing if there is no file.
fn tail() -> KResult<Vec<u8>> {
    let size = match vfs::stat(FILE) {
        Err(KError::NotFound) => return Ok(Vec::new()),
        other => other?.size,
    };
    let fd = vfs::open(FILE, OpenFlags::RDONLY)?;
    let mut text = alloc::vec![0; size.min(TAIL) as usize];
    let read = (|| {
        vfs::seek(fd, SeekFrom::Start(size.saturating_sub(TAIL)))?;
        let mut done = 0;
        while done < text.len() {
            match vfs::read(fd, &mut text[done..])? {
                0 => break,
                n => done += n,
            }
        }
        Ok(done)
    })();
    let closed = vfs::close(fd);
    text.truncate(read?);
    closed.map(|()| text)
}

/// The number of a line this module wrote.
fn number(line: &str) -> Option<u32> {
    line.strip_prefix("start ")?.split_once(": ")?.0.parse().ok()
}

/// The lines to have now, given those there were. Others' lines are dropped.
fn next(old: &[u8], ms: u64) -> (u32, String) {
    let lines: Vec<&str> = old.split(|&b| b == b'\n')
        .filter_map(|l| core::str::from_utf8(l).ok())
        .filter(|l| number(l).is_some())
        .collect();
    let this = lines.last().and_then(|l| number(l)).unwrap_or(0).saturating_add(1);
    let mut text = String::new();
    for line in &lines[lines.len().saturating_sub(LINES - 1)..] {
        text.push_str(line);
        text.push('\n');
    }
    text.push_str(&alloc::format!("start {this}: {}.{} s after the core was loaded\n", ms / 1000, ms % 1000 / 100));
    (this, text)
}

/// Add this start, and have it on the card on return. The old file stays whole
/// until the new one takes its place in one write.
pub fn record() {
    let done = (|| {
        let (this, text) = next(&tail()?, timer::uptime_ms());
        write_file(NEW, text.as_bytes())?;
        vfs::rename(NEW, FILE)?;
        vfs::sync()?;
        Ok::<_, KError>(this)
    })();
    match done {
        Ok(this) => println!("start {this} noted in {FILE}"),
        Err(e) => println!("{FILE}: {e:?}"),
    }
}
