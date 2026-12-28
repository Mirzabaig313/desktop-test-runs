//! Android's asset reader: the APK's `assets/` folder through the NDK's `AAssetManager`.
//!
//! The steps of a read are here, over [`AssetCalls`], so that tests run them against a scripted
//! platform. `plan.rs` has the checks, `platform.rs` the NDK calls, and `jni_exports/assets.rs`
//! takes the Java `AssetManager` from Kotlin. Each read opens and closes its own `AAsset` on the
//! calling thread, as only the manager may be shared by threads.
//!
//! The native manager is valid only while the host keeps a reference to the Java one, but a job of
//! the image cache can hold the reader longer than the host. So the host's [`Owner`] closes a
//! [`Gate`], waits for the reads inside it, and only then releases the reference.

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

/// The platform calls of one read.
pub(crate) trait AssetCalls: Send + Sync {
    type Asset;

    fn open(&self, name: &std::ffi::CStr) -> Option<Self::Asset>;

    /// The uncompressed length, negative on failure.
    fn length(&self, asset: &Self::Asset) -> i64;

    /// Returns how many bytes it read: 0 at the end, negative on failure.
    fn read(&self, asset: &mut Self::Asset, into: &mut [u8]) -> i32;

    fn close(&self, asset: Self::Asset);
}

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
    // Wiped on every return below, and made at its whole length, so no regrowth leaves an unwiped
    // copy.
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

/// The reader the app's image cache holds.
pub(crate) struct Assets<C: AssetCalls> {
    calls: C,
    gate: Gate,
}

impl<C: AssetCalls> Assets<C> {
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
        // Held until after the asset's close, on unwind too.
        let _inside = self.gate.enter().ok_or(ImageError::Unavailable)?;
        read_asset(&self.calls, path, max_bytes, cancel)
    }
}

/// Counts the reads inside the platform's calls and refuses new ones once closed.
pub(crate) struct Gate {
    state: Mutex<GateState>,
    idle: Condvar,
}

#[derive(Default)]
struct GateState {
    closed: bool,
    inside: usize,
    /// A close waits for reads to leave.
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

    /// `None` once the gate is closed.
    fn enter(&self) -> Option<Inside<'_>> {
        let mut state = self.lock();
        if state.closed {
            return None;
        }
        state.inside += 1;
        Some(Inside(self))
    }

    /// Refuses every later read, then waits until none is inside.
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

    #[cfg(test)]
    pub(crate) fn is_parked(&self) -> bool {
        self.lock().parked
    }

    #[cfg(test)]
    pub(crate) fn inside(&self) -> usize {
        self.lock().inside
    }
}

/// Leaves on drop, so a read that unwinds leaves too.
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

/// What the platform calls need alive.
pub(crate) trait Reference {
    /// Runs once, on the thread that drops the owner, when no read is inside.
    fn release(self);
}

/// The host's one owner of the reader. Dropping it closes the reader, waits for every read inside
/// the platform's calls, then releases `reference`.
pub(crate) struct Owner<C: AssetCalls, R: Reference> {
    reader: Arc<Assets<C>>,
    /// `Some` until the drop.
    reference: Option<R>,
}

impl<C: AssetCalls, R: Reference> Owner<C, R> {
    /// `calls` stay valid while `reference` is kept.
    pub(crate) fn new(calls: C, reference: R) -> Owner<C, R> {
        Owner {
            reader: Arc::new(Assets {
                calls,
                gate: Gate::new(),
            }),
            reference: Some(reference),
        }
    }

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
