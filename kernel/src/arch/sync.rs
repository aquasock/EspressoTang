//! The kernel's lock. On one hart, holding it is masking interrupts.

use core::cell::UnsafeCell;
use core::marker::PhantomData;
use core::ops::{Deref, DerefMut};
use core::panic::Location;

use super::interrupts;

/// EspressoWatch's `Mutex` for one hart: a second `lock` by the holder is the
/// only way to wait for ever, and it panics naming both places.
pub struct Mutex<T: ?Sized> {
    holder: UnsafeCell<Option<&'static Location<'static>>>,
    data: UnsafeCell<T>,
}

unsafe impl<T: ?Sized + Send> Send for Mutex<T> {}
unsafe impl<T: ?Sized + Send> Sync for Mutex<T> {}

impl<T> Mutex<T> {
    pub const fn new(value: T) -> Self {
        Self { holder: UnsafeCell::new(None), data: UnsafeCell::new(value) }
    }
}

impl<T: ?Sized> Mutex<T> {
    #[track_caller]
    pub fn lock(&self) -> MutexGuard<'_, T> {
        let irq_state = interrupts::disable();
        let holder = unsafe { &mut *self.holder.get() };
        let here = Location::caller();
        if let Some(first) = *holder {
            panic!("Mutex taken at {here} while held from {first}");
        }
        *holder = Some(here);
        MutexGuard { mutex: self, irq_state, _not_send: PhantomData }
    }

    /// Look without taking the lock, for a report that ends the kernel.
    pub unsafe fn peek(&self) -> &T {
        &*self.data.get()
    }
}

pub struct MutexGuard<'a, T: ?Sized> {
    mutex: &'a Mutex<T>,
    irq_state: u32,
    _not_send: PhantomData<*const ()>,
}

impl<T: ?Sized> Deref for MutexGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        unsafe { &*self.mutex.data.get() }
    }
}

impl<T: ?Sized> DerefMut for MutexGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        unsafe { &mut *self.mutex.data.get() }
    }
}

impl<T: ?Sized> Drop for MutexGuard<'_, T> {
    fn drop(&mut self) {
        unsafe { *self.mutex.holder.get() = None };
        interrupts::restore(self.irq_state);
    }
}
