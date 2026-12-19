//! Android's asset reader: the APK's `assets/` folder through the NDK's `AAssetManager`, behind
//! core's [`AssetReader`] port.
//!
//! The read's steps are here, over [`AssetCalls`], the few calls they make of the platform, so
//! the build machine tests their order and every refusal against a scripted platform. `plan.rs`
//! holds the checks; `platform.rs`, which only Android builds, holds the calls into the NDK and
//! their `unsafe` blocks. `jni_exports/assets.rs` takes the Java `AssetManager` from Kotlin.
//!
//! Each read opens, reads and closes its own `AAsset` on the calling thread (a pool thread of
//! the image cache): the manager may be shared by threads, an `AAsset` may not
//! (`asset_manager.h:56`, `:74-75`). The length is checked against the cap before a byte is
//! read; the bytes go into one wiping buffer of exactly that length.
//!
//! **Lifetime.** The native manager is valid only while the Java `AssetManager` lives, which
//! the host's global reference keeps. A job of the image cache holds its own clone of the
//! reader and can call it after the host removed it, so the reader has a [`Gate`]: the host's
//! [`Owner`] closes it, waits for every read inside the platform's calls to end, and only then
//! lets the reference go. A read that comes after the close touches nothing of the platform.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use framebind_core::image::{AssetPath, AssetReader, ImageError, Zeroizing};
use framebind_core::plugin::CancelToken;

use plan::{ASSET_READ_CHUNK_BYTES, as_c_name, asset_name, check_length, check_read};

pub(crate) mod plan;
#[cfg(target_os = "android")]
mod platform;
#[cfg(test)]
mod tests;

#[cfg(target_os = "android")]
pub(crate) use platform::NdkAssets;

/// The platform's calls one read makes.
pub(crate) trait AssetCalls: Send + Sync {
    /// An open asset, used on the thread that opened it.
    type Asset;

    /// Opens the asset `name` names for reads in steps, or `None` when there is none.
    fn open(&self, name: &std::ffi::CStr) -> Option<Self::Asset>;

    /// The asset's whole length, uncompressed, as the platform answers it (negative on failure).
    fn length(&self, asset: &Self::Asset) -> i64;

    /// Reads at most `into.len()` bytes into `into`, answering how many (0 at the end, negative
    /// on failure).
    fn read(&self, asset: &mut Self::Asset, into: &mut [u8]) -> i32;

    /// Closes `asset`.
    fn close(&self, asset: Self::Asset);
}

/// One asset's bytes, at most `max_bytes`, read through `calls`.
fn read_asset<C: AssetCalls>(
    calls: &C,
    path: &AssetPath,
    max_bytes: usize,
    cancel: &CancelToken,
) -> Result<Zeroizing<Vec<u8>>, ImageError> {
    check_cancel(cancel)?;
    let name = asset_name(path)?;
    let asset = calls.open(as_c_name(&name)?).ok_or(ImageError::NotFound)?;
    let mut open = CloseOnDrop {
        calls,
        asset: Some(asset),
    };
    let asset = open.asset.as_mut().expect("just opened");
    check_cancel(cancel)?;
    let length = check_length(calls.length(asset), max_bytes)?;
    // `Zeroizing` from the moment it is made, and made once at its whole length, so no regrowth
    // leaves an unwiped copy and a refusal below still drops it wiped.
    let mut bytes = Zeroizing::new(vec![0u8; length]);
    let mut filled = 0;
    while filled < length {
        check_cancel(cancel)?;
        let end = length.min(filled + ASSET_READ_CHUNK_BYTES);
        let asked = end - filled;
        filled += check_read(calls.read(asset, &mut bytes[filled..end]), asked)?;
    }
    Ok(bytes)
}

/// An open asset, closed once when this drops, on the thread that opened it.
struct CloseOnDrop<'c, C: AssetCalls> {
    calls: &'c C,
    /// `Some` until the drop.
    asset: Option<C::Asset>,
}

impl<C: AssetCalls> Drop for CloseOnDrop<'_, C> {
    fn drop(&mut self) {
        if let Some(asset) = self.asset.take() {
            self.calls.close(asset);
        }
    }
}

