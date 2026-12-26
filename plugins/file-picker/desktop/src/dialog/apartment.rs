//! The COM apartment of a pick's thread.

use std::marker::PhantomData;

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

/// The calling thread's single-threaded apartment, from its entry to its drop on the same thread.
///
/// The host's threads end when they are idle and the next pick may come on another one, so each
/// pick enters and leaves it.
pub(super) struct Apartment(PhantomData<*const ()>);

impl Apartment {
    /// Makes the calling thread a single-threaded apartment. On a thread that is one already it
    /// counts one entry more, which the drop takes back.
    ///
    /// # Errors
    ///
    /// The call's `HRESULT`: `RPC_E_CHANGED_MODE` on a thread that other code put in an
    /// apartment of another kind, where the shell's dialog cannot run.
    pub(super) fn enter() -> Result<Apartment, i32> {
        // SAFETY: no reserved pointer is passed. The entry is this thread's, and the drop takes it
        // back on this thread: `Apartment` is not `Send`.
        let result = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if result.is_ok() {
            Ok(Apartment(PhantomData))
        } else {
            Err(result.0)
        }
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: one `CoUninitialize` for the one `CoInitializeEx` of `enter` that succeeded, on
        // its thread. The COM objects made since are declared after this value, so they were
        // released before it (`chooser::choose`).
        unsafe { CoUninitialize() };
    }
}
