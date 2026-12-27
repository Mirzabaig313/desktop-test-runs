//! The window's text store as the COM object the framework calls: `ITextStoreACP` and
//! `ITfContextOwnerCompositionSink`, written out by hand as `fonts/probe_text.rs` is.
//!
//! **The method tables.** The composition sink's is the `windows` crate's. The store's is
//! declared here in the order of `textstor.h`, since the crate's type has a private field without
//! the features `Win32_System_Ole` and `Win32_System_Variant`, which only the attribute methods'
//! `VARIANT` needs; a check at compile time holds it to the crate's size, so no slot is missing.
//! The block starts with the store's table, then the sink's: the sink's interface is the address
//! of its slot, one pointer in.
//!
//! **Each method** finds the window's state by the window's handle, runs inside its guard
//! (`WindowState::store_method`: a panic answers `E_FAIL`, logs `panic=tsf_store` and closes the
//! window after the call), checks every pointer and count the framework hands it, then runs its
//! function of `crate::tsf::methods` through `WindowState::text_store`, with the client free. The
//! store holds no text: what it reads is written into the caller's buffer and wiped there by
//! nobody but the caller; what it is given is decoded into the edit and wiped by the app.
//!
//! **The sink** is the framework's `ITextStoreACPSink`, one at a time (Microsoft Learn,
//! `ITextStoreACP::AdviseSink`), called with no borrow of the object held, since it calls back.

use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use std::ptr;
use std::slice;
use std::sync::atomic::{AtomicU32, Ordering, fence};

use framebind_host::boundary::guard_callback;
use framebind_host::host::Log;
use framebind_host::utf16::MAX_TEXT_UNITS;
use windows::Win32::Foundation::{
    E_INVALIDARG, E_NOINTERFACE, E_NOTIMPL, E_POINTER, E_UNEXPECTED, HWND, POINT, RECT, S_OK,
};
use windows::Win32::UI::TextServices::{
    ITextStoreACP, ITextStoreACP_Vtbl, ITextStoreACPSink, ITfCompositionView,
    ITfContextOwnerCompositionSink, ITfContextOwnerCompositionSink_Vtbl, ITfRange, ITfRangeACP,
    TEXT_STORE_LOCK_FLAGS, TEXT_STORE_TEXT_CHANGE_FLAGS, TS_AS_LAYOUT_CHANGE, TS_AS_SEL_CHANGE,
    TS_AS_TEXT_CHANGE, TS_LC_CHANGE, TS_RT_PLAIN, TS_RUNINFO, TS_SELECTION_ACP, TS_SELECTIONSTYLE,
    TS_STATUS, TS_TEXTCHANGE, TsActiveSelEnd,
};
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows::core::{BOOL, GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface};

use crate::input::win32::client_origin;
use crate::messages::ScreenPoint;
use crate::tsf::methods::{
    self, LockSteps, MAX_TEXT_READ_UNITS, client_point, field_len, request_lock, screen_rect,
};
use crate::tsf::store::TextStore;
use crate::tsf::{E_FAIL, STORE_ENTRY};
use crate::tsf_map::lock::{Lock, Notices};
use crate::tsf_map::{StoreError, TextChange};
use crate::window::state::WindowState;
use crate::window::win32::{Win32Calls, state_of};

/// The one view of the store's text (`TsViewCookie`).
const VIEW: u32 = 1;

/// `SetText`'s one flag: the text corrects what was there.
const TS_ST_CORRECTION: u32 = 0x1;

/// `AdviseSink` while another sink is advised, and `UnadviseSink` of one that is not (`olectl.h`).
const CONNECT_E_ADVISELIMIT: HRESULT = HRESULT(0x8004_0201_u32.cast_signed());
const CONNECT_E_NOCONNECTION: HRESULT = HRESULT(0x8004_0200_u32.cast_signed());

/// `RequestLock`'s lock flags (`textstor.h`).
const TS_LF_READ: u32 = 0x2;
const TS_LF_READWRITE: u32 = 0x6;

/// The methods of the store's calls since the process started: the machine tests' look at what
/// the framework asked.
#[cfg(test)]
pub(crate) static STORE_CALLS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// Each answer of the store's other than `S_OK`, as the line of the method that gave it and the
/// result: the machine tests print them, so a run names the method that refused.
#[cfg(test)]
pub(crate) static STORE_REFUSALS: std::sync::Mutex<Vec<(u32, i32)>> =
    std::sync::Mutex::new(Vec::new());

/// Notes `result` of the method at `at` when it is not `S_OK`.
#[cfg(test)]
fn note_refusal(at: &std::panic::Location<'_>, result: HRESULT) {
    if result != S_OK {
        let mut refusals = STORE_REFUSALS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        refusals.push((at.line(), result.0));
    }
}

