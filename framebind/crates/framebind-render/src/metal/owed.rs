//! What a dropped renderer could not clear, kept for the next one. A texture that held what the app
//! drew, and a buffer the GPU may still use, are freed only once a clear of them is known to have
//! ended without an error. A renderer whose clear failed (a system that refuses GPU work to an app in
//! the background) or did not end in time hands them here when it is dropped, with the command
//! buffers that may still use them.
//!
//! - **Taken up.** The next renderer on the same device takes the textures ([`take`]) once those
//!   command buffers have ended, and its first frame, or its purge or its drop, clears them as it
//!   clears its own. The buffers are wiped by the CPU and freed then.
//! - **The bound.** At most [`MAX_OWED_TEXTURES`] textures wait. A renderer that would pass it leaks
//!   what it hands over: that memory stays the process's, not cleared and never taken up again.
//! - **The end of the process.** What still waits is leaked, never freed by this code.

use std::ptr;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLCommandBuffer, MTLCommandBufferStatus, MTLTexture};

use super::device::{Device, SharedBuffer};

pub(super) type Texture = Retained<ProtocolObject<dyn MTLTexture>>;
type CommandBuffer = Retained<ProtocolObject<dyn MTLCommandBuffer>>;

/// The most textures that wait for a renderer to clear them. One renderer holds up to about 400: 128
/// pictures, 128 released ones for each of the two frame slots, the atlases and the glass pass's.
pub(super) const MAX_OWED_TEXTURES: usize = 512;

/// What one renderer left uncleared.
pub(super) struct Owed {
    /// The device it all belongs to.
    pub(super) device: Retained<Device>,
    pub(super) textures: Vec<Texture>,
    /// Buffers the CPU could not wipe, as a command buffer of `running` may use them. Dropping one
    /// wipes it.
    pub(super) buffers: Vec<SharedBuffer>,
    /// The command buffers that may still use the textures and the buffers.
    pub(super) running: Vec<CommandBuffer>,
}

// SAFETY: a value moves from the thread that drops a renderer to the one that makes the next, under
// the list's lock, and one thread at a time touches it. Metal's objects may be retained and released
// on any thread, and all that is asked of them here is a command buffer's status.
unsafe impl Send for Owed {}

impl Owed {
    /// Whether the GPU is done with everything here: an ended command buffer uses nothing, however it
    /// ended.
    fn is_idle(&self) -> bool {
        self.running.iter().all(|buffer| {
            matches!(
                buffer.status(),
                MTLCommandBufferStatus::Completed | MTLCommandBufferStatus::Error
            )
        })
    }
}

/// Runs `f` over what waits. Each test thread has a list of its own, so tests that run side by side do
/// not take up each other's textures.
#[cfg(test)]
fn with_owed<R>(f: impl FnOnce(&mut Vec<Owed>) -> R) -> R {
    thread_local! {
        static OWED: std::cell::RefCell<Vec<Owed>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    OWED.with_borrow_mut(f)
}

/// Runs `f` over what waits, under its lock. A poisoned lock is taken as it is: no code of a user runs
/// under it.
#[cfg(not(test))]
fn with_owed<R>(f: impl FnOnce(&mut Vec<Owed>) -> R) -> R {
    static OWED: std::sync::Mutex<Vec<Owed>> = std::sync::Mutex::new(Vec::new());
    f(&mut OWED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner))
}

/// Keeps `owed` for the next renderer, or leaks it past [`MAX_OWED_TEXTURES`].
pub(super) fn keep(owed: Owed) {
    if owed.textures.is_empty() && owed.buffers.is_empty() {
        return;
    }
    let refused = with_owed(|list| {
        let waiting: usize = list.iter().map(|owed| owed.textures.len()).sum();
        if waiting + owed.textures.len() > MAX_OWED_TEXTURES {
            return Some(owed);
        }
        list.push(owed);
        None
    });
    if let Some(owed) = refused {
        // Never freed: nothing cleared it.
        std::mem::forget(owed);
    }
}

/// Takes up the textures of `device` that no command buffer uses any more, for the caller to clear
/// before it lets them go. The buffers beside them are wiped and freed.
pub(super) fn take(device: &Device) -> Vec<Texture> {
    let ready: Vec<Owed> = with_owed(|list| {
        list.extract_if(.., |owed| {
            ptr::addr_eq(Retained::as_ptr(&owed.device), device) && owed.is_idle()
        })
        .collect()
    });
    // Outside the lock: a buffer's drop wipes it.
    ready.into_iter().flat_map(|owed| owed.textures).collect()
}

/// How many textures and buffers wait.
#[cfg(test)]
pub(super) fn waiting() -> (usize, usize) {
    with_owed(|list| {
        let textures = list.iter().map(|owed| owed.textures.len()).sum();
        (textures, list.iter().map(|owed| owed.buffers.len()).sum())
    })
}
