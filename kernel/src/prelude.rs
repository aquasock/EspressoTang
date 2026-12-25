//! What most of the kernel uses.

pub use alloc::boxed::Box;
pub use alloc::string::String;
pub use alloc::vec::Vec;
/// alloc's own needs a compare-and-swap, which the target does not have.
pub use portable_atomic_util::Arc;

/// `unsize!(arc => dyn Trait)`: what `arc as Arc<dyn Trait>` does for alloc's
/// Arc, a coercion only the standard library may define.
macro_rules! unsize {
    ($arc:expr => $trait:ty) => {{
        let raw = $crate::prelude::Arc::into_raw($arc);
        let raw: *const $trait = raw;
        // From `into_raw` of the same allocation, with its metadata added.
        unsafe { $crate::prelude::Arc::from_raw(raw) }
    }};
}

/// EspressoOS's kernel errors.
#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KError {
    NoMem,

    NotFound,

    AlreadyExists,

    NotADirectory,

    IsADirectory,

    InvalidArgument,

    PermissionDenied,

    NotSupported,

    WouldBlock,

    Busy,

    IoError,
    BrokenPipe,

    BadFd,

    NameTooLong,

    /// A directory that still holds entries cannot be removed. Distinct from Busy
    /// because the caller's remedy differs: empty it, rather than close something.
    NotEmpty,

    NoSpace,

    Corrupt,

    Timeout,

    Fault,

    TableFull,

    Interrupted,

    ReadOnly,

    /// Not connected, or without an address.
    NoNetwork,

    /// Nothing takes connections there.
    Refused,
}

impl KError {
    pub const fn as_errno(self) -> isize {
        match self {
            KError::NotFound => -2,
            KError::Interrupted => -4,
            KError::IoError => -5,
            KError::BrokenPipe => -32,
            KError::BadFd => -9,
            KError::NoMem => -12,
            KError::PermissionDenied => -13,
            KError::Fault => -14,
            KError::Busy => -16,
            KError::AlreadyExists => -17,
            KError::NotADirectory => -20,
            KError::IsADirectory => -21,
            KError::InvalidArgument => -22,
            KError::TableFull => -23,
            KError::NoSpace => -28,
            KError::ReadOnly => -30,
            KError::NameTooLong => -36,
            KError::NotEmpty => -39,
            KError::WouldBlock => -11,
            KError::Timeout => -110,
            KError::NoNetwork => -100,
            KError::Refused => -111,
            KError::NotSupported => -95,
            KError::Corrupt => -84,
        }
    }
}

pub type KResult<T> = Result<T, KError>;

pub mod layout {
    /// Holds a program's stack and, below it, its system calls'.
    pub const DEFAULT_STACK_SIZE: usize = 64 * 1024;
}
