//! What most of the kernel uses.

pub use alloc::boxed::Box;
pub use alloc::string::String;
pub use alloc::vec::Vec;

/// EspressoOS's kernel errors; those not used yet come with their users.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KError {
    NoMem,
    InvalidArgument,
    NotSupported,
}

pub type KResult<T> = Result<T, KError>;

pub mod layout {
    pub const DEFAULT_STACK_SIZE: usize = 32 * 1024;
}