/// `ITextStoreACP`'s method table, in the order of `textstor.h` (module docs).
#[repr(C)]
struct StoreTable {
    base: IUnknown_Vtbl,
    advise_sink: unsafe extern "system" fn(*mut c_void, *const GUID, *mut c_void, u32) -> HRESULT,
    unadvise_sink: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
    request_lock: unsafe extern "system" fn(*mut c_void, u32, *mut HRESULT) -> HRESULT,
    get_status: unsafe extern "system" fn(*mut c_void, *mut TS_STATUS) -> HRESULT,
    query_insert:
        unsafe extern "system" fn(*mut c_void, i32, i32, u32, *mut i32, *mut i32) -> HRESULT,
    get_selection: unsafe extern "system" fn(
        *mut c_void,
        u32,
        u32,
        *mut TS_SELECTION_ACP,
        *mut u32,
    ) -> HRESULT,
    set_selection: unsafe extern "system" fn(*mut c_void, u32, *const TS_SELECTION_ACP) -> HRESULT,
    get_text: unsafe extern "system" fn(
        *mut c_void,
        i32,
        i32,
        *mut u16,
        u32,
        *mut u32,
        *mut TS_RUNINFO,
        u32,
        *mut u32,
        *mut i32,
    ) -> HRESULT,
    set_text: unsafe extern "system" fn(
        *mut c_void,
        u32,
        i32,
        i32,
        *const u16,
        u32,
        *mut TS_TEXTCHANGE,
    ) -> HRESULT,
    get_formatted_text:
        unsafe extern "system" fn(*mut c_void, i32, i32, *mut *mut c_void) -> HRESULT,
    get_embedded: unsafe extern "system" fn(
        *mut c_void,
        i32,
        *const GUID,
        *const GUID,
        *mut *mut c_void,
    ) -> HRESULT,
    query_insert_embedded:
        unsafe extern "system" fn(*mut c_void, *const GUID, *const c_void, *mut BOOL) -> HRESULT,
    insert_embedded: unsafe extern "system" fn(
        *mut c_void,
        u32,
        i32,
        i32,
        *mut c_void,
        *mut TS_TEXTCHANGE,
    ) -> HRESULT,
    insert_text_at_selection: unsafe extern "system" fn(
        *mut c_void,
        u32,
        *const u16,
        u32,
        *mut i32,
        *mut i32,
        *mut TS_TEXTCHANGE,
    ) -> HRESULT,
    insert_embedded_at_selection: unsafe extern "system" fn(
        *mut c_void,
        u32,
        *mut c_void,
        *mut i32,
        *mut i32,
        *mut TS_TEXTCHANGE,
    ) -> HRESULT,
    request_supported_attrs:
        unsafe extern "system" fn(*mut c_void, u32, u32, *const GUID) -> HRESULT,
    request_attrs_at_position:
        unsafe extern "system" fn(*mut c_void, i32, u32, *const GUID, u32) -> HRESULT,
    request_attrs_transitioning_at_position:
        unsafe extern "system" fn(*mut c_void, i32, u32, *const GUID, u32) -> HRESULT,
    find_next_attr_transition: unsafe extern "system" fn(
        *mut c_void,
        i32,
        i32,
        u32,
        *const GUID,
        u32,
        *mut i32,
        *mut BOOL,
        *mut i32,
    ) -> HRESULT,
    retrieve_requested_attrs:
        unsafe extern "system" fn(*mut c_void, u32, *mut c_void, *mut u32) -> HRESULT,
    get_end_acp: unsafe extern "system" fn(*mut c_void, *mut i32) -> HRESULT,
    get_active_view: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
    get_acp_from_point:
        unsafe extern "system" fn(*mut c_void, u32, *const POINT, u32, *mut i32) -> HRESULT,
    get_text_ext:
        unsafe extern "system" fn(*mut c_void, u32, i32, i32, *mut RECT, *mut BOOL) -> HRESULT,
    get_screen_ext: unsafe extern "system" fn(*mut c_void, u32, *mut RECT) -> HRESULT,
    get_wnd: unsafe extern "system" fn(*mut c_void, u32, *mut HWND) -> HRESULT,
}

// Every slot of `textstor.h`'s table, as the crate's own type counts them.
const _: () = assert!(size_of::<StoreTable>() == size_of::<ITextStoreACP_Vtbl>());

static STORE_METHODS: StoreTable = StoreTable {
    base: IUnknown_Vtbl {
        QueryInterface: store_query_interface,
        AddRef: store_add_ref,
        Release: store_release,
    },
    advise_sink,
    unadvise_sink,
    request_lock: request_lock_method,
    get_status,
    query_insert,
    get_selection,
    set_selection,
    get_text,
    set_text,
    get_formatted_text,
    get_embedded,
    query_insert_embedded,
    insert_embedded,
    insert_text_at_selection,
    insert_embedded_at_selection,
    request_supported_attrs,
    request_attrs_at_position,
    request_attrs_transitioning_at_position,
    find_next_attr_transition,
    retrieve_requested_attrs,
    get_end_acp,
    get_active_view,
    get_acp_from_point,
    get_text_ext,
    get_screen_ext,
    get_wnd,
};

static COMPOSITION_METHODS: ITfContextOwnerCompositionSink_Vtbl =
    ITfContextOwnerCompositionSink_Vtbl {
        base__: IUnknown_Vtbl {
            QueryInterface: composition_query_interface,
            AddRef: composition_add_ref,
            Release: composition_release,
        },
        OnStartComposition: on_start_composition,
        OnUpdateComposition: on_update_composition,
        OnEndComposition: on_end_composition,
    };

/// The sink the framework advised, with the identity it is known by and the changes it wants.
struct Sink {
    acp: ITextStoreACPSink,
    identity: IUnknown,
    mask: u32,
}

#[repr(C)]
struct StoreObject {
    /// First: the object's address is its `ITextStoreACP`.
    store: &'static StoreTable,
    /// Its address is the `ITfContextOwnerCompositionSink`.
    composition: &'static ITfContextOwnerCompositionSink_Vtbl,
    references: AtomicU32,
    hwnd: HWND,
    sink: RefCell<Option<Sink>>,
    errors: Log,
}

/// The store of the window `hwnd`, as the framework holds it. A panic's line goes to `errors`
/// where the window has no state.
pub(crate) fn new(hwnd: HWND, errors: Log) -> IUnknown {
    let object = Box::new(StoreObject {
        store: &STORE_METHODS,
        composition: &COMPOSITION_METHODS,
        references: AtomicU32::new(1),
        hwnd,
        sink: RefCell::new(None),
        errors,
    });
    // SAFETY: the block starts with a method table whose first three slots are `IUnknown`'s, and
    // the one reference it counts goes to the value made here, whose drop calls `store_release`.
    unsafe { IUnknown::from_raw(Box::into_raw(object).cast()) }
}

