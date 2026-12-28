//! Ownership of objects from C libraries.

use std::ptr::NonNull;

/// A C library's object, released on drop.
pub(crate) struct Owned<T> {
    object: NonNull<T>,
    release: unsafe extern "C" fn(*mut T),
}

impl<T> Owned<T> {
    /// `None` if `object` is null.
    ///
    /// # Safety `object` is null or a live object whose ownership (or one reference) the caller
    /// hands over. `release` is the library's function that gives it back.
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
        // SAFETY: `new` requires a live object that is ours to release with `release`, and this is
        // its only release.
        unsafe { (self.release)(self.object.as_ptr()) };
    }
}
