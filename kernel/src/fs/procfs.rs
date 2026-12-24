//! /proc: one flat directory of files made when they are read.

use crate::prelude::*;
use crate::vfs::{DirEntry, FileSystem, FsStat, Inode, InodeKind};
use crate::{arch, heap, scheduler, vfs};

type Render = fn() -> String;

const FILES: &[(&str, Render)] = &[
    ("cpuinfo", || {
        alloc::format!("processor\t: 0\nmodel\t\t: Andes A25 (AE350), GW5AST-138\nisa\t\t: rv32imc\nclock\t\t: {} MHz\nmisa\t\t: {:08x}\n",
            clock_mhz(), arch::csr_read!("misa"))
    }),
    ("meminfo", || {
        let (used, total) = heap::usage();
        alloc::format!("MemTotal: {:>10} kB\nMemFree:  {:>10} kB\nMemUsed:  {:>10} kB\n",
            total >> 10, (total - used) >> 10, used >> 10)
    }),
    ("mounts", || {
        vfs::mount::list_mounts().iter().map(|(path, kind, ro)| {
            alloc::format!("{kind} {path} {kind} {} 0 0\n", if *ro { "ro" } else { "rw" })
        }).collect()
    }),
    ("stat", || {
        alloc::format!("ticks {}\nidle_ticks {}\nswitches {}\n",
            arch::timer::ticks(), scheduler::idle_ticks(), scheduler::switches())
    }),
    ("tasks", scheduler::stacks_report),
    ("uptime", || {
        let ms = arch::timer::uptime_ms();
        alloc::format!("{}.{:02}\n", ms / 1000, ms % 1000 / 10)
    }),
    ("version", || alloc::format!("EspressoTang {} riscv32\n", env!("CARGO_PKG_VERSION"))),
];

/// The CPU's clock, counted against the machine timer for a millisecond.
fn clock_mhz() -> u32 {
    let (start, cycles) = (arch::mtime(), arch::csr_read!("mcycle"));
    while arch::mtime() - start < arch::MTIME_HZ / 1000 {}
    let passed = arch::csr_read!("mcycle").wrapping_sub(cycles);
    (passed as u32 + 500) / 1000
}

pub struct ProcFs;

impl FileSystem for ProcFs {
    fn name(&self) -> &str {
        "proc"
    }
    fn root(&self) -> Arc<dyn Inode> {
        unsize!(Arc::new(Root) => dyn Inode)
    }
    fn sync(&self) -> KResult<()> {
        Ok(())
    }
    fn stat(&self) -> FsStat {
        FsStat::default()
    }
}

struct Root;

impl Inode for Root {
    fn kind(&self) -> InodeKind {
        InodeKind::Dir
    }
    fn size(&self) -> u64 {
        0
    }
    fn read_at(&self, _off: u64, _buf: &mut [u8]) -> KResult<usize> {
        Err(KError::IsADirectory)
    }
    fn write_at(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::IsADirectory)
    }
    fn lookup(&self, name: &str) -> KResult<Arc<dyn Inode>> {
        let (_, render) = FILES.iter().find(|(n, _)| *n == name).ok_or(KError::NotFound)?;
        Ok(unsize!(Arc::new(File(*render)) => dyn Inode))
    }
    fn readdir(&self, index: usize) -> KResult<Option<DirEntry>> {
        Ok(FILES.get(index).map(|(name, _)| DirEntry {
            name: String::from(*name),
            kind: InodeKind::File,
            ino: index as u64 + 1,
            meta: None,
        }))
    }
}

struct File(Render);

impl Inode for File {
    fn kind(&self) -> InodeKind {
        InodeKind::File
    }
    fn size(&self) -> u64 {
        0
    }
    fn read_at(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        let text = (self.0)();
        let rest = text.as_bytes().get(off as usize..).unwrap_or(&[]);
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        Ok(n)
    }
    fn write_at(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::PermissionDenied)
    }
}
