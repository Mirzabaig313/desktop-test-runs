//! The text store as the COM object that TSF calls: `ITextStoreACP` and
//! `ITfContextOwnerCompositionSink`, written by hand like the one in `fonts/probe_text.rs`.
//!
//! `ITextStoreACP`'s method table is declared here. The `windows` crate's type has a private field
//! unless two more of its features are on, which only the attribute methods need. The object starts
//! with the two tables, so the second interface's address is one pointer after the object's.
//!
//! The object holds no text. A method finds the window's state through the window's handle and runs
//! inside its guard, since a panic must not unwind into TSF. It checks the pointers and counts it
//! is given and then calls its function in `crate::tsf::methods`.
//!
//! TSF's sink can call the store back, so no borrow of the object is held while it is called.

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
use crate::tsf_map::lock::{Lock, Notices, TS_LF_READ, TS_LF_READWRITE};
use crate::tsf_map::{StoreError, TextChange};
use crate::window::state::WindowState;
use crate::window::win32::{Win32Calls, state_of};

/// `TsViewCookie` of the store's only view.
const VIEW: u32 = 1;

/// `SetText`: the text corrects what was there.
const TS_ST_CORRECTION: u32 = 0x1;

/// From `olectl.h`: another sink is advised already, or the given one is not.
const CONNECT_E_ADVISELIMIT: HRESULT = HRESULT(0x8004_0201_u32.cast_signed());
const CONNECT_E_NOCONNECTION: HRESULT = HRESULT(0x8004_0200_u32.cast_signed());

/// The methods called since the process started, for the machine tests.
#[cfg(test)]
pub(crate) static STORE_CALLS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// The line of a method and its result when that is not `S_OK`, so a failed machine test shows
/// which method refused.
#[cfg(test)]
pub(crate) static STORE_REFUSALS: std::sync::Mutex<Vec<(u32, i32)>> =
    std::sync::Mutex::new(Vec::new());

#[cfg(test)]
fn note_refusal(at: &std::panic::Location<'_>, result: HRESULT) {
    if result != S_OK {
        let mut refusals = STORE_REFUSALS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        refusals.push((at.line(), result.0));
    }
}

/// `ITextStoreACP`'s methods in the order of `textstor.h`.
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

// No slot is missing.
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

/// `identity` is the sink's `IUnknown`, by which COM compares objects. `mask` has the changes it
/// asked for.
struct Sink {
    acp: ITextStoreACPSink,
    identity: IUnknown,
    mask: u32,
}

#[repr(C)]
struct StoreObject {
    /// Has to be first: the object's address is its `ITextStoreACP`.
    store: &'static StoreTable,
    /// The address of this field is the `ITfContextOwnerCompositionSink`.
    composition: &'static ITfContextOwnerCompositionSink_Vtbl,
    references: AtomicU32,
    hwnd: HWND,
    sink: RefCell<Option<Sink>>,
    errors: Log,
}

/// `errors` gets a panic's line while the window has no state.
pub(crate) fn new(hwnd: HWND, errors: Log) -> IUnknown {
    let object = Box::new(StoreObject {
        store: &STORE_METHODS,
        composition: &COMPOSITION_METHODS,
        references: AtomicU32::new(1),
        hwnd,
        sink: RefCell::new(None),
        errors,
    });
    // SAFETY: the block starts with a method table whose first three slots are `IUnknown`'s. Its
    // one reference goes to the value made here, whose drop calls `store_release`.
    unsafe { IUnknown::from_raw(Box::into_raw(object).cast()) }
}

/// Tells the sink the app's own changes. `store` has to come from [`new`].
pub(crate) fn notify(store: &IUnknown, notices: Notices) {
    // SAFETY: `new` made the object, and `store` holds it through the call.
    notify_object(unsafe { store_object(store.as_raw()) }, notices);
}

