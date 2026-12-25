//! The viewport's event handler, as the COM object DirectManipulation calls
//! (`IDirectManipulationViewportEventHandler`).
//!
//! The object is written out by hand, as `fonts/probe_text.rs` is: a block that starts with the
//! address of its method table and counts its references; the last `Release` frees it. It only
//! keeps the newest status and the newest transform it is told ([`ManipulationNews`]); the window
//! takes them after `Update` returned ([`take`]) and never tells its client from inside a call of
//! DirectManipulation.
//!
//! Every method runs inside the boundary guard ([`super::guarded`]): a panic logs
//! `panic=direct_manipulation` and answers `E_FAIL`. DirectManipulation calls it on the thread
//! that calls `Update`, the window's.

use std::cell::Cell;
use std::ffi::c_void;
use std::ptr;
#[cfg(test)]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicU32, Ordering, fence};

use framebind_host::host::Log;
use windows::Win32::Foundation::{E_NOINTERFACE, E_POINTER, S_OK};
use windows::Win32::Graphics::DirectManipulation::{
    DIRECTMANIPULATION_STATUS, IDirectManipulationContent, IDirectManipulationViewportEventHandler,
    IDirectManipulationViewportEventHandler_Vtbl,
};
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface};

use super::{ManipulationNews, Status, guarded};

/// The handlers alive, for the machine test that each goes with its window.
#[cfg(test)]
pub(crate) static LIVE_HANDLERS: AtomicUsize = AtomicUsize::new(0);

/// The object's methods, in the order of the interface.
static METHODS: IDirectManipulationViewportEventHandler_Vtbl =
    IDirectManipulationViewportEventHandler_Vtbl {
        base__: IUnknown_Vtbl {
            QueryInterface: query_interface,
            AddRef: add_ref,
            Release: release,
        },
        OnViewportStatusChanged: status_changed,
        OnViewportUpdated: viewport_updated,
        OnContentUpdated: content_updated,
    };

#[repr(C)]
struct Handler {
    /// First: the object's address is the address of this one.
    methods: &'static IDirectManipulationViewportEventHandler_Vtbl,
    references: AtomicU32,
    /// The newest status and transform since the last [`take`].
    news: Cell<ManipulationNews>,
    errors: Log,
}

/// A new handler, whose panics' lines go to `errors`.
pub(super) fn new_handler(errors: &Log) -> IDirectManipulationViewportEventHandler {
    let object = Box::new(Handler {
        methods: &METHODS,
        references: AtomicU32::new(1),
        news: Cell::new(ManipulationNews {
            status: None,
            transform: None,
        }),
        errors: errors.clone(),
    });
    #[cfg(test)]
    LIVE_HANDLERS.fetch_add(1, Ordering::Relaxed);
    // SAFETY: the block starts with the address of the interface's method table, and the one
    // reference it counts goes to the value made here, whose drop calls `release`.
    unsafe { IDirectManipulationViewportEventHandler::from_raw(Box::into_raw(object).cast()) }
}

/// What `handler` was told since the last take, taken. `handler` is one [`new_handler`] made.
pub(super) fn take(handler: &IDirectManipulationViewportEventHandler) -> ManipulationNews {
    // SAFETY: every handler of this type in the module's hands is one `new_handler` made (its
    // callers keep no other), so the address is of a `Handler`, held by `handler`.
    let object = unsafe { object(handler.as_raw()) };
    object.news.take()
}

impl Handler {
    fn note(&self, change: impl FnOnce(&mut ManipulationNews)) {
        let mut news = self.news.get();
        change(&mut news);
        self.news.set(news);
    }

    fn guarded(&self, body: impl FnOnce() -> HRESULT) -> HRESULT {
        HRESULT(guarded(&self.errors, || body().0))
    }
}

