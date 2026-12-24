//! The kernel heap: all the DDR3 between the kernel and the frame buffers.

use core::alloc::{GlobalAlloc, Layout};
use core::ptr::{self, NonNull};

use linked_list_allocator::Heap;

use crate::arch::sync::IrqLock;

struct KernelHeap(IrqLock<Heap>);

#[global_allocator]
static HEAP: KernelHeap = KernelHeap(IrqLock::new(Heap::empty()));

unsafe impl GlobalAlloc for KernelHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        self.0.with(|h| h.allocate_first_fit(layout).map_or(ptr::null_mut(), NonNull::as_ptr))
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        self.0.with(|h| h.deallocate(NonNull::new_unchecked(block), layout))
    }
}

extern "C" {
    static mut _end: u8;
    static __heap_end: u8;
}

/// Call once, before the first allocation.
pub fn init() {
    unsafe {
        let start = &raw mut _end;
        let size = &raw const __heap_end as usize - start as usize;
        HEAP.0.with(|h| h.init(start, size));
    }
}

/// (used, total) in bytes.
pub fn usage() -> (usize, usize) {
    HEAP.0.with(|h| (h.used(), h.size()))
}