/// Tells the sink of `store` (a value [`new`] made) the app's own changes, each it asked for.
pub(crate) fn notify(store: &IUnknown, notices: Notices) {
    // SAFETY: `store` is a reference to an object `new` made, held through the call.
    notify_object(unsafe { store_object(store.as_raw()) }, notices);
}

/// [`notify`] on the object itself.
fn notify_object(object: &StoreObject, notices: Notices) {
    let Some((sink, mask)) = object.sink() else {
        return;
    };
    // SAFETY: the sink the framework advised, held by the clone; each call's arguments are
    // values on this stack.
    unsafe {
        if let (Some(text), true) = (notices.text, mask & TS_AS_TEXT_CHANGE != 0) {
            let change = TS_TEXTCHANGE {
                acpStart: 0,
                acpOldEnd: offset(text.old_len),
                acpNewEnd: offset(text.new_len),
            };
            let _ = sink.OnTextChange(TEXT_STORE_TEXT_CHANGE_FLAGS(0), &change);
        }
        if notices.selection && mask & TS_AS_SEL_CHANGE != 0 {
            let _ = sink.OnSelectionChange();
        }
        if notices.layout && mask & TS_AS_LAYOUT_CHANGE != 0 {
            let _ = sink.OnLayoutChange(TS_LC_CHANGE, VIEW);
        }
    }
}

impl StoreObject {
    /// The sink and its mask, out of the slot: the call that follows can advise another.
    fn sink(&self) -> Option<(ITextStoreACPSink, u32)> {
        let slot = self.sink.borrow();
        slot.as_ref().map(|sink| (sink.acp.clone(), sink.mask))
    }

    /// Runs `body`, a method's work, with the window's state, inside its guard (module docs).
    /// `E_FAIL` when the window has no state: it is gone, or not made yet.
    #[cfg_attr(test, track_caller)]
    fn method(&self, body: impl FnOnce(&WindowState<Win32Calls>) -> HRESULT) -> HRESULT {
        #[cfg(test)]
        STORE_CALLS.fetch_add(1, Ordering::Relaxed);
        #[cfg(test)]
        let at = std::panic::Location::caller();
        let result = match state_of(self.hwnd) {
            Some(state) => HRESULT(state.store_method(|| body(&state).0)),
            None => E_FAIL_RESULT,
        };
        #[cfg(test)]
        note_refusal(at, result);
        result
    }

    /// Runs `body`, a method that needs no state, inside the window's guard where it has a state
    /// and inside the boundary guard where it has none.
    #[cfg_attr(test, track_caller)]
    fn guarded(&self, body: impl FnOnce() -> HRESULT) -> HRESULT {
        #[cfg(test)]
        let at = std::panic::Location::caller();
        let result = match state_of(self.hwnd) {
            Some(state) => HRESULT(state.store_method(|| body().0)),
            None => guard_callback(&*self.errors, STORE_ENTRY, E_FAIL_RESULT, body),
        };
        #[cfg(test)]
        note_refusal(at, result);
        result
    }
}

const E_FAIL_RESULT: HRESULT = HRESULT(E_FAIL);

