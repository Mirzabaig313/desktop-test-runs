//! Locked pages for secret buffers: a secret [`EditBuffer`](crate::EditBuffer) asks a host port
//! to keep the pages that hold its bytes in RAM, so a phone that swaps memory to flash never
//! writes a password there.
//!
//! This crate forbids `unsafe` code and names no platform, so it cannot call `mlock` itself. A
//! host that can lock pages installs a [`PageLock`] once, before any buffer exists
//! ([`install_page_lock`]); a host that cannot installs none, and every buffer works as it
//! did. Addresses cross the port as numbers. The allocator puts a buffer's bytes wherever it
//! likes, so the port locks the pages under the address range, and several buffers can share a
//! page: counting those locks is the host's job.
//!
//! What a lock covers: the `String` allocation of a secret buffer, taken before the secret is
//! written into it. A buffer grows into a new allocation, which is locked first, and the old
//! one is wiped, then unlocked, then freed. What it does not cover: a copy another type makes
//! (a keyboard's text, a clip, a layout), which has its own wipe, and an app's own buffers,
//! which this crate gives no way to lock.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use zeroize::Zeroize;

#[cfg(test)]
pub(crate) mod seam;

/// Keeps pages in RAM, out of swap, for a host that can. Installed once with
/// [`install_page_lock`].
///
/// An address can carry a tag in its top byte (arm64 heap pointers do, and MTE puts a random
/// one in bits 56 to 59): this crate passes the pointer as it is, so the host strips the tag
/// before it works out which pages the range touches.
///
/// Both methods run on whatever thread a secret buffer is edited or dropped on, and may be
/// called from several threads at once. They must not panic, and they log nothing per call.
pub trait PageLock: Send + Sync {
    /// Locks the pages under `start..start + len`; false when it cannot, in which case no page
    /// of this call stays locked. The same page can be locked by several calls at once, so a
    /// host counts them (`mlock` itself does not nest).
    fn lock(&self, start: usize, len: usize) -> bool;
    /// Undoes one successful [`Self::lock`] of exactly this range.
    fn unlock(&self, start: usize, len: usize);
}

/// Whether secret buffers are kept in RAM, as [`locked_memory`] reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LockedMemory {
    /// No page lock is installed, so no secret buffer is locked.
    NotAvailable,
    /// A page lock is installed and every secret buffer made since the install is locked. A
    /// buffer made before the install made no call and is not counted.
    Locked,
    /// A page lock is installed and refused at least one live secret buffer made since the
    /// install, which works unlocked: its pages can be written to swap.
    Partial,
}

/// The installed lock, and how many live blocks it refused.
struct Port {
    lock: &'static dyn PageLock,
    refused: AtomicUsize,
}

/// The process's page lock. Tests never read it (see [`seam`]); each test thread has its own.
static PORT: OnceLock<Port> = OnceLock::new();

#[cfg(not(test))]
fn port() -> Option<&'static Port> {
    PORT.get()
}

// Under test the thread's own port replaces the process's wholesale, so tests on parallel
// threads stay apart; `tests/page_lock_port.rs` runs the shipped `PORT.get()` path.
#[cfg(test)]
fn port() -> Option<&'static Port> {
    seam::port_of_this_thread()
}

/// Installs the process's page lock; false when one is installed already, and then the first
/// stays. A buffer made before the call is not locked.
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

/// Whether secret buffers are kept in RAM right now: [`LockedMemory::NotAvailable`] with no
/// page lock installed, [`LockedMemory::Partial`] while the lock of a live secret buffer made
/// since the install was refused, otherwise [`LockedMemory::Locked`] (also when no secret buffer
/// exists). A buffer made before the install makes no call and changes nothing here.
pub fn locked_memory() -> LockedMemory {
    match port() {
        None => LockedMemory::NotAvailable,
        Some(port) if port.refused.load(Ordering::Relaxed) == 0 => LockedMemory::Locked,
        Some(_) => LockedMemory::Partial,
    }
}

/// How one allocation stands with the port.
#[derive(Clone, Copy, Default)]
enum Held {
    /// No call was made: no port, or an allocation with no capacity.
    #[default]
    Nothing,
    /// [`PageLock::lock`] said yes for this range.
    Locked { start: usize, len: usize },
    /// [`PageLock::lock`] said no, and [`Port::refused`] counts it until this block is released.
    Refused,
}

/// The lock on the allocation of one secret `String`. Dropping it lets go; a buffer calls
/// [`Self::wipe`] first, so the bytes are zero before the pages are unlocked and before the
/// allocator takes the block back.
#[derive(Default)]
pub(crate) struct SecretBlock {
    held: Held,
}

impl SecretBlock {
    /// Locks `text`'s allocation (all its capacity) when the buffer is `secret`. Called on a
    /// `String` that holds nothing yet: the pointer stays put while the text is pushed inside
    /// the capacity, so no secret byte is ever in a page that is not locked.
    pub(crate) fn lock_if_secret(secret: bool, text: &String) -> SecretBlock {
        if secret {
            SecretBlock::lock(text)
        } else {
            SecretBlock::default()
        }
    }

    /// Locks `text`'s allocation (all its capacity); [`Self::default`] when there is no port or
    /// no capacity.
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

    /// Wipes all of `text`'s capacity, then lets go of this lock: the order a freed secret
    /// needs, since an unlocked page may be written to swap at once.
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

/// Zeroes the text and the spare capacity after it. A `String` that never allocated has
/// nothing to zero.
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
