//! The program loader: static position-independent RV32 executables.
//!
//! EspressoWatch patches programs into fixed 48 KB slots, since its compiler
//! cannot make them relocatable. Here each program gets one block of the heap,
//! as large as it needs, and the only relocation is R_RISCV_RELATIVE.

use alloc::alloc::{alloc_zeroed, dealloc, Layout};

use crate::fs::exec_args;
use crate::prelude::*;
use crate::vfs::{self, OpenFlags};

const EM_RISCV: u32 = 243;
const ET_DYN: u32 = 3;
const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const DT_RELA: u32 = 7;
const DT_RELASZ: u32 = 8;
const R_RISCV_RELATIVE: u32 = 3;
const PF_X: usize = 1;
const PAGE: usize = 4096;
/// The file header, an entry of its program table, and the most of those.
const HEADER: usize = 52;
const ENTRY: usize = 32;
const MOST_ENTRIES: usize = 16;
/// Far beyond any program here; stops a damaged header asking for the DDR3.
const MAX_IMAGE: usize = 256 << 20;

/// The memory a program was loaded into, freed on drop.
pub struct Image {
    base: *mut u8,
    layout: Layout,
}

unsafe impl Send for Image {}

impl Image {
    /// The image's end, if `address` is inside it.
    pub fn end_of(&self, address: usize) -> Option<usize> {
        let base = self.base as usize;
        (base..base + self.layout.size()).contains(&address).then_some(base + self.layout.size())
    }

    fn bytes(&mut self) -> &mut [u8] {
        unsafe { core::slice::from_raw_parts_mut(self.base, self.layout.size()) }
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        unsafe { dealloc(self.base, self.layout) };
    }
}

pub struct LoadedElf {
    pub image: Image,
    pub entry: usize,
    /// The argument blob, which the program's entry receives.
    pub args: usize,
}

fn word(bytes: &[u8], at: usize) -> KResult<u32> {
    let end = at.checked_add(4).ok_or(KError::Corrupt)?;
    let b = bytes.get(at..end).ok_or(KError::Corrupt)?;
    Ok(u32::from_le_bytes(b.try_into().unwrap()))
}

/// Fill `buf` from byte `off` of a file.
fn read_at(fd: vfs::Fd, off: usize, buf: &mut [u8]) -> KResult<()> {
    vfs::seek(fd, vfs::SeekFrom::Start(off as u64))?;
    let mut got = 0;
    while got < buf.len() {
        match vfs::read(fd, &mut buf[got..])? {
            0 => return Err(KError::Corrupt),
            n => got += n,
        }
    }
    Ok(())
}

/// A piece of the file and where it goes in the image.
struct Segment {
    offset: usize,
    address: usize,
    in_file: usize,
    in_memory: usize,
}

/// What a program's headers say, checked against each other and the file's
/// length, as EspressoOS 0.1.1 does: nothing else is read or allocated before.
struct Plan {
    segments: Vec<Segment>,
    dynamic: Option<(usize, usize)>,
    size: usize,
    entry: usize,
}