/// `value` as a text offset of the interface; past `i32` none is.
fn offset(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

fn refused(error: StoreError) -> HRESULT {
    HRESULT(error.result_code())
}

/// One method's work on the app (`WindowState::text_store`): `E_FAIL` with no app to answer.
fn on_app<R>(
    state: &WindowState<Win32Calls>,
    body: impl FnOnce(&mut framebind_host::host::HostCore, &mut TextStore) -> (R, bool),
) -> Result<R, HRESULT> {
    state.text_store(body).ok_or(E_FAIL_RESULT)
}

/// The object whose `ITextStoreACP` is `this`.
///
/// # Safety
/// `this` is the address [`new`] made, of an object that is held through `'a`: what COM asks of
/// whoever calls a method.
unsafe fn store_object<'a>(this: *mut c_void) -> &'a StoreObject {
    // SAFETY: the caller's duty. Nothing writes the object but its count, which is atomic, and
    // its sink's slot, a `RefCell` of the one thread.
    unsafe { &*this.cast::<StoreObject>() }
}

/// The object whose `ITfContextOwnerCompositionSink` is `this`.
///
/// # Safety
/// `this` is the address of the sink's slot of an object [`new`] made, held through `'a`.
unsafe fn composition_object<'a>(this: *mut c_void) -> &'a StoreObject {
    // SAFETY: the caller's duty: the slot is `offset_of!` into the object, which starts there.
    unsafe {
        &*this
            .byte_sub(offset_of!(StoreObject, composition))
            .cast::<StoreObject>()
    }
}

/// The interface of `object` that `iid` names, with a reference of its own, or `E_NOINTERFACE`.
///
/// # Safety
/// `iid` may be read and `found` written, when not null; `object` is held.
unsafe fn query(object: &StoreObject, iid: *const GUID, found: *mut *mut c_void) -> HRESULT {
    if iid.is_null() || found.is_null() {
        return E_POINTER;
    }
    // SAFETY: neither is null, so the one may be read and the other written (the caller's duty).
    unsafe {
        let iid = *iid;
        let interface: *const c_void = if iid == IUnknown::IID || iid == ITextStoreACP::IID {
            ptr::from_ref(&object.store).cast()
        } else if iid == ITfContextOwnerCompositionSink::IID {
            ptr::from_ref(&object.composition).cast()
        } else {
            found.write(ptr::null_mut());
            return E_NOINTERFACE;
        };
        object.references.fetch_add(1, Ordering::Relaxed);
        found.write(interface.cast_mut());
    }
    S_OK
}

/// One reference fewer; the last frees the object.
///
/// # Safety
/// `block` is the address [`new`] made, of a held object, and the caller gives up one reference.
unsafe fn release(block: *mut StoreObject) -> u32 {
    // SAFETY: the caller's duty: the object is held until the count says otherwise.
    let left = unsafe { &(*block).references }.fetch_sub(1, Ordering::Release) - 1;
    if left == 0 {
        // Every other holder's use of the object is over before it is freed.
        fence(Ordering::Acquire);
        // SAFETY: that was the last reference, so nobody uses the block again, which `new` made
        // with `Box::into_raw`.
        drop(unsafe { Box::from_raw(block) });
    }
    left
}

/// # Safety
/// COM's: `this` is a held object, `iid` may be read and `found` written.
unsafe extern "system" fn store_query_interface(
    this: *mut c_void,
    iid: *const GUID,
    found: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let object = unsafe { store_object(this) };
    // SAFETY: the caller's duty is `query`'s.
    guard_callback(&*object.errors, STORE_ENTRY, E_FAIL_RESULT, || unsafe {
        query(object, iid, found)
    })
}

/// # Safety
/// COM's: `this` is a held object.
unsafe extern "system" fn store_add_ref(this: *mut c_void) -> u32 {
    // SAFETY: the caller's duty. Nothing here panics, so there is no guard.
    let object = unsafe { store_object(this) };
    object
        .references
        .fetch_add(1, Ordering::Relaxed)
        .wrapping_add(1)
}

/// # Safety
/// COM's: `this` is a held object, and the caller gives up one reference.
unsafe extern "system" fn store_release(this: *mut c_void) -> u32 {
    // SAFETY: the caller's duty, which is `release`'s. Dropping the object drops a sink and a log.
    unsafe { release(this.cast()) }
}

/// # Safety
/// As [`store_query_interface`]'s, for the sink's slot.
unsafe extern "system" fn composition_query_interface(
    this: *mut c_void,
    iid: *const GUID,
    found: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let object = unsafe { composition_object(this) };
    // SAFETY: the caller's duty is `query`'s.
    guard_callback(&*object.errors, STORE_ENTRY, E_FAIL_RESULT, || unsafe {
        query(object, iid, found)
    })
}

/// # Safety
/// As [`store_add_ref`]'s, for the sink's slot.
unsafe extern "system" fn composition_add_ref(this: *mut c_void) -> u32 {
    // SAFETY: the caller's duty.
    let object = unsafe { composition_object(this) };
    object
        .references
        .fetch_add(1, Ordering::Relaxed)
        .wrapping_add(1)
}

/// # Safety
/// As [`store_release`]'s, for the sink's slot.
unsafe extern "system" fn composition_release(this: *mut c_void) -> u32 {
    // SAFETY: the caller's duty, which is `release`'s: the sink's slot is `offset_of!` into the
    // block.
    unsafe { release(this.byte_sub(offset_of!(StoreObject, composition)).cast()) }
}

/// # Safety
/// COM's: `this` is a held object; `iid` may be read and `sink` is an interface, when not null.
unsafe extern "system" fn advise_sink(
    this: *mut c_void,
    iid: *const GUID,
    sink: *mut c_void,
    mask: u32,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let object = unsafe { store_object(this) };
    object.guarded(|| {
        if iid.is_null() || sink.is_null() {
            return E_INVALIDARG;
        }
        // SAFETY: not null, so it may be read (the caller's duty).
        if unsafe { *iid } != ITextStoreACPSink::IID {
            return E_INVALIDARG;
        }
        // SAFETY: not null, and an interface the caller holds through the call.
        let Some(given) = (unsafe { IUnknown::from_raw_borrowed(&sink) }) else {
            return E_INVALIDARG;
        };
        let Ok(identity) = given.cast::<IUnknown>() else {
            return E_UNEXPECTED;
        };
        let mut slot = object.sink.borrow_mut();
        match slot.as_mut() {
            Some(kept) if kept.identity == identity => {
                kept.mask = mask;
                S_OK
            }
            Some(_) => CONNECT_E_ADVISELIMIT,
            None => match given.cast::<ITextStoreACPSink>() {
                Ok(acp) => {
                    *slot = Some(Sink {
                        acp,
                        identity,
                        mask,
                    });
                    S_OK
                }
                Err(_) => E_INVALIDARG,
            },
        }
    })
}

/// # Safety
/// COM's: `this` is a held object; `sink` is an interface, when not null.
unsafe extern "system" fn unadvise_sink(this: *mut c_void, sink: *mut c_void) -> HRESULT {
    // SAFETY: the caller's duty.
    let object = unsafe { store_object(this) };
    object.guarded(|| {
        // SAFETY: an interface the caller holds through the call, or null.
        let identity = unsafe { IUnknown::from_raw_borrowed(&sink) }
            .and_then(|given| given.cast::<IUnknown>().ok());
        let taken = {
            let mut slot = object.sink.borrow_mut();
            match (slot.as_ref(), identity) {
                (Some(kept), Some(identity)) if kept.identity == identity => slot.take(),
                _ => None,
            }
        };
        // The sink is released here, with the slot let go of.
        match taken {
            Some(_) => S_OK,
            None => CONNECT_E_NOCONNECTION,
        }
    })
}

/// The window's state and the object, as `RequestLock` grants on the sink.
struct Steps<'a> {
    state: &'a WindowState<Win32Calls>,
    object: &'a StoreObject,
}