fn notify_object(object: &StoreObject, notices: Notices) {
    let Some((sink, mask)) = object.sink() else {
        return;
    };
    // SAFETY: the clone holds the sink, and the arguments outlive the calls.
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
    /// Clones the sink, so no borrow is held while it is called.
    fn sink(&self) -> Option<(ITextStoreACPSink, u32)> {
        let slot = self.sink.borrow();
        slot.as_ref().map(|sink| (sink.acp.clone(), sink.mask))
    }

    /// Runs a method inside the window's guard. `E_FAIL` when the window has no state, because it
    /// is gone or not made yet.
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

    /// Runs a method that needs no state. It is guarded also when the window has none.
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

/// Saturates, since an offset is an `i32`.
fn offset(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

fn refused(error: StoreError) -> HRESULT {
    HRESULT(error.result_code())
}

/// `E_FAIL` when there is no app to answer.
fn on_app<R>(
    state: &WindowState<Win32Calls>,
    body: impl FnOnce(&mut framebind_host::host::HostCore, &mut TextStore) -> (R, bool),
) -> Result<R, HRESULT> {
    state.text_store(body).ok_or(E_FAIL_RESULT)
}

/// The object whose `ITextStoreACP` is `this`.
///
/// # Safety
/// `this` was made by [`new`] and is held for `'a`, as COM asks of a caller.
unsafe fn store_object<'a>(this: *mut c_void) -> &'a StoreObject {
    // SAFETY: the caller upholds the contract. Only the count, which is atomic, and the sink's
    // `RefCell`, which one thread uses, ever change.
    unsafe { &*this.cast::<StoreObject>() }
}

/// The object whose `ITfContextOwnerCompositionSink` is `this`.
///
/// # Safety
/// `this` is the address of the `composition` field of an object that [`new`] made and that is held
/// for `'a`.
unsafe fn composition_object<'a>(this: *mut c_void) -> &'a StoreObject {
    // SAFETY: the caller upholds the contract, so the object starts `offset_of!` bytes before
    // `this`.
    unsafe {
        &*this
            .byte_sub(offset_of!(StoreObject, composition))
            .cast::<StoreObject>()
    }
}

/// `QueryInterface` for both interfaces.
///
/// # Safety
/// `iid` is null or valid for reads, and `found` null or valid for writes.
unsafe fn query(object: &StoreObject, iid: *const GUID, found: *mut *mut c_void) -> HRESULT {
    if iid.is_null() || found.is_null() {
        return E_POINTER;
    }
    // SAFETY: neither is null, so `iid` is valid for reads and `found` for writes.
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

/// Gives up one reference. The last one frees the object.
///
/// # Safety
/// `block` was made by [`new`] and is held, and the caller gives up one reference.
unsafe fn release(block: *mut StoreObject) -> u32 {
    // SAFETY: the caller holds the object until the count says otherwise.
    let left = unsafe { &(*block).references }
        .fetch_sub(1, Ordering::Release)
        .wrapping_sub(1);
    if left == 0 {
        // Orders every other holder's use of the object before the free.
        fence(Ordering::Acquire);
        // SAFETY: that was the last reference, and `new` made the block with `Box::into_raw`.
        drop(unsafe { Box::from_raw(block) });
    }
    left
}

/// # Safety
/// `this` is a held object. `iid` is null or valid for reads, and `found` null or valid for writes.
unsafe extern "system" fn store_query_interface(
    this: *mut c_void,
    iid: *const GUID,
    found: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let object = unsafe { store_object(this) };
    // SAFETY: `query` asks the same of `iid` and `found` as this method.
    guard_callback(&*object.errors, STORE_ENTRY, E_FAIL_RESULT, || unsafe {
        query(object, iid, found)
    })
}

/// # Safety
/// `this` is a held object.
unsafe extern "system" fn store_add_ref(this: *mut c_void) -> u32 {
    // SAFETY: the caller upholds the contract. Nothing here panics, so there is no guard.
    let object = unsafe { store_object(this) };
    object
        .references
        .fetch_add(1, Ordering::Relaxed)
        .wrapping_add(1)
}

/// # Safety
/// `this` is a held object, and the caller gives up one reference.
unsafe extern "system" fn store_release(this: *mut c_void) -> u32 {
    // SAFETY: `release` asks the same as this method.
    unsafe { release(this.cast()) }
}

/// # Safety
/// As for [`store_query_interface`], with `this` as the `composition` field's address.
unsafe extern "system" fn composition_query_interface(
    this: *mut c_void,
    iid: *const GUID,
    found: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let object = unsafe { composition_object(this) };
    // SAFETY: `query` asks the same of `iid` and `found` as this method.
    guard_callback(&*object.errors, STORE_ENTRY, E_FAIL_RESULT, || unsafe {
        query(object, iid, found)
    })
}

/// # Safety
/// As for [`store_add_ref`], with `this` as the `composition` field's address.
unsafe extern "system" fn composition_add_ref(this: *mut c_void) -> u32 {
    // SAFETY: the caller upholds the contract.
    let object = unsafe { composition_object(this) };
    object
        .references
        .fetch_add(1, Ordering::Relaxed)
        .wrapping_add(1)
}

/// # Safety
/// As for [`store_release`], with `this` as the `composition` field's address.
unsafe extern "system" fn composition_release(this: *mut c_void) -> u32 {
    // SAFETY: the caller upholds the contract, so the object starts `offset_of!` bytes before
    // `this`.
    unsafe { release(this.byte_sub(offset_of!(StoreObject, composition)).cast()) }
}

/// # Safety
/// `this` is a held object. `iid` is null or valid for reads, and `sink` is null or an interface
/// held for the call.
unsafe extern "system" fn advise_sink(
    this: *mut c_void,
    iid: *const GUID,
    sink: *mut c_void,
    mask: u32,
) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let object = unsafe { store_object(this) };
    object.guarded(|| {
        if iid.is_null() || sink.is_null() {
            return E_INVALIDARG;
        }
        // SAFETY: not null, so it is valid for reads.
        if unsafe { *iid } != ITextStoreACPSink::IID {
            return E_INVALIDARG;
        }
        // SAFETY: not null, so it is an interface that the caller holds through the call.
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
/// `this` is a held object, and `sink` is null or an interface held for the call.
unsafe extern "system" fn unadvise_sink(this: *mut c_void, sink: *mut c_void) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let object = unsafe { store_object(this) };
    object.guarded(|| {
        // SAFETY: null, or an interface that the caller holds through the call.
        let identity = unsafe { IUnknown::from_raw_borrowed(&sink) }
            .and_then(|given| given.cast::<IUnknown>().ok());
        let taken = {
            let mut slot = object.sink.borrow_mut();
            match (slot.as_ref(), identity) {
                (Some(kept), Some(identity)) if kept.identity == identity => slot.take(),
                _ => None,
            }
        };
        // The sink is released here, after the borrow has ended.
        match taken {
            Some(_) => S_OK,
            None => CONNECT_E_NOCONNECTION,
        }
    })
}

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
        // SAFETY: the clone holds the sink, and the store's lock is held while the call runs.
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
/// `this` is a held object, and `session` is null or valid for writes.
unsafe extern "system" fn request_lock_method(
    this: *mut c_void,
    flags: u32,
    session: *mut HRESULT,
) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let object = unsafe { store_object(this) };
    object.method(|state| {
        if session.is_null() {
            return E_INVALIDARG;
        }
        if object.sink.borrow().is_none() {
            return E_FAIL_RESULT;
        }
        let (result, granted) = request_lock(&Steps { state, object }, flags);
        // SAFETY: not null, so it is valid for writes.
        unsafe { session.write(HRESULT(granted)) };
        HRESULT(result)
    })
}

/// # Safety
/// `this` is a held object, and `status` is null or valid for writes.
unsafe extern "system" fn get_status(this: *mut c_void, status: *mut TS_STATUS) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let object = unsafe { store_object(this) };
    object.method(|state| {
        if status.is_null() {
            return E_INVALIDARG;
        }
        let answer = match on_app(state, |core, store| (methods::status(core, store), false)) {
            Ok(answer) => answer,
            Err(result) => return result,
        };
        // SAFETY: not null, so it is valid for writes.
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
/// `this` is a held object. Each result is null or valid for writes.
unsafe extern "system" fn query_insert(
    this: *mut c_void,
    start: i32,
    end: i32,
    _count: u32,
    result_start: *mut i32,
    result_end: *mut i32,
) -> HRESULT {
    // SAFETY: the caller upholds the contract.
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
                // SAFETY: neither is null, so both are valid for writes.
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
/// `this` is a held object. `selection` is null or valid for writes of `count` selections, and
/// `fetched` null or valid for writes.
unsafe extern "system" fn get_selection(
    this: *mut c_void,
    index: u32,
    count: u32,
    selection: *mut TS_SELECTION_ACP,
    fetched: *mut u32,
) -> HRESULT {
    // SAFETY: the caller upholds the contract.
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
        // SAFETY: `fetched` is not null. A selection is found only for a `count` above 0, and then
        // `selection` is not null and has room for one.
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
/// `this` is a held object. `selection` is null or valid for reads of `count` selections.
unsafe extern "system" fn set_selection(
    this: *mut c_void,
    count: u32,
    selection: *const TS_SELECTION_ACP,
) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let object = unsafe { store_object(this) };
    object.method(|state| {
        if selection.is_null() || count == 0 {
            return E_INVALIDARG;
        }
        // SAFETY: not null, and it holds at least one selection.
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

/// The places `GetText` writes to.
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

    /// The part of the caller's buffer that one read can fill. Empty when it has no room.
    ///
    /// # Safety
    /// `plain` is null or valid for writes of `plain_room` units.
    unsafe fn buffer<'a>(&self) -> &'a mut [u16] {
        let room = usize::try_from(self.plain_room)
            .unwrap_or(usize::MAX)
            .min(MAX_TEXT_READ_UNITS);
        if self.plain.is_null() || room == 0 {
            return &mut [];
        }
        // SAFETY: the caller upholds the contract, and `room` is at most `plain_room`.
        unsafe { slice::from_raw_parts_mut(self.plain, room) }
    }

    /// Writes the results of a read that began at `start`.
    ///
    /// # Safety
    /// [`TextOut::is_valid`] holds, and every pointer that is not null is valid for writes.
    unsafe fn write(&self, start: usize, copied: usize, next: usize) {
        let run = u32::try_from(next.saturating_sub(start)).unwrap_or(u32::MAX);
        // SAFETY: the caller upholds the contract. `runs` is written only when it has room for one.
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
/// `this` is a held object. Each pointer is null or valid for writes, a buffer for as much as its
/// room.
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
    // SAFETY: the caller upholds the contract.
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
        // SAFETY: `buffer` asks the same of `plain` as this method.
        let into = unsafe { out.buffer() };
        let read = on_app(state, |core, store| {
            (methods::text(core, store, (start, end), into), false)
        });
        match read {
            Ok(Ok(read)) => {
                // The read succeeded, so `start` is not negative.
                let from = usize::try_from(start).unwrap_or(0);
                // SAFETY: `is_valid` was checked above, and the caller upholds the rest.
                unsafe { out.write(from, read.copied, read.next) };
                S_OK
            }
            Ok(Err(error)) => refused(error),
            Err(result) => result,
        }
    })
}

/// The text a caller hands over. `None` when it is longer than [`MAX_TEXT_UNITS`], which is checked
/// before it is read, and for a null address with a length.
///
/// # Safety
/// `text` is null or valid for reads of `len` units.
unsafe fn given_text<'a>(text: *const u16, len: u32) -> Option<&'a [u16]> {
    let len = usize::try_from(len)
        .ok()
        .filter(|&len| len <= MAX_TEXT_UNITS)?;
    match (text.is_null(), len) {
        (_, 0) => Some(&[]),
        (true, _) => None,
        // SAFETY: the caller upholds the contract.
        (false, len) => Some(unsafe { slice::from_raw_parts(text, len) }),
    }
}

fn text_change(change: TextChange) -> TS_TEXTCHANGE {
    TS_TEXTCHANGE {
        acpStart: offset(change.start),
        acpOldEnd: offset(change.old_end),
        acpNewEnd: offset(change.new_end),
    }
}

/// Accepts a null `change`. The documentation does not say that TSF always passes one, and a
/// refusal would fail the text service's edit.
///
/// # Safety
/// `this` is a held object. `text` is null or valid for reads of `len` units, and `change` null or
/// valid for writes.
unsafe extern "system" fn set_text(
    this: *mut c_void,
    flags: u32,
    start: i32,
    end: i32,
    text: *const u16,
    len: u32,
    change: *mut TS_TEXTCHANGE,
) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let object = unsafe { store_object(this) };
    object.method(|state| {
        // SAFETY: `given_text` asks the same of `text` as this method.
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
                    // SAFETY: not null, so it is valid for writes.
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
/// `this` is a held object. `text` is null or valid for reads of `len` units, and each result null
/// or valid for writes.
unsafe extern "system" fn insert_text_at_selection(
    this: *mut c_void,
    flags: u32,
    text: *const u16,
    len: u32,
    start: *mut i32,
    end: *mut i32,
    change: *mut TS_TEXTCHANGE,
) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let object = unsafe { store_object(this) };
    object.method(|state| {
        // SAFETY: `given_text` asks the same of `text` as this method.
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
        // SAFETY: each is written only when it is not null.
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

/// The store has plain text only.
extern "system" fn get_formatted_text(
    _this: *mut c_void,
    _start: i32,
    _end: i32,
    _object: *mut *mut c_void,
) -> HRESULT {
    E_NOTIMPL
}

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
/// `insertable` is null or valid for writes.
unsafe extern "system" fn query_insert_embedded(
    _this: *mut c_void,
    _service: *const GUID,
    _format: *const c_void,
    insertable: *mut BOOL,
) -> HRESULT {
    if insertable.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: not null, so it is valid for writes.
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

/// No attribute is supported. The window has its input scope from `SetInputScope`.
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
/// Each result is null or valid for writes.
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
    // SAFETY: none is null, so all are valid for writes.
    unsafe {
        next.write(halt);
        found.write(BOOL(0));
        found_offset.write(0);
    }
    S_OK
}

/// # Safety
/// `fetched` is null or valid for writes.
unsafe extern "system" fn retrieve_requested_attrs(
    _this: *mut c_void,
    _count: u32,
    _values: *mut c_void,
    fetched: *mut u32,
) -> HRESULT {
    if fetched.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: not null, so it is valid for writes.
    unsafe { fetched.write(0) };
    S_OK
}

/// # Safety
/// `this` is a held object, and `end` is null or valid for writes.
unsafe extern "system" fn get_end_acp(this: *mut c_void, end: *mut i32) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let object = unsafe { store_object(this) };
    object.method(|state| {
        if end.is_null() {
            return E_INVALIDARG;
        }
        match on_app(state, |core, store| (methods::end(core, store), false)) {
            Ok(Ok(len)) => {
                // SAFETY: not null, so it is valid for writes.
                unsafe { end.write(offset(len)) };
                S_OK
            }
            Ok(Err(error)) => refused(error),
            Err(result) => result,
        }
    })
}

/// # Safety
/// `view` is null or valid for writes.
unsafe extern "system" fn get_active_view(_this: *mut c_void, view: *mut u32) -> HRESULT {
    if view.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: not null, so it is valid for writes.
    unsafe { view.write(VIEW) };
    S_OK
}

/// # Safety
/// `this` is a held object. `point` is null or valid for reads, and `found` null or valid for
/// writes.
unsafe extern "system" fn get_acp_from_point(
    this: *mut c_void,
    _view: u32,
    point: *const POINT,
    _flags: u32,
    found: *mut i32,
) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let object = unsafe { store_object(this) };
    object.method(|state| {
        if point.is_null() || found.is_null() {
            return E_INVALIDARG;
        }
        // SAFETY: not null, so it is valid for reads.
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
                // SAFETY: not null, so it is valid for writes.
                unsafe { found.write(offset(place)) };
                S_OK
            }
            Ok(Err(error)) => refused(error),
            Err(result) => result,
        }
    })
}

/// # Safety
/// `this` is a held object. `rect` and `clipped` are null or valid for writes.
unsafe extern "system" fn get_text_ext(
    this: *mut c_void,
    _view: u32,
    start: i32,
    end: i32,
    rect: *mut RECT,
    clipped: *mut BOOL,
) -> HRESULT {
    // SAFETY: the caller upholds the contract.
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
        // SAFETY: neither is null, so both are valid for writes.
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
/// `this` is a held object, and `rect` is null or valid for writes.
unsafe extern "system" fn get_screen_ext(
    this: *mut c_void,
    _view: u32,
    rect: *mut RECT,
) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let object = unsafe { store_object(this) };
    object.guarded(|| {
        if rect.is_null() {
            return E_INVALIDARG;
        }
        let mut area = RECT::default();
        // SAFETY: `area` outlives the call. A window that is gone is refused.
        let read = unsafe { GetClientRect(object.hwnd, &mut area) };
        let (Ok(()), Some(corner)) = (read, client_origin(object.hwnd)) else {
            return E_FAIL_RESULT;
        };
        // SAFETY: not null, so it is valid for writes.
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
/// `this` is a held object, and `window` is null or valid for writes.
unsafe extern "system" fn get_wnd(this: *mut c_void, _view: u32, window: *mut HWND) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let object = unsafe { store_object(this) };
    if window.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: not null, so it is valid for writes.
    unsafe { window.write(object.hwnd) };
    S_OK
}

/// The start and length of `range`. Unlike most of TSF's calls on a range, `GetExtent` needs no
/// edit cookie.
fn range_extent(range: &ITfRange) -> Option<(i32, i32)> {
    let range = range.cast::<ITfRangeACP>().ok()?;
    let (mut start, mut count) = (0, 0);
    // SAFETY: both results outlive the call.
    unsafe { range.GetExtent(&mut start, &mut count) }.ok()?;
    Some((start, count))
}

/// The start and length of the composition `view`.
///
/// # Safety
/// `view` is null or an interface that is held for the call.
unsafe fn view_extent(view: *mut c_void) -> Option<(i32, i32)> {
    // SAFETY: the caller upholds the contract.
    let view = unsafe { ITfCompositionView::from_raw_borrowed(&view) }?;
    // SAFETY: `view` is held for the call.
    let range = unsafe { view.GetRange() }.ok()?;
    range_extent(&range)
}

/// # Safety
/// `this` is the `composition` field's address in a held object. `view` is null or an interface
/// held for the call, and `allowed` null or valid for writes.
unsafe extern "system" fn on_start_composition(
    this: *mut c_void,
    view: *mut c_void,
    allowed: *mut BOOL,
) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let object = unsafe { composition_object(this) };
    object.method(|state| {
        if allowed.is_null() {
            return E_INVALIDARG;
        }
        // Asks TSF before the app is borrowed.
        // SAFETY: `view_extent` asks the same of `view` as this method.
        let extent = unsafe { view_extent(view) };
        let started = on_app(state, |core, store| {
            methods::composition_started(core, store, extent)
        });
        // SAFETY: not null, so it is valid for writes.
        unsafe { allowed.write(BOOL::from(started.unwrap_or(false))) };
        S_OK
    })
}

/// # Safety
/// `this` is the `composition` field's address in a held object, and `range` is null or an
/// interface held for the call.
unsafe extern "system" fn on_update_composition(
    this: *mut c_void,
    _view: *mut c_void,
    range: *mut c_void,
) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let object = unsafe { composition_object(this) };
    object.method(|state| {
        // SAFETY: the caller upholds the contract.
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
/// `this` is the `composition` field's address in a held object.
unsafe extern "system" fn on_end_composition(this: *mut c_void, _view: *mut c_void) -> HRESULT {
    // SAFETY: the caller upholds the contract.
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
