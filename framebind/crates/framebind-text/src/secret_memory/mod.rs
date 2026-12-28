//! Locks the pages of secret [`EditBuffer`](crate::EditBuffer)s in RAM, so that a password is not
//! written to swap.
//!
//! This crate forbids `unsafe` code and cannot call `mlock`. A host that can lock pages installs a
//! [`PageLock`] before any buffer exists.
//!
//! The lock covers the buffer's own `String` and is taken before the secret is written into it. A
//! buffer that grows locks its new allocation first, then wipes, unlocks and frees the old one.
//! Copies made by other types (a keyboard's text, the clipboard, a layout) and an app's own buffers
//! are not covered.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use zeroize::Zeroize;

#[cfg(test)]
pub(crate) mod seam;

/// Keeps pages in RAM, out of swap. Installed once with [`install_page_lock`].
///
/// An address can carry a tag in its top byte (arm64 heap pointers and MTE do that). The host
/// strips it before it works out the pages.
///
/// Both methods can be called from several threads at once. They must not panic.
pub trait PageLock: Send + Sync {
    /// Locks the pages under `start..start + len`. Returns false when it cannot, and then no page
    /// of this call stays locked. Buffers can share a page and `mlock` does not nest, so the host
    /// counts the locks of each page.
    fn lock(&self, start: usize, len: usize) -> bool;
    /// Undoes one successful [`Self::lock`] of exactly this range.
    fn unlock(&self, start: usize, len: usize);
}

/// Whether secret buffers are kept in RAM. See [`locked_memory`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LockedMemory {
    /// No page lock is installed.
    NotAvailable,
    /// Every live secret buffer made since the install is locked. Buffers made earlier are not
    /// counted.
    Locked,
    /// At least one live secret buffer could not be locked. It works, but its pages can be written
    /// to swap.
    Partial,
}

/// The installed lock, and how many live blocks it refused.
struct Port {
    lock: &'static dyn PageLock,
    refused: AtomicUsize,
}

static PORT: OnceLock<Port> = OnceLock::new();

#[cfg(not(test))]
fn port() -> Option<&'static Port> {
    PORT.get()
}

// Each test thread has its own port. `tests/page_lock_port.rs` tests the real one.
#[cfg(test)]
fn port() -> Option<&'static Port> {
    seam::port_of_this_thread()
}

/// Installs the process's page lock. Returns false when there is one already, which then stays. A
/// buffer made before the call is not locked.
pub fn install_page_lock(lock: &'static dyn PageLock) -> bool {
    PORT.set(Port::new(lock)).is_ok()
}

impl Port {
    fn new(lock: &'static dyn PageLock) -> Port {
        Port {
            lock,
            refused: AtomicUsize::new(0),
        }
    }
}

/// Whether secret buffers are kept in RAM right now. A buffer made before the page lock was
/// installed is not counted, and with no secret buffer the answer is [`LockedMemory::Locked`].
pub fn locked_memory() -> LockedMemory {
    match port() {
        None => LockedMemory::NotAvailable,
        Some(port) if port.refused.load(Ordering::Relaxed) == 0 => LockedMemory::Locked,
        Some(_) => LockedMemory::Partial,
    }
}

#[derive(Clone, Copy, Default)]
enum Held {
    /// No port, or an allocation with no capacity.
    #[default]
    Nothing,
    Locked {
        start: usize,
        len: usize,
    },
    /// Counted in [`Port::refused`] until this block is released.
    Refused,
}

/// The lock on the allocation of one secret `String`. Dropping it unlocks the pages, so call
/// [`Self::wipe`] first.
#[derive(Default)]
pub(crate) struct SecretBlock {
    held: Held,
}

impl SecretBlock {
    /// Call this on an empty `String`: the pointer stays put while text is pushed within the
    /// capacity, so no secret byte is ever in an unlocked page.
    pub(crate) fn lock_if_secret(secret: bool, text: &String) -> SecretBlock {
        if secret {
            SecretBlock::lock(text)
        } else {
            SecretBlock::default()
        }
    }

    /// Locks all of `text`'s capacity. Does nothing without a port or without capacity.
    pub(crate) fn lock(text: &String) -> SecretBlock {
        #[cfg(test)]
        seam::note_lock_target(text.len());
        let (start, len) = (text.as_ptr() as usize, text.capacity());
        if len == 0 {
            return SecretBlock::default();
        }
        let Some(port) = port() else {
            return SecretBlock::default();
        };
        if port.lock.lock(start, len) {
            return SecretBlock {
                held: Held::Locked { start, len },
            };
        }
        port.refused.fetch_add(1, Ordering::Relaxed);
        SecretBlock {
            held: Held::Refused,
        }
    }

    /// Wipes `text`, then unlocks it. An unlocked page may be written to swap at once.
    pub(crate) fn wipe(self, text: &mut String) {
        wipe_text(text);
        drop(self);
    }

    fn release(&mut self) {
        match std::mem::take(&mut self.held) {
            Held::Nothing => {}
            Held::Locked { start, len } => {
                if let Some(port) = port() {
                    port.lock.unlock(start, len);
                }
            }
            Held::Refused => {
                if let Some(port) = port() {
                    port.refused.fetch_sub(1, Ordering::Relaxed);
                }
            }
        }
    }
}

impl Drop for SecretBlock {
    fn drop(&mut self) {
        self.release();
    }
}

/// Zeroes the text and its spare capacity.
pub(crate) fn wipe_text(text: &mut String) {
    if text.capacity() == 0 {
        return;
    }
    #[cfg(test)]
    seam::record(seam::Event::Wipe {
        start: text.as_ptr() as usize,
        len: text.capacity(),
    });
    text.zeroize();
}

#[cfg(test)]
mod tests;
