//! An object of a C library that this process owns ([`Owned`]).

use std::ptr::NonNull;

/// A C library's object, released once, on drop.
pub(crate) struct Owned<T> {
    object: NonNull<T>,
    release: unsafe extern "C" fn(*mut T),
}

impl<T> Owned<T> {
    /// `object`, unless it is null.
    ///
    /// # Safety
    /// `object` is null, or a live object that the caller owns, or holds a reference of, and hands
    /// over, and `release` is its library's function that gives it back.
    pub(crate) unsafe fn new(
        object: *mut T,
        release: unsafe extern "C" fn(*mut T),
    ) -> Option<Owned<T>> {
        NonNull::new(object).map(|object| Owned { object, release })
    }

    pub(crate) fn as_ptr(&self) -> *mut T {
        self.object.as_ptr()
    }
}

impl<T> Drop for Owned<T> {
    fn drop(&mut self) {
        // SAFETY: `object` is live and ours to give back, and `release` does that (`new`'s duty);
        // it is not used after this, its one drop.
        unsafe { (self.release)(self.object.as_ptr()) };
    }
}
