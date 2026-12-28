//! What a dropped renderer could not clear, kept for the next one. A texture that held what the app
//! drew is freed only once a clear of it has completed without an error. The clear can fail: iOS
//! refuses GPU work to an app in the background.
//!
//! [`take`] gives the textures to the next renderer on the same device, once the command buffers
//! that may use them have ended, and that renderer clears them with its own. Past
//! [`MAX_OWED_TEXTURES`] a renderer's textures and buffers are leaked, uncleared.

use std::ptr;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLCommandBuffer, MTLCommandBufferStatus, MTLTexture};

use super::device::{Device, SharedBuffer};

pub(super) type Texture = Retained<ProtocolObject<dyn MTLTexture>>;
type CommandBuffer = Retained<ProtocolObject<dyn MTLCommandBuffer>>;

/// One renderer holds up to about 400: 128 pictures, 128 released ones for each of the two frame
/// slots, the atlases and the glass pass's.
pub(super) const MAX_OWED_TEXTURES: usize = 512;

pub(super) struct Owed {
    pub(super) device: Retained<Device>,
    pub(super) textures: Vec<Texture>,
    /// Dropping one wipes it, which has to wait for `running`.
    pub(super) buffers: Vec<SharedBuffer>,
    /// The command buffers that may still use the textures and the buffers.
    pub(super) running: Vec<CommandBuffer>,
}

// SAFETY: a value moves from the thread that drops a renderer to the one that makes the next, under
// the list's lock, and one thread at a time touches it. Metal's objects may be retained and
// released on any thread, and only a command buffer's status is read here.
unsafe impl Send for Owed {}

impl Owed {
    /// An ended command buffer uses nothing, however it ended.
    fn is_idle(&self) -> bool {
        self.running.iter().all(|buffer| {
            matches!(
                buffer.status(),
                MTLCommandBufferStatus::Completed | MTLCommandBufferStatus::Error
            )
        })
    }
}

/// A list for each thread, so that parallel tests do not take each other's textures.
#[cfg(test)]
fn with_owed<R>(f: impl FnOnce(&mut Vec<Owed>) -> R) -> R {
    thread_local! {
        static OWED: std::cell::RefCell<Vec<Owed>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    OWED.with_borrow_mut(f)
}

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
        // Leaked, since nothing cleared it.
        std::mem::forget(owed);
    }
}

/// The textures of `device` that no command buffer uses any more. The caller clears them before it
/// lets them go. The buffers beside them are wiped and freed.
pub(super) fn take(device: &Device) -> Vec<Texture> {
    let ready: Vec<Owed> = with_owed(|list| {
        list.extract_if(.., |owed| {
            ptr::addr_eq(Retained::as_ptr(&owed.device), device) && owed.is_idle()
        })
        .collect()
    });
    // Outside the lock: dropping a buffer wipes it.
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
