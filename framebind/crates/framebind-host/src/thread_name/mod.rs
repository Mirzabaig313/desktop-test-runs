//! The render thread's name, and putting it back when the platform changes it.
//!
//! The thread names itself when it starts (`std::thread::Builder::name`). On some Android
//! devices a platform library or the GPU driver attaches the thread to the Java VM on its first
//! call into the platform, and the VM renames an attached thread that gave it no name to
//! `Thread-<n>`. [`keep_name`] reads the thread's name and sets it again when it differs, so
//! profiles and `/proc` keep showing the framework's name.

/// The render thread's name, for the thread builder and for [`KernelName::of`].
pub(crate) const RENDER_THREAD_NAME: &str = "framebind-render";

/// The most bytes of a thread's name that Linux keeps; it cuts a longer name to this length.
const MAX_THREAD_NAME_BYTES: usize = 15;

/// A thread name as the kernel stores it: at most [`MAX_THREAD_NAME_BYTES`] bytes of UTF-8, then
/// NUL bytes to the end of the buffer. The terminating NUL is part of the buffer, so it is
/// always a valid C string.
pub(crate) struct KernelName {
    bytes: [u8; MAX_THREAD_NAME_BYTES + 1],
}

impl KernelName {
    /// `name` cut to the kernel's length at a character boundary, and at its first NUL byte
    /// (a C string ends there).
    pub(crate) fn of(name: &str) -> KernelName {
        let mut bytes = [0u8; MAX_THREAD_NAME_BYTES + 1];
        let mut len = 0;
        for ch in name.chars() {
            let width = ch.len_utf8();
            if ch == '\0' || len + width > MAX_THREAD_NAME_BYTES {
                break;
            }
            ch.encode_utf8(&mut bytes[len..len + width]);
            len += width;
        }
        KernelName { bytes }
    }

    /// The name's bytes, without the NUL that ends them.
    fn text(&self) -> &[u8] {
        until_nul(&self.bytes)
    }

    /// Whether `current`, a buffer the kernel filled with a thread's name, holds this name.
    fn matches(&self, current: &[u8; MAX_THREAD_NAME_BYTES + 1]) -> bool {
        until_nul(current) == self.text()
    }
}

fn until_nul(bytes: &[u8]) -> &[u8] {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    &bytes[..end]
}

/// Sets the calling thread's name to `name` when the thread has another one. Android only; a
/// no-op elsewhere. The name is for diagnostics, so a failed read or write is ignored.
pub(crate) fn keep_name(name: &KernelName) {
    #[cfg(target_os = "android")]
    platform::keep(name);
    #[cfg(not(target_os = "android"))]
    let _ = name;
}

#[cfg(target_os = "android")]
mod platform {
    use std::ffi::c_int;

    use super::{KernelName, MAX_THREAD_NAME_BYTES};

    /// `PR_SET_NAME` in Linux's `linux/prctl.h`, the same on every architecture.
    const PR_SET_NAME: c_int = 15;
    /// `PR_GET_NAME` in Linux's `linux/prctl.h`, the same on every architecture.
    const PR_GET_NAME: c_int = 16;

    unsafe extern "C" {
        /// `int prctl(int option, ...)`. For `PR_SET_NAME` the second argument is a
        /// NUL-terminated name of at most 15 bytes (the kernel cuts a longer one); for
        /// `PR_GET_NAME` it is a buffer of at least 16 bytes that receives the name and its NUL.
        /// Both act on the calling thread.
        fn prctl(option: c_int, ...) -> c_int;
    }

    /// Reads the calling thread's name, and sets it to `name` when it differs.
    pub(super) fn keep(name: &KernelName) {
        let mut current = [0u8; MAX_THREAD_NAME_BYTES + 1];
        // SAFETY: `PR_GET_NAME` writes at most 16 bytes, the NUL included, into the buffer it is
        // given, and `current` holds `MAX_THREAD_NAME_BYTES + 1` (16); it names the calling
        // thread, so no other thread's name is touched.
        let read = unsafe { prctl(PR_GET_NAME, current.as_mut_ptr()) };
        if read != 0 || name.matches(&current) {
            return;
        }
        // SAFETY: `name.bytes` is NUL-terminated by construction (`KernelName::of` leaves its last
        // byte 0) and holds at most 15 bytes before the NUL, the longest the kernel keeps;
        // `PR_SET_NAME` renames the calling thread only and reads the buffer during the call.
        // A failure leaves the old name, which only profiles and `/proc` show, so the result is
        // not checked.
        let _ = unsafe { prctl(PR_SET_NAME, name.bytes.as_ptr()) };
    }
}

#[cfg(test)]
mod tests;
