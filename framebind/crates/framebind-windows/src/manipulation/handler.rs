//! The COM object that DirectManipulation calls (`IDirectManipulationViewportEventHandler`),
//! written by hand like the one in `fonts/probe_text.rs`.
//!
//! It only records the newest status and transform. The window reads them after `Update` has
//! returned ([`take`]), so the client never runs inside a call of DirectManipulation. The methods
//! run on the thread that calls `Update`, inside `guarded`, since a panic must not unwind into the
//! caller.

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

/// Lets a machine test check that each handler goes with its window.
#[cfg(test)]
pub(crate) static LIVE_HANDLERS: AtomicUsize = AtomicUsize::new(0);

/// In the order of the interface.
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
    /// Has to be first: COM reads the method table's address from the start of the object.
    methods: &'static IDirectManipulationViewportEventHandler_Vtbl,
    references: AtomicU32,
    news: Cell<ManipulationNews>,
    errors: Log,
}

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
    // SAFETY: the block starts with the address of the interface's method table. Its one reference
    // goes to the value made here, whose drop calls `release`.
    unsafe { IDirectManipulationViewportEventHandler::from_raw(Box::into_raw(object).cast()) }
}

/// Takes what `handler` has recorded. `handler` has to come from [`new_handler`].
pub(super) fn take(handler: &IDirectManipulationViewportEventHandler) -> ManipulationNews {
    // SAFETY: this module's callers only have handlers that `new_handler` made, so the address is
    // of a `Handler`, and `handler` holds it.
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

/// # Safety
/// `this` was made by [`new_handler`] and is held for `'a`, as COM asks of a caller.
unsafe fn object<'a>(this: *mut c_void) -> &'a Handler {
    // SAFETY: the caller upholds the contract. `news` is a `Cell` used on one thread.
    unsafe { &*this.cast::<Handler>() }
}

/// # Safety
/// `this` is a held object. `iid` is null or valid for reads, and `found` null or valid for writes.
unsafe extern "system" fn query_interface(
    this: *mut c_void,
    iid: *const GUID,
    found: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let handler = unsafe { object(this) };
    handler.guarded(|| {
        if iid.is_null() || found.is_null() {
            return E_POINTER;
        }
        // SAFETY: neither is null, so `iid` is valid for reads and `found` for writes. The
        // interface given out is this object's only one, with a reference of its own.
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
/// `this` is a held object.
unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
    // SAFETY: the caller upholds the contract. Nothing here panics, so there is no guard.
    let references = unsafe { &object(this).references };
    references.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
}

/// # Safety
/// `this` is a held object, and the caller gives up one reference.
unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    // SAFETY: the caller upholds the contract. Nothing here panics, so there is no guard: one
    // release too many wraps.
    let left = unsafe { &object(this).references }
        .fetch_sub(1, Ordering::Release)
        .wrapping_sub(1);
    if left == 0 {
        // Orders every other holder's use of the object before the free.
        fence(Ordering::Acquire);
        // SAFETY: that was the last reference, and `new_handler` made the block with
        // `Box::into_raw`.
        drop(unsafe { Box::from_raw(this.cast::<Handler>()) });
        #[cfg(test)]
        LIVE_HANDLERS.fetch_sub(1, Ordering::Relaxed);
    }
    left
}

/// # Safety
/// `this` is a held object.
unsafe extern "system" fn status_changed(
    this: *mut c_void,
    _viewport: *mut c_void,
    current: DIRECTMANIPULATION_STATUS,
    _previous: DIRECTMANIPULATION_STATUS,
) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let handler = unsafe { object(this) };
    handler.guarded(|| {
        handler.note(|news| news.status = Some(Status::of(current.0)));
        S_OK
    })
}

/// # Safety
/// `this` is a held object.
unsafe extern "system" fn viewport_updated(this: *mut c_void, _viewport: *mut c_void) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let handler = unsafe { object(this) };
    handler.guarded(|| S_OK)
}

/// Records the content's translation, the last two of the matrix's six numbers.
///
/// # Safety
/// `this` is a held object, and `content` is null or held for the call.
unsafe extern "system" fn content_updated(
    this: *mut c_void,
    _viewport: *mut c_void,
    content: *mut c_void,
) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let handler = unsafe { object(this) };
    handler.guarded(|| {
        // SAFETY: `content` is null, which gives `None`, or an `IDirectManipulationContent` held
        // for the call.
        let Some(content) = (unsafe { IDirectManipulationContent::from_raw_borrowed(&content) })
        else {
            return E_POINTER;
        };
        let mut matrix = [0.0_f32; 6];
        // SAFETY: the content is held, this is the thread DirectManipulation calls it on, and
        // `matrix` has room for the six numbers.
        if let Err(error) = unsafe { content.GetContentTransform(&mut matrix) } {
            return error.code();
        }
        handler.note(|news| news.transform = Some((matrix[4], matrix[5])));
        S_OK
    })
}
