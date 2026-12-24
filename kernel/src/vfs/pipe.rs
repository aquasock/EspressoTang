
use super::inode::{DirEntry, Inode, InodeKind};
use crate::arch::sync::Mutex;
use crate::prelude::*;
use portable_atomic::{AtomicUsize, Ordering};

pub struct Pipe {
    buffer: Mutex<Vec<u8>>,
    capacity: usize,
    readers_blocked: Mutex<Vec<crate::scheduler::task::Tid>>,
    writers_blocked: Mutex<Vec<crate::scheduler::task::Tid>>,
    pub reader_count: AtomicUsize,
    pub writer_count: AtomicUsize,
}

impl Pipe {
    pub fn new(capacity: usize) -> Arc<Self> {
        Arc::new(Self {
            buffer: Mutex::new(Vec::new()),
            capacity,
            readers_blocked: Mutex::new(Vec::new()),
            writers_blocked: Mutex::new(Vec::new()),
            reader_count: AtomicUsize::new(1),
            writer_count: AtomicUsize::new(1),
        })
    }
}

pub struct PipeReadInode {
    pipe: Arc<Pipe>,
}

impl PipeReadInode {
    pub fn new(pipe: Arc<Pipe>) -> Self {
        Self { pipe }
    }
}

impl Inode for PipeReadInode {
    fn kind(&self) -> InodeKind {
        InodeKind::File
    }

    fn size(&self) -> u64 {
        self.pipe.buffer.lock().len() as u64
    }

    fn read_at(&self, _off: u64, buf: &mut [u8]) -> KResult<usize> {
        if buf.is_empty() {
            return Ok(0);
        }

        loop {
            let mut guard = self.pipe.buffer.lock();
            if !guard.is_empty() {
                let n = core::cmp::min(buf.len(), guard.len());
                for (i, b) in guard.drain(0..n).enumerate() {
                    buf[i] = b;
                }

                let mut writers = self.pipe.writers_blocked.lock();
                for &tid in writers.iter() {
                    crate::scheduler::unblock_task(tid);
                }
                writers.clear();

                return Ok(n);
            }

            if self.pipe.writer_count.load(Ordering::SeqCst) == 0 {
                return Ok(0);
            }

            // Enqueue and go Blocked while buffer.lock is still held. A waker has
            // to hold that same lock to reach its unblock loop, so it can never
            // observe this tid on the list without also observing it Blocked.
            // That matters because unblock_task no-ops on a Ready task and the
            // waker clears the list right after: a wakeup landing in that window
            // would be lost forever, with data sitting in the pipe. Only yield
            // once the lock is released.
            if crate::scheduler::process::caller_has_signal() {
                return Err(KError::Interrupted);
            }
            let tid = crate::scheduler::current();
            self.pipe.readers_blocked.lock().push(tid);
            crate::scheduler::block_current_noswitch();

            drop(guard);
            crate::scheduler::yield_now();
        }
    }

    fn write_at(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::PermissionDenied)
    }

    fn readdir(&self, _index: usize) -> KResult<Option<DirEntry>> {
        Err(KError::NotADirectory)
    }

    fn lookup(&self, _name: &str) -> KResult<Arc<dyn Inode>> {
        Err(KError::NotADirectory)
    }

    fn create(&self, _name: &str, _kind: InodeKind) -> KResult<Arc<dyn Inode>> {
        Err(KError::PermissionDenied)
    }

    fn unlink(&self, _name: &str) -> KResult<()> {
        Err(KError::PermissionDenied)
    }
}

impl Drop for PipeReadInode {
    fn drop(&mut self) {
        if self.pipe.reader_count.fetch_sub(1, Ordering::SeqCst) == 1 {
            let mut writers = self.pipe.writers_blocked.lock();
            for &tid in writers.iter() {
                crate::scheduler::unblock_task(tid);
            }
            writers.clear();
        }
    }
}

pub struct PipeWriteInode {
    pipe: Arc<Pipe>,
}

impl PipeWriteInode {
    pub fn new(pipe: Arc<Pipe>) -> Self {
        Self { pipe }
    }
}

impl Inode for PipeWriteInode {
    fn kind(&self) -> InodeKind {
        InodeKind::File
    }

    fn size(&self) -> u64 {
        self.pipe.buffer.lock().len() as u64
    }

    fn read_at(&self, _off: u64, _buf: &mut [u8]) -> KResult<usize> {
        Err(KError::PermissionDenied)
    }

    /// Takes all of `buf`, as a blocking pipe should: most writers do not look
    /// for a short count. Only a signal or the readers' end cuts it short.
    fn write_at(&self, _off: u64, buf: &[u8]) -> KResult<usize> {
        let mut done = 0;
        while done < buf.len() {
            if self.pipe.reader_count.load(Ordering::SeqCst) == 0 {
                return Err(KError::BrokenPipe);
            }

            let mut guard = self.pipe.buffer.lock();
            let n = (self.pipe.capacity - guard.len()).min(buf.len() - done);
            if n > 0 {
                guard.extend_from_slice(&buf[done..done + n]);
                done += n;
                self.pipe.readers_blocked.lock().drain(..).for_each(crate::scheduler::unblock_task);
                continue;
            }

            // Same enqueue-then-block atomicity as PipeReadInode::read_at.
            if crate::scheduler::process::caller_has_signal() {
                return if done > 0 { Ok(done) } else { Err(KError::Interrupted) };
            }
            self.pipe.writers_blocked.lock().push(crate::scheduler::current());
            crate::scheduler::block_current_noswitch();
            drop(guard);
            crate::scheduler::yield_now();
        }
        Ok(done)
    }

    fn readdir(&self, _index: usize) -> KResult<Option<DirEntry>> {
        Err(KError::NotADirectory)
    }

    fn lookup(&self, _name: &str) -> KResult<Arc<dyn Inode>> {
        Err(KError::NotADirectory)
    }

    fn create(&self, _name: &str, _kind: InodeKind) -> KResult<Arc<dyn Inode>> {
        Err(KError::PermissionDenied)
    }

    fn unlink(&self, _name: &str) -> KResult<()> {
        Err(KError::PermissionDenied)
    }
}

impl Drop for PipeWriteInode {
    fn drop(&mut self) {
        if self.pipe.writer_count.fetch_sub(1, Ordering::SeqCst) == 1 {
            let mut readers = self.pipe.readers_blocked.lock();
            for &tid in readers.iter() {
                crate::scheduler::unblock_task(tid);
            }
            readers.clear();
        }
    }
}

pub fn create_pipe(capacity: usize) -> (Arc<dyn Inode>, Arc<dyn Inode>) {
    let pipe = Pipe::new(capacity);
    let read_inode = unsize!(Arc::new(PipeReadInode::new(pipe.clone())) => dyn Inode);
    let write_inode = unsize!(Arc::new(PipeWriteInode::new(pipe)) => dyn Inode);
    (read_inode, write_inode)
}