impl LockSteps for Steps<'_> {
    fn book<R>(&self, step: impl FnOnce(&mut TextStore, usize) -> R) -> Option<R> {
        self.state.text_store(|core, store| {
            let len = field_len(core, store);
            (step(store, len), false)
        })
    }

    fn granted(&self, lock: Lock) -> i32 {
        let Some((sink, _)) = self.object.sink() else {
            return E_FAIL;
        };
        let flags = match lock {
            Lock::Read => TS_LF_READ,
            Lock::ReadWrite => TS_LF_READWRITE,
        };
        // SAFETY: the sink the framework advised, held by the clone; the lock is held while it
        // runs, as the call says.
        unsafe {
            (Interface::vtable(&sink).OnLockGranted)(sink.as_raw(), TEXT_STORE_LOCK_FLAGS(flags))
        }
        .0
    }

    fn notify(&self, notices: Notices) {
        notify_object(self.object, notices);
    }
}

/// # Safety
/// COM's: `this` is a held object; `session` may be written, when not null.
unsafe extern "system" fn request_lock_method(
    this: *mut c_void,
    flags: u32,
    session: *mut HRESULT,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let object = unsafe { store_object(this) };
    object.method(|state| {
        if session.is_null() {
            return E_INVALIDARG;
        }
        if object.sink.borrow().is_none() {
            return E_FAIL_RESULT;
        }
        let (result, granted) = request_lock(&Steps { state, object }, flags);
        // SAFETY: not null, so it may be written (the caller's duty).
        unsafe { session.write(HRESULT(granted)) };
        HRESULT(result)
    })
}

/// # Safety
/// COM's: `this` is a held object; `status` may be written, when not null.
unsafe extern "system" fn get_status(this: *mut c_void, status: *mut TS_STATUS) -> HRESULT {
    // SAFETY: the caller's duty.
    let object = unsafe { store_object(this) };
    object.method(|state| {
        if status.is_null() {
            return E_INVALIDARG;
        }
        let answer = match on_app(state, |core, store| (methods::status(core, store), false)) {
            Ok(answer) => answer,
            Err(result) => return result,
        };
        // SAFETY: not null, so it may be written (the caller's duty).
        unsafe {
            status.write(TS_STATUS {
                dwDynamicFlags: answer.dynamic,
                dwStaticFlags: answer.fixed,
            });
        }
        S_OK
    })
}

/// # Safety
/// COM's: `this` is a held object; the two results may be written, when not null.
unsafe extern "system" fn query_insert(
    this: *mut c_void,
    start: i32,
    end: i32,
    _count: u32,
    result_start: *mut i32,
    result_end: *mut i32,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let object = unsafe { store_object(this) };
    object.method(|state| {
        if result_start.is_null() || result_end.is_null() {
            return E_INVALIDARG;
        }
        let asked = on_app(state, |core, store| {
            (methods::query_insert(core, store, (start, end)), false)
        });
        match asked {
            Ok(Ok(range)) => {
                // SAFETY: neither is null, so both may be written (the caller's duty).
                unsafe {
                    result_start.write(offset(range.start));
                    result_end.write(offset(range.end));
                }
                S_OK
            }
            Ok(Err(error)) => refused(error),
            Err(result) => result,
        }
    })
}

/// # Safety
/// COM's: `this` is a held object; `fetched` may be written, and `selection` holds `count`
/// selections, when not null.
unsafe extern "system" fn get_selection(
    this: *mut c_void,
    index: u32,
    count: u32,
    selection: *mut TS_SELECTION_ACP,
    fetched: *mut u32,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let object = unsafe { store_object(this) };
    object.method(|state| {
        if fetched.is_null() || (selection.is_null() && count != 0) {
            return E_INVALIDARG;
        }
        let found = match on_app(state, |core, store| {
            (methods::selection(core, store, index, count), false)
        }) {
            Ok(Ok(found)) => found,
            Ok(Err(error)) => return refused(error),
            Err(result) => return result,
        };
        // SAFETY: `fetched` is not null; a selection is written only with `count` above 0, so
        // `selection` is not null and holds one.
        unsafe {
            match found {
                Some(found) => {
                    selection.write(TS_SELECTION_ACP {
                        acpStart: offset(found.range.start),
                        acpEnd: offset(found.range.end),
                        style: TS_SELECTIONSTYLE {
                            ase: TsActiveSelEnd(found.active_end),
                            fInterimChar: BOOL(0),
                        },
                    });
                    fetched.write(1);
                }
                None => fetched.write(0),
            }
        }
        S_OK
    })
}

/// # Safety
/// COM's: `this` is a held object; `selection` holds `count` selections, when not null.
unsafe extern "system" fn set_selection(
    this: *mut c_void,
    count: u32,
    selection: *const TS_SELECTION_ACP,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let object = unsafe { store_object(this) };
    object.method(|state| {
        if selection.is_null() || count == 0 {
            return E_INVALIDARG;
        }
        // SAFETY: not null, and it holds `count` selections, at least one (the caller's duty).
        let first = unsafe { selection.read() };
        let ends = (first.acpStart, first.acpEnd);
        let set = on_app(state, |core, store| {
            match methods::set_selection(core, store, count, ends, first.style.ase.0) {
                Ok(wanted) => (Ok(()), wanted),
                Err(error) => (Err(error), false),
            }
        });
        match set {
            Ok(Ok(())) => S_OK,
            Ok(Err(error)) => refused(error),
            Err(result) => result,
        }
    })
}

/// The pointers `GetText` writes through, checked: the counts and the next place may not be null,
/// and a buffer is null only with no room.
struct TextOut {
    plain: *mut u16,
    plain_room: u32,
    plain_count: *mut u32,
    runs: *mut TS_RUNINFO,
    runs_room: u32,
    runs_count: *mut u32,
    next: *mut i32,
}

impl TextOut {
    fn is_valid(&self) -> bool {
        !(self.plain_count.is_null()
            || self.runs_count.is_null()
            || self.next.is_null()
            || (self.plain.is_null() && self.plain_room != 0)
            || (self.runs.is_null() && self.runs_room != 0))
    }

