//! Keeps the render thread's name.
//!
//! On some Android devices a library attaches the thread to the Java VM, which renames a thread
//! that has no Java name to `Thread-<n>`. [`keep_name`] restores the name for profilers and
//! `/proc`.

pub(crate) const RENDER_THREAD_NAME: &str = "framebind-render";

/// Linux cuts a longer name.
const MAX_THREAD_NAME_BYTES: usize = 15;

/// A thread name as the kernel stores it, padded with NUL bytes. The last byte is always NUL.
pub(crate) struct KernelName {
    bytes: [u8; MAX_THREAD_NAME_BYTES + 1],
}

impl KernelName {
    /// Cuts `name` at the kernel's limit, on a character boundary, and at its first NUL.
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

    fn text(&self) -> &[u8] {
        until_nul(&self.bytes)
    }

    fn matches(&self, current: &[u8; MAX_THREAD_NAME_BYTES + 1]) -> bool {
        until_nul(current) == self.text()
    }
}

fn until_nul(bytes: &[u8]) -> &[u8] {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    &bytes[..end]
}

/// Restores the calling thread's name on Android. Does nothing elsewhere. Errors are ignored.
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

    /// `linux/prctl.h`.
    const PR_SET_NAME: c_int = 15;
    /// `linux/prctl.h`.
    const PR_GET_NAME: c_int = 16;

    unsafe extern "C" {
        /// `int prctl(int option, ...)`. Both options act on the calling thread and take a pointer
        /// to a name of up to 16 bytes with its NUL.
        fn prctl(option: c_int, ...) -> c_int;
    }

    pub(super) fn keep(name: &KernelName) {
        let mut current = [0u8; MAX_THREAD_NAME_BYTES + 1];
        // SAFETY: `PR_GET_NAME` writes at most 16 bytes, which is the size of `current`.
        let read = unsafe { prctl(PR_GET_NAME, current.as_mut_ptr()) };
        if read != 0 || name.matches(&current) {
            return;
        }
        // SAFETY: `PR_SET_NAME` reads a NUL-terminated string, and the last byte of `name.bytes` is
        // always 0.
        let _ = unsafe { prctl(PR_SET_NAME, name.bytes.as_ptr()) };
    }
}

#[cfg(test)]
mod tests;
