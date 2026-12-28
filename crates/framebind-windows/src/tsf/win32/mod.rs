//! The window's side of the Text Services Framework (TSF): the thread manager, the document
//! managers, the keystroke manager and the input scope.
//!
//! The window's focus is associated with one of two document managers. The first has a context over
//! the store. The second has a context without a text store, so TSF has something to focus that no
//! text service can read or write through. That context is also marked as closed to the keyboard,
//! which turns the input methods off while it has the focus.
//!
//! `AssociateFocus` takes no reference to its document manager, and TSF keeps the store until its
//! context is popped. [`TextServices`] therefore owns both managers and a reference to the store,
//! and `end` undoes the association first. All calls run on the window's thread, which is in a
//! single-threaded apartment.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr;
use std::sync::OnceLock;

use framebind_host::host::Log;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Input::Ime::{HIMC, IACE_DEFAULT, ImmAssociateContextEx};
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::TextServices::{
    CLSID_TF_ThreadMgr, GUID_COMPARTMENT_EMPTYCONTEXT, GUID_COMPARTMENT_KEYBOARD_DISABLED,
    ITfCompartmentMgr, ITfContext, ITfContextOwnerCompositionServices, ITfDocumentMgr,
    ITfKeystrokeMgr, ITfThreadMgr, TF_POPF_ALL,
};
use windows::core::{BOOL, HRESULT, IUnknown, Interface, s, w};

use super::keys::eaten;
use super::{IS_DEFAULT, TextServicesPort, TsfFocus};
use crate::tsf_map::lock::Notices;

pub(crate) mod object;

/// TSF did not start, so the window gets typed characters only, from an older input method too.
const NO_TEXT_SERVICES_LINE: &str = "limit=text_services";

/// `inputscope.h`. The Win32 metadata does not have it.
type SetInputScope = unsafe extern "system" fn(HWND, i32) -> HRESULT;