    /// The caller's buffer, as far as one read fills it: none when it has no room.
    ///
    /// # Safety
    /// `plain` holds `plain_room` units, when not null (the interface's duty).
    unsafe fn buffer<'a>(&self) -> &'a mut [u16] {
        let room = usize::try_from(self.plain_room)
            .unwrap_or(usize::MAX)
            .min(MAX_TEXT_READ_UNITS);
        if self.plain.is_null() || room == 0 {
            return &mut [];
        }
        // SAFETY: the caller's duty; `room` is at most `plain_room`.
        unsafe { slice::from_raw_parts_mut(self.plain, room) }
    }

    /// Writes what one read did, from `start`.
    ///
    /// # Safety
    /// [`TextOut::is_valid`] holds, and each pointer may be written.
    unsafe fn write(&self, start: usize, copied: usize, next: usize) {
        let run = u32::try_from(next.saturating_sub(start)).unwrap_or(u32::MAX);
        // SAFETY: the caller's duty; `runs` is written only with room for one.
        unsafe {
            self.plain_count
                .write(u32::try_from(copied).unwrap_or(u32::MAX));
            if run != 0 && self.runs_room != 0 {
                self.runs.write(TS_RUNINFO {
                    uCount: run,
                    r#type: TS_RT_PLAIN,
                });
                self.runs_count.write(1);
            } else {
                self.runs_count.write(0);
            }
            self.next.write(offset(next));
        }
    }
}

/// # Safety
/// COM's: `this` is a held object; each pointer is null or may be written, a buffer as far as
/// its room.
unsafe extern "system" fn get_text(
    this: *mut c_void,
    start: i32,
    end: i32,
    plain: *mut u16,
    plain_room: u32,
    plain_count: *mut u32,
    runs: *mut TS_RUNINFO,
    runs_room: u32,
    runs_count: *mut u32,
    next: *mut i32,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let object = unsafe { store_object(this) };
    let out = TextOut {
        plain,
        plain_room,
        plain_count,
        runs,
        runs_room,
        runs_count,
        next,
    };
    object.method(|state| {
        if !out.is_valid() {
            return E_INVALIDARG;
        }
        // SAFETY: the caller's duty, `buffer`'s.
        let into = unsafe { out.buffer() };
        let read = on_app(state, |core, store| {
            (methods::text(core, store, (start, end), into), false)
        });
        match read {
            Ok(Ok(read)) => {
                // A read that succeeded started at `start`, a place in the text.
                let from = usize::try_from(start).unwrap_or(0);
                // SAFETY: checked above, and the caller's duty.
                unsafe { out.write(from, read.copied, read.next) };
                S_OK
            }
            Ok(Err(error)) => refused(error),
            Err(result) => result,
        }
    })
}

/// The text a caller hands over, `len` units at `text`: refused past [`MAX_TEXT_UNITS`] before
/// it is looked at, and a null address with units.
///
/// # Safety
/// `text` holds `len` units, when not null (the interface's duty).
unsafe fn given_text<'a>(text: *const u16, len: u32) -> Option<&'a [u16]> {
    let len = usize::try_from(len)
        .ok()
        .filter(|&len| len <= MAX_TEXT_UNITS)?;
    match (text.is_null(), len) {
        (_, 0) => Some(&[]),
        (true, _) => None,
        // SAFETY: the caller's duty.
        (false, len) => Some(unsafe { slice::from_raw_parts(text, len) }),
    }
}

/// `change` as `TS_TEXTCHANGE`.
fn text_change(change: TextChange) -> TS_TEXTCHANGE {
    TS_TEXTCHANGE {
        acpStart: offset(change.start),
        acpOldEnd: offset(change.old_end),
        acpNewEnd: offset(change.new_end),
    }
}

/// The change is written only when `pChange` is given: the interface's page does not say that
/// the framework always gives it, and a refusal here would fail the text service's `SetText`.
///
/// # Safety
/// COM's: `this` is a held object; `text` holds `len` units and `change` may be written, when
/// not null.
unsafe extern "system" fn set_text(
    this: *mut c_void,
    flags: u32,
    start: i32,
    end: i32,
    text: *const u16,
    len: u32,
    change: *mut TS_TEXTCHANGE,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let object = unsafe { store_object(this) };
    object.method(|state| {
        // SAFETY: the caller's duty is `given_text`'s.
        let units = unsafe { given_text(text, len) };
        let (Some(units), 0) = (units, flags & !TS_ST_CORRECTION) else {
            return E_INVALIDARG;
        };
        let done = on_app(state, |core, store| {
            match methods::set_text(core, store, (start, end), units) {
                Ok((taken, wanted)) => (Ok(taken), wanted),
                Err(error) => (Err(error), false),
            }
        });
        match done {
            Ok(Ok(taken)) => {
                if !change.is_null() {
                    // SAFETY: not null, so it may be written (the caller's duty).
                    unsafe { change.write(text_change(taken)) };
                }
                S_OK
            }
            Ok(Err(error)) => refused(error),
            Err(result) => result,
        }
    })
}

