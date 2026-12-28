use std::marker::PhantomData;

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

/// The calling thread's single-threaded COM apartment, until it drops on the same thread. Each pick
/// enters its own, as the next pick may come on another thread.
pub(super) struct Apartment(PhantomData<*const ()>);

impl Apartment {
    /// On a thread that is in one already, this counts one entry more, which the drop takes back.
    ///
    /// # Errors
    ///
    /// The call's `HRESULT`: `RPC_E_CHANGED_MODE` on a thread that other code put in an apartment
    /// of another kind, where the shell's dialog cannot run.
    pub(super) fn enter() -> Result<Apartment, i32> {
        // SAFETY: the reserved pointer is null. The entry is this thread's, and the drop takes it
        // back on this thread, as `Apartment` is not `Send`.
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
        // SAFETY: balances the one successful `CoInitializeEx` of `enter`, on its thread. The COM
        // objects made since are declared after this value (`chooser::choose`), so they were
        // released before it.
        unsafe { CoUninitialize() };
    }
}