/// The keys offered since the process started, for the machine tests.
#[cfg(test)]
pub(crate) static KEYS_OFFERED: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// The results of the calls that move the focus, so a failed machine test shows which one was
/// refused.
#[cfg(test)]
pub(crate) static FOCUS_CALLS: std::sync::Mutex<Vec<(&'static str, i32)>> =
    std::sync::Mutex::new(Vec::new());

#[cfg(test)]
fn note_call(name: &'static str, result: HRESULT) {
    let mut calls = FOCUS_CALLS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    calls.push((name, result.0));
}

#[cfg(test)]
fn answer(result: &windows::core::Result<()>) -> HRESULT {
    result
        .as_ref()
        .map_or_else(windows::core::Error::code, |()| HRESULT(0))
}

pub(crate) struct TextServices {
    hwnd: HWND,
    thread: ITfThreadMgr,
    client: u32,
    field_manager: ITfDocumentMgr,
    empty_manager: ITfDocumentMgr,
    /// Over the store. There is one while a field has the focus.
    context: RefCell<Option<ITfContext>>,
    keys: Option<ITfKeystrokeMgr>,
    /// Our own reference, kept past every context.
    store: IUnknown,
    /// The document manager the window's focus is associated with: the store's (`true`), the empty
    /// one (`false`) or none.
    associated: Cell<Option<bool>>,
    ended: Cell<bool>,
}

impl TextServices {
    /// `hwnd` belongs to this thread, which is in a single-threaded apartment. `None` when TSF
    /// refuses a step.
    pub(crate) fn start(hwnd: HWND, errors: &Log) -> Option<TextServices> {
        let started = Self::make(hwnd, errors);
        if started.is_none() {
            errors(NO_TEXT_SERVICES_LINE);
        }
        started
    }

    fn make(hwnd: HWND, errors: &Log) -> Option<TextServices> {
        // SAFETY: no outer object. The thread is in an apartment (`Apartment` in `start::win32`),
        // which ends after every object here is released.
        let thread: ITfThreadMgr =
            unsafe { CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER) }.ok()?;
        // SAFETY: the thread manager is on its thread. `end` has the matching `Deactivate`.
        let client = unsafe { thread.Activate() }.ok()?;
        let made = (|| {
            // SAFETY: the thread manager is active and on its thread.
            let field_manager = unsafe { thread.CreateDocumentMgr() }.ok()?;
            // SAFETY: as above.
            let empty_manager = unsafe { thread.CreateDocumentMgr() }.ok()?;
            push_empty_context(&empty_manager, client)?;
            Some((field_manager, empty_manager))
        })();
        let Some((field_manager, empty_manager)) = made else {
            // SAFETY: matches the `Activate` above, on the same thread.
            let _ = unsafe { thread.Deactivate() };
            return None;
        };
        Some(TextServices {
            hwnd,
            keys: thread.cast().ok(),
            thread,
            client,
            field_manager,
            empty_manager,
            context: RefCell::new(None),
            store: object::new(hwnd, errors.clone()),
            associated: Cell::new(None),
            ended: Cell::new(false),
        })
    }

    /// Replaces the store's context with a new one. False when TSF refuses it.
    fn fresh_context(&self) -> bool {
        self.pop_context();
        let mut context = None;
        let mut cookie = 0;
        // SAFETY: the client id is from this thread's `Activate`, and both results outlive the
        // call.
        let made = unsafe {
            self.field_manager.CreateContext(
                self.client,
                0,
                Some(&self.store),
                &mut context,
                &mut cookie,
            )
        };
        let Some(context) = made.ok().and(context) else {
            return false;
        };
        // SAFETY: the context was just made by this document manager.
        if unsafe { self.field_manager.Push(Some(&context)) }.is_err() {
            return false;
        }
        self.context.replace(Some(context));
        true
    }

    /// Removes the store's context. TSF then releases the store and ends the compositions in it.
    fn pop_context(&self) {
        if self.context.take().is_some() {
            // SAFETY: the document manager is on its thread.
            let _ = unsafe { self.field_manager.Pop(TF_POPF_ALL) };
        }
    }

    /// Associates the window's focus with a document manager (see `associated`). TSF moves its own
    /// focus only when the window gets the keyboard focus, so it is moved here if the window has
    /// that already. False when TSF refuses.
    fn associate(&self, with: Option<bool>) -> bool {
        let manager = with.map(|field| match field {
            true => &self.field_manager,
            false => &self.empty_manager,
        });
        if self.associated.get() != with {
            let raw = manager.map_or(ptr::null_mut(), Interface::as_raw);
            let mut previous = ptr::null_mut();
            // SAFETY: the window belongs to this thread. `raw` is null or a document manager that
            // this value holds for as long as the association lasts. `previous` outlives the call,
            // and the reference it gets is released below.
            let result = unsafe {
                (Interface::vtable(&self.thread).AssociateFocus)(
                    self.thread.as_raw(),
                    self.hwnd,
                    raw,
                    &mut previous,
                )
            };
            if !previous.is_null() {
                // SAFETY: the reference that `AssociateFocus` returned, taken once.
                drop(unsafe { ITfDocumentMgr::from_raw(previous) });
            }
            #[cfg(test)]
            note_call("associate_focus", result);
            if result.is_err() {
                return false;
            }
            self.associated.set(with);
        }
        // SAFETY: no argument. It reads this thread's focus.
        let focused = unsafe { GetFocus() } == self.hwnd;
        let (Some(manager), true) = (manager, focused) else {
            return true;
        };
        // SAFETY: the document manager is from this thread's active thread manager.
        let set = unsafe { self.thread.SetFocus(Some(manager)) };
        #[cfg(test)]
        note_call("set_focus", answer(&set));
        set.is_ok()
    }

    /// Does nothing when `SetInputScope` is not found.
    fn set_scope(&self, scope: i32) {
        if let Some(set) = set_input_scope() {
            // SAFETY: the window belongs to this thread, and `scope` is an `InputScope`.
            let _ = unsafe { set(self.hwnd, scope) };
        }
    }
}

impl TextServicesPort for TextServices {
    fn leave_field(&self) {
        if !self.ended.get() {
            self.pop_context();
        }
    }

    fn set_focus(&self, focus: TsfFocus, fresh: bool) -> bool {
        if self.ended.get() {
            return false;
        }
        let taken = match focus {
            TsfFocus::Field { .. } => {
                let has_context = self.context.borrow().is_some();
                let context = !(fresh || !has_context) || self.fresh_context();
                context && self.associate(Some(true))
            }
            // The store's context goes even if the association is refused.
            TsfFocus::Secret | TsfFocus::Nothing => {
                self.pop_context();
                self.associate(Some(false))
            }
        };
        self.set_scope(focus.input_scope());
        taken
    }

    fn end_compositions(&self) {
        let context = self.context.borrow().clone();
        let services =
            context.and_then(|context| context.cast::<ITfContextOwnerCompositionServices>().ok());
        if let Some(services) = services {
            // SAFETY: the services are the context's own. Without a named composition the call ends
            // all of them.
            let _ = unsafe { services.TerminateComposition(None) };
        }
    }

    fn notify(&self, notices: Notices) {
        object::notify(&self.store, notices);
    }

