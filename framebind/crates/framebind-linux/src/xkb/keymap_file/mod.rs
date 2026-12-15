//! The compositor's keymap, from the file descriptor and the size of `wl_keyboard.keymap`,
//! mapped read-only for the time libxkbcommon reads it.
//!
//! `mmap` and `munmap` are declared here, as `framebind_host::mapped_file` declares them for the
//! font files: that mapping takes a path and checks its folder, and this file has none.

use std::ffi::{c_char, c_int, c_void};
use std::fs::File;
use std::os::fd::{AsRawFd, OwnedFd};
use std::ptr::{self, NonNull};

/// The largest keymap read. One of four layouts is under 100 KiB.
pub(crate) const MAX_KEYMAP_BYTES: u32 = 1 << 20;

// `off_t` is `i64` and `size_t` is `usize` on the 64-bit Linux and macOS this builds for.
const _: () = assert!(cfg!(target_pointer_width = "64"));

/// `PROT_READ`: 0x1 in Linux's `asm-generic/mman-common.h` and Apple's `<sys/mman.h>`.
const PROT_READ: c_int = 0x1;
/// `MAP_PRIVATE`: 0x02 in Linux's `linux/mman.h` and Apple's `<sys/mman.h>`. The protocol asks for
/// it from version 7 of the keyboard on.
const MAP_PRIVATE: c_int = 0x2;
/// `MAP_FAILED`: `((void *) -1)` in both.
const MAP_FAILED: *mut c_void = ptr::without_provenance_mut(usize::MAX);

unsafe extern "C" {
    /// `void *mmap(void *addr, size_t len, int prot, int flags, int fd, off_t offset)`.
    fn mmap(
        addr: *mut c_void,
        len: usize,
        prot: c_int,
        flags: c_int,
        fd: c_int,
        offset: i64,
    ) -> *mut c_void;
    /// `int munmap(void *addr, size_t len)`.
    fn munmap(addr: *mut c_void, len: usize) -> c_int;
}

/// A keymap's text, mapped until it drops.
///
/// Only its address is given out, never a slice: the compositor holds the same file and could
/// write to it, and Rust may not have a shared reference to bytes that change. A compositor that
/// cuts the file short while it is read ends the process with `SIGBUS`; one that does so can
/// close the window just as well.
pub(crate) struct MappedKeymap {
    start: NonNull<c_void>,
    len: usize,
}

impl MappedKeymap {
    /// The first `size` bytes of `file`, or `None` when `size` is 0 or past
    /// [`MAX_KEYMAP_BYTES`], the file is shorter, or it cannot be mapped. The descriptor is
    /// closed either way.
    pub(crate) fn open(file: OwnedFd, size: u32) -> Option<MappedKeymap> {
        let file = File::from(file);
        let real = file.metadata().ok()?.len();
        if size == 0 || size > MAX_KEYMAP_BYTES || u64::from(size) > real {
            return None;
        }
        let len = usize::try_from(size).ok()?;
        // SAFETY: with a null address hint and no `MAP_FIXED` the kernel picks an unused range,
        // so no memory of this process is touched; `file` is open for the whole call, and `len`
        // is above zero and at most the file's size, checked above. The result is checked before
        // any use.
        let start = unsafe {
            mmap(
                ptr::null_mut(),
                len,
                PROT_READ,
                MAP_PRIVATE,
                file.as_raw_fd(),
                0,
            )
        };
        if start == MAP_FAILED {
            return None;
        }
        #[cfg(test)]
        MAPPED.set(MAPPED.get() + 1);
        // The kernel gives address 0 only to who asks for it.
        NonNull::new(start).map(|start| MappedKeymap { start, len })
    }

    /// Where the text starts: [`MappedKeymap::len`] readable bytes, until this drops.
    pub(crate) fn start(&self) -> *const c_char {
        self.start.as_ptr().cast_const().cast()
    }

    /// The text's length in bytes, above 0.
    pub(crate) fn len(&self) -> usize {
        self.len
    }
}

impl Drop for MappedKeymap {
    fn drop(&mut self) {
        // SAFETY: `start` and `len` are exactly the range `open` mapped, unmapped here once. A
        // pointer from `start` is not used after this (its doc).
        let unmapped = unsafe { munmap(self.start.as_ptr(), self.len) };
        debug_assert_eq!(unmapped, 0, "a range mmap gave");
        #[cfg(test)]
        MAPPED.set(MAPPED.get() - 1);
    }
}

#[cfg(test)]
thread_local! {
    /// How many keymaps are mapped on this thread.
    static MAPPED: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests;