/// # Safety
/// COM's: `this` is a held object; `text` holds `len` units, and each result may be written,
/// when not null.
unsafe extern "system" fn insert_text_at_selection(
    this: *mut c_void,
    flags: u32,
    text: *const u16,
    len: u32,
    start: *mut i32,
    end: *mut i32,
    change: *mut TS_TEXTCHANGE,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let object = unsafe { store_object(this) };
    object.method(|state| {
        // SAFETY: the caller's duty is `given_text`'s.
        let Some(units) = (unsafe { given_text(text, len) }) else {
            return E_INVALIDARG;
        };
        let done = on_app(state, |core, store| {
            match methods::insert_at_selection(core, store, flags, units) {
                Ok((inserted, wanted)) => (Ok(inserted), wanted),
                Err(error) => (Err(error), false),
            }
        });
        let inserted = match done {
            Ok(Ok(inserted)) => inserted,
            Ok(Err(error)) => return refused(error),
            Err(result) => return result,
        };
        // SAFETY: each is written only when not null (the caller's duty).
        unsafe {
            if !start.is_null() {
                start.write(offset(inserted.range.start));
            }
            if !end.is_null() {
                end.write(offset(inserted.range.end));
            }
            if let (Some(taken), false) = (inserted.change, change.is_null()) {
                change.write(text_change(taken));
            }
        }
        S_OK
    })
}

/// No formatted text: the store holds plain text only.
extern "system" fn get_formatted_text(
    _this: *mut c_void,
    _start: i32,
    _end: i32,
    _object: *mut *mut c_void,
) -> HRESULT {
    E_NOTIMPL
}

/// No embedded object.
extern "system" fn get_embedded(
    _this: *mut c_void,
    _position: i32,
    _service: *const GUID,
    _iid: *const GUID,
    _object: *mut *mut c_void,
) -> HRESULT {
    E_NOTIMPL
}