    fn key(&self, press: bool, wparam: usize, lparam: isize) -> bool {
        #[cfg(test)]
        KEYS_OFFERED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let Some(keys) = &self.keys else {
            return false;
        };
        let table = Interface::vtable(keys);
        let (test, act) = if press {
            (table.TestKeyDown, table.KeyDown)
        } else {
            (table.TestKeyUp, table.KeyUp)
        };
        let ask =
            |call: unsafe extern "system" fn(*mut c_void, WPARAM, LPARAM, *mut BOOL) -> HRESULT| {
                let mut ate = BOOL(0);
                // SAFETY: the keystroke manager is on its thread. The numbers are those of a key
                // message, and `ate` outlives the call.
                let result =
                    unsafe { call(keys.as_raw(), WPARAM(wparam), LPARAM(lparam), &mut ate) };
                (result.0, ate.as_bool())
            };
        eaten(ask(test), || ask(act))
    }

    fn end(&self) {
        if self.ended.replace(true) {
            return;
        }
        let _ = self.associate(None);
        self.pop_context();
        // SAFETY: the document manager is on its thread.
        let _ = unsafe { self.empty_manager.Pop(TF_POPF_ALL) };
        self.set_scope(IS_DEFAULT);
        // SAFETY: matches the `Activate` in `make`, on the same thread.
        let _ = unsafe { self.thread.Deactivate() };
    }
}

impl Drop for TextServices {
    /// For a window whose close path did not run.
    fn drop(&mut self) {
        self.end();
    }
}

/// Gives the empty document manager its context. `None` when TSF refuses it.
fn push_empty_context(manager: &ITfDocumentMgr, client: u32) -> Option<()> {
    let mut context = None;
    let mut cookie = 0;
    // SAFETY: the client id is from this thread's `Activate`. The context gets no text store, and
    // both results outlive the call.
    let made =
        unsafe { manager.CreateContext(client, 0, None::<&IUnknown>, &mut context, &mut cookie) };
    #[cfg(test)]
    note_call("create_empty_context", answer(&made));
    let context = made.ok().and(context)?;
    // A refusal is no reason to go without text services: the context has no text either way.
    let closed = close_to_keyboard(&context, client);
    #[cfg(test)]
    note_call("close_to_keyboard", answer(&closed));
    #[cfg(not(test))]
    let _ = closed;
    // SAFETY: the context was just made by this document manager.
    let pushed = unsafe { manager.Push(Some(&context)) };
    #[cfg(test)]
    note_call("push_empty_context", answer(&pushed));
    pushed.ok()
}

/// Turns the input methods off while `context` has the focus. The marks belong to this context
/// alone, so the person's input method, its mode and the keyboard layout stay as they are.
fn close_to_keyboard(context: &ITfContext, client: u32) -> windows::core::Result<()> {
    let marks: ITfCompartmentMgr = context.cast()?;
    let on = VARIANT::from(1_i32);
    for mark in [
        GUID_COMPARTMENT_KEYBOARD_DISABLED,
        GUID_COMPARTMENT_EMPTYCONTEXT,
    ] {
        // SAFETY: the context is this thread's. The id and the value outlive the calls, and the
        // client id is from this thread's `Activate`.
        unsafe { marks.GetCompartment(&mark)?.SetValue(client, &on)? };
    }
    Ok(())
}

/// Takes the window's input context away, and with it an input method that works through IMM32, or
/// gives the default one back. False when Windows refuses.
///
/// The default context is the thread's. It keeps the method and its mode meanwhile.
pub(crate) fn attach_input_method(hwnd: HWND, attach: bool) -> bool {
    let flags = if attach { IACE_DEFAULT } else { 0 };
    // SAFETY: the window belongs to this thread. A null context is allowed: it means none, and is
    // not read with `IACE_DEFAULT`.
    unsafe { ImmAssociateContextEx(hwnd, HIMC::default(), flags) }.as_bool()
}

/// Looks the function up in `msctf.dll`, once per process.
fn set_input_scope() -> Option<SetInputScope> {
    static FOUND: OnceLock<Option<SetInputScope>> = OnceLock::new();
    *FOUND.get_or_init(|| {
        // SAFETY: the library is loaded from the system folder only, so no file beside the program
        // takes its place. It is never freed, so the function stays valid.
        let found = unsafe {
            let library =
                LoadLibraryExW(w!("msctf.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            GetProcAddress(library, s!("SetInputScope"))?
        };
        // SAFETY: `inputscope.h` declares `HRESULT SetInputScope(HWND, InputScope)`, and
        // `InputScope` is an `int`. Both types are function pointers.
        Some(unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, SetInputScope>(found)
        })
    })
}
