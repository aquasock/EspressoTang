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
const PAGE: usize = 4096;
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

fn read_file(path: &str) -> KResult<Vec<u8>> {
    let fd = vfs::open(path, OpenFlags::RDONLY)?;
    let read = || {
        let size = vfs::seek(fd, vfs::SeekFrom::End(0))? as usize;
        vfs::seek(fd, vfs::SeekFrom::Start(0))?;
        let mut file = alloc::vec![0; size];
        let mut got = 0;
        while got < size {
            match vfs::read(fd, &mut file[got..])? {
                0 => return Err(KError::Corrupt),
                n => got += n,
            }
        }
        Ok(file)
    };
    let file = read();
    let _ = vfs::close(fd);
    file
}

/// Load `path` and write its arguments after it.
pub fn load(path: &str, argv: &[&str], envp: &[&str]) -> KResult<LoadedElf> {
    let file = read_file(path)?;
    if file.get(..6) != Some(b"\x7fELF\x01\x01")
        || word(&file, 16)? != EM_RISCV << 16 | ET_DYN
        || word(&file, 42)? & 0xffff != 32
    {
        return Err(KError::Corrupt);
    }
    let entry = word(&file, 24)? as usize;
    let table = word(&file, 28)? as usize;
    let count = (word(&file, 42)? >> 16) as usize;
    let header = |i: usize, field: usize| word(&file, table + i * 32 + field * 4).map(|w| w as usize);

    let mut size = 0;
    for i in 0..count {
        if header(i, 0)? == PT_LOAD as usize {
            size = size.max(header(i, 2)?.checked_add(header(i, 5)?).ok_or(KError::Corrupt)?);
        }
    }
    if size == 0 || size > MAX_IMAGE || entry >= size {
        return Err(KError::Corrupt);
    }
    let args = size.next_multiple_of(16);
    let blob = exec_args::blob_len(argv, envp);
    let layout = Layout::from_size_align(args + blob, PAGE).map_err(|_| KError::NoMem)?;
    let base = unsafe { alloc_zeroed(layout) };
    if base.is_null() {
        return Err(KError::NoMem);
    }
    let mut image = Image { base, layout };
    let at = base as usize;

    let mut dynamic = None;
    for i in 0..count {
        let (offset, address, length) = (header(i, 1)?, header(i, 2)?, header(i, 4)?);
        match header(i, 0)? as u32 {
            PT_LOAD => {
                let from = offset.checked_add(length).and_then(|end| file.get(offset..end));
                let to = image.bytes()[..size].get_mut(address..address + length);
                to.ok_or(KError::Corrupt)?.copy_from_slice(from.ok_or(KError::Corrupt)?);
            }
            PT_DYNAMIC => dynamic = Some((address, length)),
            _ => {}
        }
    }
    if let Some((address, length)) = dynamic {
        relocate(&mut image.bytes()[..size], at, address, length)?;
    }
    exec_args::write_blob(&mut image.bytes()[args..], (at + args) as u32, argv, envp);
    // The code was written through the D-cache; the I-cache may hold what was
    // here before.
    unsafe { core::arch::asm!("fence.i") };
    Ok(LoadedElf { image, entry: at + entry, args: at + args })
}

fn relocate(image: &mut [u8], base: usize, dynamic: usize, length: usize) -> KResult<()> {
    let (mut table, mut bytes) = (0, 0);
    for at in (dynamic..dynamic + length).step_by(8) {
        match word(image, at)? {
            DT_RELA => table = word(image, at + 4)? as usize,
            DT_RELASZ => bytes = word(image, at + 4)? as usize,
            0 => break,
            _ => {}
        }
    }
    for at in (table..table + bytes).step_by(12) {
        let (place, info, addend) = (word(image, at)? as usize, word(image, at + 4)?, word(image, at + 8)?);
        if info != R_RISCV_RELATIVE {
            return Err(KError::NotSupported);
        }
        let value = (base as u32).wrapping_add(addend);
        image.get_mut(place..place + 4).ok_or(KError::Corrupt)?.copy_from_slice(&value.to_le_bytes());
    }
    Ok(())
}
