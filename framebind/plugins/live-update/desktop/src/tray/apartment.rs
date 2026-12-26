//! The COM apartment of one call to the taskbar.

use std::marker::PhantomData;

use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

use crate::tray_surface::NoButton;

/// The calling thread's use of COM, from its entry to its drop on the same thread.
///
/// The host's threads end when they are idle and the next call may come on another one, so each
/// call enters and leaves it.
pub(super) struct Apartment {
    /// Whether the entry is this value's own.
    must_leave: bool,
    /// Not `Send`: the entry is the thread's.
    _thread: PhantomData<*const ()>,
}

impl Apartment {
    /// Makes the calling thread a single-threaded apartment. On a thread that is one already it
    /// counts one entry more. A thread that other code put in an apartment of another kind can use
    /// COM as it is, and nothing is entered.
    pub(super) fn enter() -> Result<Apartment, NoButton> {
        // SAFETY: no reserved pointer is passed. The entry is this thread's, and the drop takes it
        // back on this thread: `Apartment` is not `Send`.
        let result = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if result.is_err() && result != RPC_E_CHANGED_MODE {
            return Err(NoButton);
        }
        Ok(Apartment {
            must_leave: result.is_ok(),
            _thread: PhantomData,
        })
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.must_leave {
            // SAFETY: one `CoUninitialize` for the one `CoInitializeEx` of `enter` that succeeded,
            // on its thread. The COM object made since is declared after this value, so it was
            // released before it (`taskbar::set_bar`).
            unsafe { CoUninitialize() };
        }
    }
}