/// # Safety
/// COM's: `insertable` may be written, when not null.
unsafe extern "system" fn query_insert_embedded(
    _this: *mut c_void,
    _service: *const GUID,
    _format: *const c_void,
    insertable: *mut BOOL,
) -> HRESULT {
    if insertable.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: not null, so it may be written (the caller's duty).
    unsafe { insertable.write(BOOL(0)) };
    S_OK
}

extern "system" fn insert_embedded(
    _this: *mut c_void,
    _flags: u32,
    _start: i32,
    _end: i32,
    _object: *mut c_void,
    _change: *mut TS_TEXTCHANGE,
) -> HRESULT {
    E_NOTIMPL
}

extern "system" fn insert_embedded_at_selection(
    _this: *mut c_void,
    _flags: u32,
    _object: *mut c_void,
    _start: *mut i32,
    _end: *mut i32,
    _change: *mut TS_TEXTCHANGE,
) -> HRESULT {
    E_NOTIMPL
}

/// No attribute is supported: the input scope is the window's (`SetInputScope`).
extern "system" fn request_supported_attrs(
    _this: *mut c_void,
    _flags: u32,
    _count: u32,
    _filter: *const GUID,
) -> HRESULT {
    S_OK
}

extern "system" fn request_attrs_at_position(
    _this: *mut c_void,
    _position: i32,
    _count: u32,
    _filter: *const GUID,
    _flags: u32,
) -> HRESULT {
    S_OK
}

extern "system" fn request_attrs_transitioning_at_position(
    _this: *mut c_void,
    _position: i32,
    _count: u32,
    _filter: *const GUID,
    _flags: u32,
) -> HRESULT {
    S_OK
}

/// # Safety
/// COM's: each result may be written, when not null.
unsafe extern "system" fn find_next_attr_transition(
    _this: *mut c_void,
    _start: i32,
    halt: i32,
    _count: u32,
    _filter: *const GUID,
    _flags: u32,
    next: *mut i32,
    found: *mut BOOL,
    found_offset: *mut i32,
) -> HRESULT {
    if next.is_null() || found.is_null() || found_offset.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: none is null, so each may be written (the caller's duty). No attribute changes.
    unsafe {
        next.write(halt);
        found.write(BOOL(0));
        found_offset.write(0);
    }
    S_OK
}

/// # Safety
/// COM's: `fetched` may be written, when not null.
unsafe extern "system" fn retrieve_requested_attrs(
    _this: *mut c_void,
    _count: u32,
    _values: *mut c_void,
    fetched: *mut u32,
) -> HRESULT {
    if fetched.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: not null, so it may be written (the caller's duty). No value is.
    unsafe { fetched.write(0) };
    S_OK
}

/// # Safety
/// COM's: `this` is a held object; `end` may be written, when not null.
unsafe extern "system" fn get_end_acp(this: *mut c_void, end: *mut i32) -> HRESULT {
    // SAFETY: the caller's duty.
    let object = unsafe { store_object(this) };
    object.method(|state| {
        if end.is_null() {
            return E_INVALIDARG;
        }
        match on_app(state, |core, store| (methods::end(core, store), false)) {
            Ok(Ok(len)) => {
                // SAFETY: not null, so it may be written (the caller's duty).
                unsafe { end.write(offset(len)) };
                S_OK
            }
            Ok(Err(error)) => refused(error),
            Err(result) => result,
        }
    })
}

/// # Safety
/// COM's: `view` may be written, when not null.
unsafe extern "system" fn get_active_view(_this: *mut c_void, view: *mut u32) -> HRESULT {
    if view.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: not null, so it may be written (the caller's duty).
    unsafe { view.write(VIEW) };
    S_OK
}

/// # Safety
/// COM's: `this` is a held object; `point` may be read and `found` written, when not null.
unsafe extern "system" fn get_acp_from_point(
    this: *mut c_void,
    _view: u32,
    point: *const POINT,
    _flags: u32,
    found: *mut i32,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let object = unsafe { store_object(this) };
    object.method(|state| {
        if point.is_null() || found.is_null() {
            return E_INVALIDARG;
        }
        // SAFETY: not null, so it may be read (the caller's duty).
        let point = unsafe { point.read() };
        let Some(corner) = client_origin(object.hwnd) else {
            return refused(StoreError::NoLayout);
        };
        let at = client_point(
            ScreenPoint {
                x_px: point.x,
                y_px: point.y,
            },
            corner,
        );
        match on_app(state, |core, store| {
            (methods::offset_at(core, store, at), false)
        }) {
            Ok(Ok(place)) => {
                // SAFETY: not null, so it may be written (the caller's duty).
                unsafe { found.write(offset(place)) };
                S_OK
            }
            Ok(Err(error)) => refused(error),
            Err(result) => result,
        }
    })
}

/// # Safety
/// COM's: `this` is a held object; `rect` and `clipped` may be written, when not null.
unsafe extern "system" fn get_text_ext(
    this: *mut c_void,
    _view: u32,
    start: i32,
    end: i32,
    rect: *mut RECT,
    clipped: *mut BOOL,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let object = unsafe { store_object(this) };
    object.method(|state| {
        if rect.is_null() || clipped.is_null() {
            return E_INVALIDARG;
        }
        let boxed = match on_app(state, |core, store| {
            (methods::text_box(core, store, (start, end)), false)
        }) {
            Ok(Ok(boxed)) => boxed,
            Ok(Err(error)) => return refused(error),
            Err(result) => return result,
        };
        let Some(corner) = client_origin(object.hwnd) else {
            return refused(StoreError::NoLayout);
        };
        let [left, top, right, bottom] = screen_rect(boxed, corner);
        // SAFETY: neither is null, so both may be written (the caller's duty).
        unsafe {
            rect.write(RECT {
                left,
                top,
                right,
                bottom,
            });
            clipped.write(BOOL(0));
        }
        S_OK
    })
}

/// # Safety
/// COM's: `this` is a held object; `rect` may be written, when not null.
unsafe extern "system" fn get_screen_ext(
    this: *mut c_void,
    _view: u32,
    rect: *mut RECT,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let object = unsafe { store_object(this) };
    object.guarded(|| {
        if rect.is_null() {
            return E_INVALIDARG;
        }
        let mut area = RECT::default();
        // SAFETY: `area` takes the four numbers; a window that is gone is refused.
        let read = unsafe { GetClientRect(object.hwnd, &mut area) };
        let (Ok(()), Some(corner)) = (read, client_origin(object.hwnd)) else {
            return E_FAIL_RESULT;
        };
        // SAFETY: not null, so it may be written (the caller's duty).
        unsafe {
            rect.write(RECT {
                left: corner.x_px,
                top: corner.y_px,
                right: corner.x_px.saturating_add(area.right),
                bottom: corner.y_px.saturating_add(area.bottom),
            });
        }
        S_OK
    })
}

/// # Safety
/// COM's: `this` is a held object; `window` may be written, when not null.
unsafe extern "system" fn get_wnd(this: *mut c_void, _view: u32, window: *mut HWND) -> HRESULT {
    // SAFETY: the caller's duty.
    let object = unsafe { store_object(this) };
    if window.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: not null, so it may be written (the caller's duty).
    unsafe { window.write(object.hwnd) };
    S_OK
}

/// The start and the length of `range` (`ITfRangeACP::GetExtent`), which needs no edit cookie;
/// `None` when it cannot be read.
fn range_extent(range: &ITfRange) -> Option<(i32, i32)> {
    let range = range.cast::<ITfRangeACP>().ok()?;
    let (mut start, mut count) = (0, 0);
    // SAFETY: both places may be written.
    unsafe { range.GetExtent(&mut start, &mut count) }.ok()?;
    Some((start, count))
}

/// The extent of the composition `view` covers; `None` when it cannot be read.
///
/// # Safety
/// `view` is null or an interface the caller holds through the call.
unsafe fn view_extent(view: *mut c_void) -> Option<(i32, i32)> {
    // SAFETY: the caller's duty.
    let view = unsafe { ITfCompositionView::from_raw_borrowed(&view) }?;
    // SAFETY: a composition view the framework holds.
    let range = unsafe { view.GetRange() }.ok()?;
    range_extent(&range)
}

/// # Safety
/// COM's: `this` is the sink's slot of a held object; `view` is an interface and `allowed` may be
/// written, when not null.
unsafe extern "system" fn on_start_composition(
    this: *mut c_void,
    view: *mut c_void,
    allowed: *mut BOOL,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let object = unsafe { composition_object(this) };
    object.method(|state| {
        if allowed.is_null() {
            return E_INVALIDARG;
        }
        // The framework's calls come first, with nothing of the app borrowed.
        // SAFETY: the caller's duty.
        let extent = unsafe { view_extent(view) };
        let started = on_app(state, |core, store| {
            methods::composition_started(core, store, extent)
        });
        // SAFETY: not null, so it may be written (the caller's duty).
        unsafe { allowed.write(BOOL::from(started.unwrap_or(false))) };
        S_OK
    })
}

/// # Safety
/// COM's: `this` is the sink's slot of a held object; `range` is null or an interface.
unsafe extern "system" fn on_update_composition(
    this: *mut c_void,
    _view: *mut c_void,
    range: *mut c_void,
) -> HRESULT {
    // SAFETY: the caller's duty.
    let object = unsafe { composition_object(this) };
    object.method(|state| {
        // SAFETY: the caller's duty.
        let extent = unsafe { ITfRange::from_raw_borrowed(&range) }.and_then(range_extent);
        match on_app(state, |core, store| {
            ((), methods::composition_updated(core, store, extent))
        }) {
            Ok(()) => S_OK,
            Err(result) => result,
        }
    })
}

/// # Safety
/// COM's: `this` is the sink's slot of a held object.
unsafe extern "system" fn on_end_composition(this: *mut c_void, _view: *mut c_void) -> HRESULT {
    // SAFETY: the caller's duty.
    let object = unsafe { composition_object(this) };
    object.method(|state| {
        match on_app(state, |core, store| {
            ((), methods::composition_ended(core, store))
        }) {
            Ok(()) => S_OK,
            Err(result) => result,
        }
    })
}