fn plan(fd: vfs::Fd) -> KResult<Plan> {
    let length = vfs::seek(fd, vfs::SeekFrom::End(0))?;
    let mut head = [0; HEADER];
    read_at(fd, 0, &mut head)?;
    if head[..6] != *b"\x7fELF\x01\x01"
        || word(&head, 16)? != EM_RISCV << 16 | ET_DYN
        || word(&head, 42)? & 0xffff != ENTRY as u32
    {
        return Err(KError::Corrupt);
    }
    let entry = word(&head, 24)? as usize;
    let table = word(&head, 28)? as usize;
    let count = (word(&head, 42)? >> 16) as usize;
    if count == 0 || count > MOST_ENTRIES {
        return Err(KError::Corrupt);
    }
    let mut entries = alloc::vec![0; count * ENTRY];
    read_at(fd, table, &mut entries)?;

    let (mut segments, mut dynamic, mut size, mut starts) = (Vec::<Segment>::new(), None, 0, false);
    for e in entries.chunks_exact(ENTRY) {
        let field = |i: usize| word(e, i * 4).map(|w| w as usize);
        let (offset, address, in_file, in_memory) = (field(1)?, field(2)?, field(4)?, field(5)?);
        match field(0)? as u32 {
            PT_LOAD if in_memory != 0 => {
                let end = address.checked_add(in_memory).ok_or(KError::Corrupt)?;
                let apart = |s: &Segment| end <= s.address || s.address + s.in_memory <= address;
                if in_file > in_memory
                    || offset as u64 + in_file as u64 > length
                    || end > MAX_IMAGE
                    || !segments.iter().all(apart)
                {
                    return Err(KError::Corrupt);
                }
                size = size.max(end);
                // In code from the file, not in memory that starts as zeros.
                starts |= field(6)? & PF_X != 0 && (address..address + in_file).contains(&entry);
                segments.push(Segment { offset, address, in_file, in_memory });
            }
            PT_DYNAMIC => dynamic = Some((address, in_file)),
            _ => {}
        }
    }
    if !starts {
        return Err(KError::Corrupt);
    }
    Ok(Plan { segments, dynamic, size, entry })
}

/// Load `path` and write its arguments after it.
pub fn load(path: &str, argv: &[&str], envp: &[&str]) -> KResult<LoadedElf> {
    let fd = vfs::open(path, OpenFlags::RDONLY)?;
    let loaded = load_open(fd, argv, envp);
    let _ = vfs::close(fd);
    loaded
}

fn load_open(fd: vfs::Fd, argv: &[&str], envp: &[&str]) -> KResult<LoadedElf> {
    let Plan { segments, dynamic, size, entry } = plan(fd)?;
    let args = size.next_multiple_of(16);
    let blob = exec_args::blob_len(argv, envp);
    let layout = Layout::from_size_align(args + blob, PAGE).map_err(|_| KError::NoMem)?;
    let base = unsafe { alloc_zeroed(layout) };
    if base.is_null() {
        return Err(KError::NoMem);
    }
    let mut image = Image { base, layout };
    let at = base as usize;

    for s in segments {
        read_at(fd, s.offset, &mut image.bytes()[s.address..s.address + s.in_file])?;
    }
    if let Some((address, length)) = dynamic {
        relocate(&mut image.bytes()[..size], at, address, length)?;
    }
    exec_args::write_blob(&mut image.bytes()[args..], (at + args) as u32, argv, envp);
    // The code was written through the D-cache; the I-cache may hold what was
    // here before.
    #[cfg(target_arch = "riscv32")]     // not in tests/elf
    unsafe {
        core::arch::asm!("fence.i")
    };
    Ok(LoadedElf { image, entry: at + entry, args: at + args })
}

fn relocate(image: &mut [u8], base: usize, dynamic: usize, length: usize) -> KResult<()> {
    let within = |start: usize, length: usize| {
        let end = start.checked_add(length).filter(|&end| end <= image.len());
        end.map(|end| start..end).ok_or(KError::Corrupt)
    };
    let (mut table, mut bytes) = (0, 0);
    for at in within(dynamic, length)?.step_by(8) {
        match word(image, at)? {
            DT_RELA => table = word(image, at + 4)? as usize,
            DT_RELASZ => bytes = word(image, at + 4)? as usize,
            0 => break,
            _ => {}
        }
    }
    for at in within(table, bytes)?.step_by(12) {
        let (place, info, addend) = (word(image, at)? as usize, word(image, at + 4)?, word(image, at + 8)?);
        if info != R_RISCV_RELATIVE {
            return Err(KError::NotSupported);
        }
        let value = (base as u32).wrapping_add(addend);
        let end = place.checked_add(4).ok_or(KError::Corrupt)?;
        image.get_mut(place..end).ok_or(KError::Corrupt)?.copy_from_slice(&value.to_le_bytes());
    }
    Ok(())
}