fn check_cancel(cancel: &CancelToken) -> Result<(), ImageError> {
    if cancel.is_cancelled() {
        return Err(ImageError::Cancelled);
    }
    Ok(())
}

/// The reader the app's image cache holds: the platform's calls behind a [`Gate`].
pub(crate) struct Assets<C: AssetCalls> {
    calls: C,
    gate: Gate,
}

impl<C: AssetCalls> Assets<C> {
    /// The gate, for tests.
    #[cfg(test)]
    pub(crate) fn gate(&self) -> &Gate {
        &self.gate
    }
}

impl<C: AssetCalls> AssetReader for Assets<C> {
    /// # Errors
    ///
    /// As the port's, and [`ImageError::Unavailable`] once the host closed the reader.
    fn read(
        &self,
        path: &AssetPath,
        max_bytes: usize,
        cancel: &CancelToken,
    ) -> Result<Zeroizing<Vec<u8>>, ImageError> {
        // Held from before the open to after the close, and given back on unwind too.
        let _inside = self.gate.enter().ok_or(ImageError::Unavailable)?;
        read_asset(&self.calls, path, max_bytes, cancel)
    }
}

/// Counts the reads inside the platform's calls and refuses new ones once closed. The lock
/// guards two numbers and runs no other code, so a poisoned lock is taken over (`lock`).
pub(crate) struct Gate {
    state: Mutex<GateState>,
    /// Signalled when the last read inside leaves.
    idle: Condvar,
}

#[derive(Default)]
struct GateState {
    closed: bool,
    inside: usize,
    /// Whether a close waits for reads to leave, for tests.
    #[cfg(test)]
    parked: bool,
}

impl Gate {
    fn new() -> Gate {
        Gate {
            state: Mutex::new(GateState::default()),
            idle: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, GateState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A read's place inside, or `None` once the gate is closed.
    fn enter(&self) -> Option<Inside<'_>> {
        let mut state = self.lock();
        if state.closed {
            return None;
        }
        state.inside += 1;
        Some(Inside(self))
    }

    /// Refuses every later read, then waits until no read is inside.
    fn close_and_wait(&self) {
        let mut state = self.lock();
        state.closed = true;
        while state.inside > 0 {
            #[cfg(test)]
            {
                state.parked = true;
            }
            state = self
                .idle
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Whether a close waits for reads to leave, for tests.
    #[cfg(test)]
    pub(crate) fn is_parked(&self) -> bool {
        self.lock().parked
    }

    /// The reads inside, for tests.
    #[cfg(test)]
    pub(crate) fn inside(&self) -> usize {
        self.lock().inside
    }
}

/// One read inside the gate; leaving is its drop, so a read that unwinds leaves too.
struct Inside<'g>(&'g Gate);

impl Drop for Inside<'_> {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.inside -= 1;
        if state.inside == 0 {
            self.0.idle.notify_all();
        }
    }
}

/// What the reader's platform calls need alive, let go once by [`Owner`]'s drop after the
/// reader is closed and no read is inside.
pub(crate) trait Reference {
    /// Lets it go, on the thread that drops the owner.
    fn release(self);
}

/// The host's one owner of the reader and of what its calls use. The app gets clones of the
/// reader ([`Owner::reader`]); dropping the owner closes the reader, waits for every read
/// inside the platform's calls, then releases `reference`, on the dropping thread.
pub(crate) struct Owner<C: AssetCalls, R: Reference> {
    reader: Arc<Assets<C>>,
    /// `Some` until the drop.
    reference: Option<R>,
}

impl<C: AssetCalls, R: Reference> Owner<C, R> {
    /// The owner of a reader over `calls`, which stay valid while `reference` is kept.
    pub(crate) fn new(calls: C, reference: R) -> Owner<C, R> {
        Owner {
            reader: Arc::new(Assets {
                calls,
                gate: Gate::new(),
            }),
            reference: Some(reference),
        }
    }

    /// A clone of the reader, for `App::set_asset_reader`.
    pub(crate) fn reader(&self) -> Arc<Assets<C>> {
        Arc::clone(&self.reader)
    }
}

impl<C: AssetCalls, R: Reference> Drop for Owner<C, R> {
    fn drop(&mut self) {
        self.reader.gate.close_and_wait();
        if let Some(reference) = self.reference.take() {
            reference.release();
        }
    }
}
