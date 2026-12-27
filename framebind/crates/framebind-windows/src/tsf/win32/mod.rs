//! The Text Services Framework's calls for one window ([`TextServices`], the window's
//! [`TextServicesPort`]), and the store's COM object ([`object`]).
//!
//! **What a window has.** The thread's thread manager, activated for the window (`Activate`, its
//! client id), two document managers, and the store. The store's document manager holds one
//! context over the store while a field the store serves has the focus; the empty one holds one
//! context over no text store (`CreateContext` with no object), so the framework has a context to
//! focus that no text service can read or write through, as Firefox's disabled context and
//! Chromium's context for no field are. The window's focus is associated with one of the two
//! (`AssociateFocus`), which the framework moves its own focus to when the window takes the
//! keyboard's; while the window has it already, the focus moves at once (`SetFocus`).
//!
//! **Lifetimes.** `CreateContext` hands the store to the framework, which keeps it until the
//! context is popped (Microsoft Learn, `ITfDocumentMgr::CreateContext`, remarks); [`TextServices`]
//! keeps its own reference past that, and lets it go last. `AssociateFocus` takes no reference to
//! the document manager it is given (Microsoft Learn, `ITfThreadMgr::AssociateFocus`), so both
//! live as long as [`TextServices`], whose end associates the window with none again, gives it the
//! default input scope before it is destroyed (Microsoft Learn, `SetInputScope`, remarks) and
//! deactivates the thread manager. All of it runs on the window's thread, a single-threaded COM
//! apartment.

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
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::TextServices::{
    CLSID_TF_ThreadMgr, ITfContext, ITfContextOwnerCompositionServices, ITfDocumentMgr,
    ITfKeystrokeMgr, ITfThreadMgr, TF_POPF_ALL,
};
use windows::core::{BOOL, HRESULT, IUnknown, Interface, s, w};

use super::keys::eaten;
use super::{TextServicesPort, TsfFocus};
use crate::tsf_map::lock::Notices;

pub(crate) mod object;

/// The line when the framework does not start for a window: its fields then have no input
/// method, and typing comes as characters alone.
const NO_TEXT_SERVICES_LINE: &str = "limit=text_services";

/// The default input scope, `IS_DEFAULT`, which the window gets back at its end.
const IS_DEFAULT: i32 = 0;

/// `SetInputScope` (`inputscope.h`), which the Win32 metadata does not carry.
type SetInputScope = unsafe extern "system" fn(HWND, i32) -> HRESULT;

