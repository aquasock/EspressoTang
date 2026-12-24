//! Memory a program asks for with the `Heap` call, freed when it is reaped.
//! Ported from EspressoWatch's mm/user_heap.rs.

use alloc::alloc::{alloc_zeroed, dealloc, Layout};

use crate::arch::sync::Mutex;
use crate::prelude::*;

const HEAP_ALIGN: usize = 16;
const MAX_REQUEST: usize = 512 << 20;

struct Chunk {
    pid: u32,
    ptr: usize,
    size: usize,
}

static CHUNKS: Mutex<Vec<Chunk>> = Mutex::new(Vec::new());

pub fn alloc_for(pid: u32, size: usize) -> KResult<usize> {
    if size == 0 || size > MAX_REQUEST {
        return Err(KError::InvalidArgument);
    }
    let layout = Layout::from_size_align(size, HEAP_ALIGN).map_err(|_| KError::InvalidArgument)?;
    let ptr = unsafe { alloc_zeroed(layout) } as usize;
    if ptr == 0 {
        return Err(KError::NoMem);
    }
    CHUNKS.lock().push(Chunk { pid, ptr, size });
    Ok(ptr)
}

/// The end of the program's chunk that holds `ptr`.
pub fn end_of(pid: u32, ptr: usize) -> Option<usize> {
    let chunks = CHUNKS.lock();
    let c = chunks.iter().find(|c| c.pid == pid && (c.ptr..c.ptr + c.size).contains(&ptr))?;
    Some(c.ptr + c.size)
}

pub fn free_all(pid: u32) {
    CHUNKS.lock().retain(|c| {
        if c.pid == pid {
            let layout = Layout::from_size_align(c.size, HEAP_ALIGN).unwrap();
            unsafe { dealloc(c.ptr as *mut u8, layout) };
        }
        c.pid != pid
    });
}