/// The object a method was called on.
///
/// # Safety
/// `this` is an address [`new_handler`] made, of an object that is held through `'a`: what COM asks
/// of whoever calls a method.
unsafe fn object<'a>(this: *mut c_void) -> &'a Handler {
    // SAFETY: the caller's duty. The news is only touched through its `Cell` on one thread.
    unsafe { &*this.cast::<Handler>() }
}

/// # Safety
/// COM's: `this` is a held object, `iid` may be read and `found` written.
unsafe extern "system" fn query_interface(
    this: *mut c_void,
    iid: *const GUID,
    found: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let handler = unsafe { object(this) };
    handler.guarded(|| {
        if iid.is_null() || found.is_null() {
            return E_POINTER;
        }
        // SAFETY: neither is null, so the one may be read and the other written (the caller's
        // duty). The interface given out is this object's only one, with a reference of its own.
        unsafe {
            if ![IDirectManipulationViewportEventHandler::IID, IUnknown::IID].contains(&*iid) {
                found.write(ptr::null_mut());
                return E_NOINTERFACE;
            }
            add_ref(this);
            found.write(this);
        }
        S_OK
    })
}

/// # Safety
/// COM's: `this` is a held object.
unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
    // SAFETY: the caller's duty. Nothing here panics, so there is no guard.
    let references = unsafe { &object(this).references };
    references.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
}

/// # Safety
/// COM's: `this` is a held object, and the caller gives up one reference.
unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    // SAFETY: the caller's duty. Nothing here panics: the object drops plain values and a log
    // handle, and an over-release wraps rather than panicking across the boundary.
    let left = unsafe { &object(this).references }
        .fetch_sub(1, Ordering::Release)
        .wrapping_sub(1);
    if left == 0 {
        // Every other holder's use of the object is over before it is freed.
        fence(Ordering::Acquire);
        // SAFETY: that was the last reference, so nobody uses the block again, which
        // `new_handler` made with `Box::into_raw`.
        drop(unsafe { Box::from_raw(this.cast::<Handler>()) });
        #[cfg(test)]
        LIVE_HANDLERS.fetch_sub(1, Ordering::Relaxed);
    }
    left
}

/// # Safety
/// COM's: `this` is a held object.
unsafe extern "system" fn status_changed(
    this: *mut c_void,
    _viewport: *mut c_void,
    current: DIRECTMANIPULATION_STATUS,
    _previous: DIRECTMANIPULATION_STATUS,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let handler = unsafe { object(this) };
    handler.guarded(|| {
        handler.note(|news| news.status = Some(Status::of(current.0)));
        S_OK
    })
}

/// # Safety
/// COM's: `this` is a held object.
unsafe extern "system" fn viewport_updated(this: *mut c_void, _viewport: *mut c_void) -> HRESULT {
    // SAFETY: the caller's duty.
    let handler = unsafe { object(this) };
    handler.guarded(|| S_OK)
}

/// The content's transform, read from the content DirectManipulation hands over: its
/// translation, the matrix's last two of six numbers.
///
/// # Safety
/// COM's: `this` is a held object and `content` null or a content held for the call.
unsafe extern "system" fn content_updated(
    this: *mut c_void,
    _viewport: *mut c_void,
    content: *mut c_void,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let handler = unsafe { object(this) };
    handler.guarded(|| {
        // SAFETY: `content` is null or an `IDirectManipulationContent` held for the call (the
        // caller's duty); a null one gives `None`.
        let Some(content) = (unsafe { IDirectManipulationContent::from_raw_borrowed(&content) })
        else {
            return E_POINTER;
        };
        let mut matrix = [0.0_f32; 6];
        // SAFETY: a held content, on the thread DirectManipulation calls it on, and a list of
        // the six numbers the call writes.
        if let Err(error) = unsafe { content.GetContentTransform(&mut matrix) } {
            return error.code();
        }
        handler.note(|news| news.transform = Some((matrix[4], matrix[5])));
        S_OK
    })
}