/// The key messages the keystroke manager is asked about since the process started: the machine
/// tests' look at the offer.
#[cfg(test)]
pub(crate) static KEYS_OFFERED: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// The framework's answers to the focus's calls, named, since the process started: the machine
/// tests print them, so a run names the call that refused.
#[cfg(test)]
pub(crate) static FOCUS_CALLS: std::sync::Mutex<Vec<(&'static str, i32)>> =
    std::sync::Mutex::new(Vec::new());

/// Notes the answer of the focus's call `name`.
#[cfg(test)]
fn note_call(name: &'static str, result: HRESULT) {
    let mut calls = FOCUS_CALLS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    calls.push((name, result.0));
}

/// The result of a call, as the code it answered.
#[cfg(test)]
fn answer(result: &windows::core::Result<()>) -> HRESULT {
    result
        .as_ref()
        .map_or_else(windows::core::Error::code, |()| HRESULT(0))
}

/// The window's text services (module docs).
pub(crate) struct TextServices {
    hwnd: HWND,
    thread: ITfThreadMgr,
    client: u32,
    field_manager: ITfDocumentMgr,
    empty_manager: ITfDocumentMgr,
    /// The store's context, while a field has the focus.
    context: RefCell<Option<ITfContext>>,
    keys: Option<ITfKeystrokeMgr>,
    /// Ours, past every context the framework keeps it in.
    store: IUnknown,
    /// Which document manager the window's focus is associated with: the store's (`true`), the
    /// empty one (`false`), or none.
    associated: Cell<Option<bool>>,
    ended: Cell<bool>,
}

impl TextServices {
    /// The framework for `hwnd`, a window of this thread, which is a single-threaded apartment;
    /// `None`, with [`NO_TEXT_SERVICES_LINE`] on `errors`, when a step is refused.
    pub(crate) fn start(hwnd: HWND, errors: &Log) -> Option<TextServices> {
        let started = Self::make(hwnd, errors);
        if started.is_none() {
            errors(NO_TEXT_SERVICES_LINE);
        }
        started
    }

    fn make(hwnd: HWND, errors: &Log) -> Option<TextServices> {
        // SAFETY: no outer object; the thread is an apartment (`start`'s `Apartment`), whose end
        // comes after every object here is released.
        let thread: ITfThreadMgr =
            unsafe { CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER) }.ok()?;
        // SAFETY: the thread manager of this thread; its one `Deactivate` is in `end`.
        let client = unsafe { thread.Activate() }.ok()?;
        let made = (|| {
            // SAFETY: the thread manager is active (above), on its own thread.
            let field_manager = unsafe { thread.CreateDocumentMgr() }.ok()?;
            // SAFETY: as above.
            let empty_manager = unsafe { thread.CreateDocumentMgr() }.ok()?;
            push_empty_context(&empty_manager, client)?;
            Some((field_manager, empty_manager))
        })();
        let Some((field_manager, empty_manager)) = made else {
            // SAFETY: the `Activate` above, on this thread.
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

    /// A new context over the store on its document manager, in place of the one before. False
    /// when the framework refuses it.
    fn fresh_context(&self) -> bool {
        self.pop_context();
        let mut context = None;
        let mut cookie = 0;
        // SAFETY: the client id is this thread's activation (`make`); both out places may be
        // written. The framework keeps its own reference to the store until the pop.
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
        // SAFETY: a context of this document manager, made just above.
        if unsafe { self.field_manager.Push(Some(&context)) }.is_err() {
            return false;
        }
        self.context.replace(Some(context));
        true
    }

    /// Takes the store's context off its document manager: the framework lets go of the store,
    /// and of the compositions in it.
    fn pop_context(&self) {
        if self.context.take().is_some() {
            // SAFETY: the document manager is this window's, on its thread.
            let _ = unsafe { self.field_manager.Pop(TF_POPF_ALL) };
        }
    }

    /// Associates the window's focus with the store's document manager (`Some(true)`), the empty
    /// one (`Some(false)`) or none, and moves the framework's focus there at once while the
    /// window has the keyboard's. The association is kept as made only when the framework took
    /// it; false when it refused.
    fn associate(&self, with: Option<bool>) -> bool {
        let manager = with.map(|field| match field {
            true => &self.field_manager,
            false => &self.empty_manager,
        });
        if self.associated.get() != with {
            let raw = manager.map_or(ptr::null_mut(), Interface::as_raw);
            let mut previous = ptr::null_mut();
            // SAFETY: the window is this thread's; `raw` is null or a document manager this value
            // holds for as long as the association lasts (module docs); `previous` may be written,
            // and what it takes is a reference of its own, released below.
            let result = unsafe {
                (Interface::vtable(&self.thread).AssociateFocus)(
                    self.thread.as_raw(),
                    self.hwnd,
                    raw,
                    &mut previous,
                )
            };
            if !previous.is_null() {
                // SAFETY: the reference `AssociateFocus` gave, taken once.
                drop(unsafe { ITfDocumentMgr::from_raw(previous) });
            }
            #[cfg(test)]
            note_call("associate_focus", result);
            if result.is_err() {
                return false;
            }
            self.associated.set(with);
        }
        // SAFETY: it reads which window of this thread has the keyboard's focus.
        let focused = unsafe { GetFocus() } == self.hwnd;
        let (Some(manager), true) = (manager, focused) else {
            return true;
        };
        // SAFETY: a document manager of this thread's activated thread manager.
        let set = unsafe { self.thread.SetFocus(Some(manager)) };
        #[cfg(test)]
        note_call("set_focus", answer(&set));
        set.is_ok()
    }

    /// The window's input scope (`SetInputScope`); nothing when the function is not found.
    fn set_scope(&self, scope: i32) {
        if let Some(set) = set_input_scope() {
            // SAFETY: the window is this thread's, as the function asks (Microsoft Learn,
            // `SetInputScope`); `scope` is an `InputScope` value.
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
            // A secret, and no field, leave no context with the store's text anywhere, whether
            // the association is taken or not.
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
            // SAFETY: the context's own services; no composition named ends them all.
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
                // SAFETY: the keystroke manager of this thread's thread manager, a key message's two
                // numbers as Windows gave them, and a place for the answer.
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
        // SAFETY: the window's empty document manager, on its thread.
        let _ = unsafe { self.empty_manager.Pop(TF_POPF_ALL) };
        self.set_scope(IS_DEFAULT);
        // SAFETY: the one `Activate` of `make`, on this thread.
        let _ = unsafe { self.thread.Deactivate() };
    }
}

impl Drop for TextServices {
    /// For a window whose close path did not run: the framework lets the window go all the same.
    fn drop(&mut self) {
        self.end();
    }
}

/// Pushes a context over no text store on `manager`, the empty document manager (module docs);
/// `None` when the framework refuses it.
fn push_empty_context(manager: &ITfDocumentMgr, client: u32) -> Option<()> {
    let mut context = None;
    let mut cookie = 0;
    // SAFETY: the client id is this thread's activation; no object is given, so the context has no
    // text store; both out places may be written.
    let made =
        unsafe { manager.CreateContext(client, 0, None::<&IUnknown>, &mut context, &mut cookie) };
    #[cfg(test)]
    note_call("create_empty_context", answer(&made));
    let context = made.ok().and(context)?;
    // SAFETY: a context of this document manager, made just above.
    let pushed = unsafe { manager.Push(Some(&context)) };
    #[cfg(test)]
    note_call("push_empty_context", answer(&pushed));
    pushed.ok()
}

/// `SetInputScope` of `msctf.dll`, looked up once for the process; `None` when it is not found.
fn set_input_scope() -> Option<SetInputScope> {
    static FOUND: OnceLock<Option<SetInputScope>> = OnceLock::new();
    *FOUND.get_or_init(|| {
        // SAFETY: the library is Windows' own, looked for in its system folder only, so no file
        // beside the program takes its place. The handle is never freed, so the function stays.
        let found = unsafe {
            let library =
                LoadLibraryExW(w!("msctf.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            GetProcAddress(library, s!("SetInputScope"))?
        };
        // SAFETY: the function of this name has this signature (`inputscope.h`:
        // `HRESULT SetInputScope(HWND, InputScope)`, `InputScope` an `int`), and both are
        // function pointers of one size.
        Some(unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, SetInputScope>(found)
        })
    })
}
