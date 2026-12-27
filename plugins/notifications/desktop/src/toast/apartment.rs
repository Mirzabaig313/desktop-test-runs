//! COM for the calls of this module, whose threads the engine makes for one call each.

use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoIncrementMTAUsage, CoInitializeEx, CoUninitialize,
};

use crate::toast_surface::NoToast;

/// Has the process keep COM's multithreaded apartment until it ends, in which a thread that never
/// entered one makes its calls. A thread that is in another one stays there: every object used here
/// can be called from both.
///
/// It is not given back. The `windows` crate keeps the factory of each class that it used for the
/// life of the process, and with the last thread out of the apartment COM would unload the library
/// that a factory is in.
pub(super) fn keep_com() -> Result<(), NoToast> {
    static IS_KEPT: AtomicBool = AtomicBool::new(false);
    if IS_KEPT.load(Ordering::Acquire) {
        return Ok(());
    }
    // SAFETY: the call takes nothing. Its cookie is dropped, so the use is never given back, which
    // is what this wants; two threads here at once leave two uses, which is no different.
    unsafe { CoIncrementMTAUsage() }?;
    IS_KEPT.store(true, Ordering::Release);
    Ok(())
}

/// The calling thread's entry into a single-threaded apartment, from [`enter`](Self::enter) to its
/// drop on the same thread.
pub(super) struct SingleThreaded {
    /// Whether the entry is this value's own.
    must_leave: bool,
    /// Not `Send`: the entry is the thread's.
    _thread: PhantomData<*const ()>,
}

impl SingleThreaded {
    /// On a thread that is in one already it counts one entry more. A thread that other code put in
    /// an apartment of another kind stays there, and nothing is entered.
    pub(super) fn enter() -> Result<SingleThreaded, NoToast> {
        // SAFETY: no reserved pointer is passed. The entry is this thread's, and the drop takes it
        // back on this thread: `SingleThreaded` is not `Send`.
        let result = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if result.is_err() && result != RPC_E_CHANGED_MODE {
            return Err(NoToast);
        }
        Ok(SingleThreaded {
            must_leave: result.is_ok(),
            _thread: PhantomData,
        })
    }
}

impl Drop for SingleThreaded {
    fn drop(&mut self) {
        if self.must_leave {
            // SAFETY: one `CoUninitialize` for the one `CoInitializeEx` of `enter` that succeeded,
            // on its thread. No COM object is made while this value lives (`settings::open`).
            unsafe { CoUninitialize() };
        }
    }
}
