//! The real Text Services Framework on a real window. The test machine has no input method, so the
//! tests act as a text service: they run edit sessions, and they start compositions with a client
//! id and a sink of their own.
//!
//! Each test holds the lock of `real_window` and limits every wait.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering, fence};

use framebind_core::InputKind;
use framebind_host::host::Log;
use framebind_host::testing::recording_log;
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, E_NOINTERFACE, E_POINTER, POINT, S_OK};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Input::Ime::{
    ImmGetContext, ImmGetConversionStatus, ImmGetOpenStatus, ImmReleaseContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, SetFocus};
use windows::Win32::UI::TextServices::{
    CLSID_TF_ThreadMgr, GUID_COMPARTMENT_KEYBOARD_DISABLED, ITextStoreACP, ITextStoreACPSink,
    ITextStoreACPSink_Vtbl, ITfClientId, ITfCompartmentMgr, ITfComposition, ITfCompositionSink,
    ITfCompositionSink_Vtbl, ITfContext, ITfContextComposition, ITfEditSession,
    ITfEditSession_Vtbl, ITfInsertAtSelection, ITfRange, ITfThreadMgr, TEXT_STORE_LOCK_FLAGS,
    TEXT_STORE_TEXT_CHANGE_FLAGS, TF_CONTEXT_EDIT_CONTEXT_FLAGS, TF_DEFAULT_SELECTION, TF_ES_READ,
    TF_ES_READWRITE, TF_ES_SYNC, TF_IAS_QUERYONLY, TF_SELECTION, TS_TEXTCHANGE, TsLayoutCode,
};
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, PWSTR};

use super::super::win32::KEYS_OFFERED;
use super::super::win32::object::{self, STORE_CALLS};
use super::window::{Client, Record};
use super::{Typist, config, typist};
use crate::event_loop::TimerSetting;
use crate::event_loop::run::run_turn;
use crate::event_loop::waits::Waits;
use crate::input::win32::user::{front_and_focus, front_with_cursor_at, keys};
use crate::input::win32::{client_origin, take_mouse_as_pointer};
use crate::start::win32::Apartment;
use crate::wake::WakeLatch;
use crate::window::WindowEvent;
use crate::window::sizing::AskedSizes;
use crate::window::win32::{Window, declare_dpi_awareness};

/// Most turns of a pump. The deadline timer ends each one after 10 ms.
const TURNS: u32 = 100;

/// The CLSID for which the tests ask a client id.
const TEST_SERVICE: GUID = GUID::from_u128(0x5b0e_2a6c_93d4_4f1e_8a27_c4d1_7e90_3b61);

const VK_A: u16 = 0x41;
const VK_B: u16 = 0x42;

/// The first field is of the kind under test.
struct Rig {
    window: Window,
    waits: Rc<Waits>,
    typist: Rc<RefCell<Typist>>,
    thread: ITfThreadMgr,
    client: u32,
    /// The tests' text service has an id of its own, as a real one does.
    service: u32,
    lines: Arc<std::sync::Mutex<Vec<String>>>,
    log: Log,
    /// Dropped after every COM object above.
    _apartment: Option<Apartment>,
    _alone: std::sync::MutexGuard<'static, ()>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        // SAFETY: matches the `Activate` in `rig`, on this thread.
        let _ = unsafe { self.thread.Deactivate() };
    }
}

fn rig(kind: InputKind, text: &str) -> Rig {
    let alone = crate::window::one_at_a_time::real_window();
    assert!(declare_dpi_awareness(), "the process has another awareness");
    let _ = take_mouse_as_pointer();
    let (lines, log) = recording_log();
    let log: Log = Arc::new(log);
    let apartment = Apartment::enter(&log);
    assert!(apartment.is_some(), "a single-threaded apartment");
    let waits = Rc::new(Waits::new().unwrap_or_else(|| panic!("no event or no timer")));
    let typist = Rc::new(RefCell::new(typist(config(kind), text)));
    let client_typist = Rc::clone(&typist);
    let window = Window::open(
        "framebind-tsf-test",
        AskedSizes::UNASKED,
        &waits,
        &log.clone(),
        |_| {
            Box::new(Client {
                typist: client_typist,
                record: Rc::new(Record::default()),
            })
        },
    )
    .unwrap_or_else(|failure| panic!("no window: {failure:?}"));
    window.start();
    // SAFETY: no outer object. The thread is in the apartment entered above.
    let thread: ITfThreadMgr =
        unsafe { CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER) }
            .unwrap_or_else(|error| panic!("no thread manager: {error}"));
    // SAFETY: the thread manager is this thread's. `Rig`'s drop deactivates it.
    let client = unsafe { thread.Activate() }.unwrap_or_else(|error| panic!("{error}"));
    // The app has its client id from `Activate`. With an id of their own, the compositions are not
    // taken for the app's.
    let service = thread
        .cast::<ITfClientId>()
        // SAFETY: the thread manager is this thread's, and the CLSID outlives the call.
        .and_then(|ids| unsafe { ids.GetClientId(&TEST_SERVICE) })
        .unwrap_or_else(|error| panic!("no client id: {error}"));
    Rig {
        window,
        waits,
        typist,
        thread,
        client,
        service,
        lines,
        log,
        _apartment: apartment,
        _alone: alone,
    }
}

impl Rig {
    /// Runs the loop until `done` is true, for at most [`TURNS`] turns.
    fn pump_until(&self, done: impl Fn(&Rig) -> bool) {
        let latch = WakeLatch::new(|| {});
        for _ in 0..TURNS {
            if done(self) {
                return;
            }
            assert!(self.waits.set_timer(TimerSetting::Fire {
                due_100ns: -100_000
            }));
            if !run_turn(&self.window, &self.waits, &latch) {
                return;
            }
        }
    }

    /// Brings the window to the front, and fails the test if it does not get the keyboard focus.
    fn in_front(&self) {
        let at = self.window.window_ref();
        let corner = client_origin(at.hwnd()).expect("the client area's place");
        // Well inside the client area.
        let inside = POINT {
            x: corner.x_px + 50,
            y: corner.y_px + 50,
        };
        front_with_cursor_at(at.hwnd(), inside);
        self.pump_until(|_| false);
        let (front, focus) = front_and_focus();
        println!(
            "window={:?} foreground={front:?} focus={focus:?}",
            at.hwnd()
        );
        assert_eq!(front, at.hwnd(), "the window is in front");
        assert_eq!(focus, at.hwnd(), "the window has the keyboard's focus");
    }

    /// The app focuses the first field, and the window tells TSF.
    fn focus_first(&self) {
        self.typist.borrow_mut().focus_first();
        self.window.deliver(WindowEvent::Wake);
        self.pump_until(|_| false);
    }

    /// The app focuses the second field, and the window tells TSF.
    fn focus_second(&self) {
        self.typist.borrow_mut().focus_second();
        self.window.deliver(WindowEvent::Wake);
        self.pump_until(|_| false);
    }

    fn second_text(&self) -> String {
        self.typist.borrow_mut().second_text()
    }

    /// Another store for this window.
    fn store(&self) -> ITextStoreACP {
        object::new(self.window.window_ref().hwnd(), self.log.clone())
            .cast()
            .unwrap_or_else(|error| panic!("no ITextStoreACP: {error}"))
    }

    /// The context that has TSF's focus.
    fn focused_context(&self) -> Option<ITfContext> {
        // SAFETY: the thread manager is this thread's and active.
        let manager = unsafe { self.thread.GetFocus() }.ok()?;
        // SAFETY: the document manager is this thread's.
        unsafe { manager.GetTop() }.ok()
    }

    /// Runs `body` in a synchronous edit session and returns the session's result.
    fn edit(
        &self,
        context: &ITfContext,
        flags: TF_CONTEXT_EDIT_CONTEXT_FLAGS,
        body: impl FnOnce(u32) -> HRESULT + 'static,
    ) -> HRESULT {
        self.try_edit(context, flags, body)
            .unwrap_or_else(|error| panic!("no edit session: {error}"))
    }

    /// As [`Rig::edit`], but returns a refusal by TSF.
    fn try_edit(
        &self,
        context: &ITfContext,
        flags: TF_CONTEXT_EDIT_CONTEXT_FLAGS,
        body: impl FnOnce(u32) -> HRESULT + 'static,
    ) -> windows::core::Result<HRESULT> {
        self.try_edit_as(self.client, context, flags, body)
    }

    /// As [`Rig::edit`], with the text service's client id.
    fn edit_as_service(
        &self,
        context: &ITfContext,
        flags: TF_CONTEXT_EDIT_CONTEXT_FLAGS,
        body: impl FnOnce(u32) -> HRESULT + 'static,
    ) -> HRESULT {
        self.try_edit_as(self.service, context, flags, body)
            .unwrap_or_else(|error| panic!("no edit session: {error}"))
    }

    /// Runs a synchronous edit session for `client` and prints its result.
    fn try_edit_as(
        &self,
        client: u32,
        context: &ITfContext,
        flags: TF_CONTEXT_EDIT_CONTEXT_FLAGS,
        body: impl FnOnce(u32) -> HRESULT + 'static,
    ) -> windows::core::Result<HRESULT> {
        let session = session(body);
        let flags = TF_CONTEXT_EDIT_CONTEXT_FLAGS(flags.0 | TF_ES_SYNC.0);
        println!("edit_session: client={client} flags={:#x}", flags.0);
        // SAFETY: the client id is this thread's, and the session is held through the call.
        unsafe { context.RequestEditSession(client, Some(&session), flags) }
    }

    fn first_text(&self) -> String {
        self.typist.borrow_mut().first_text()
    }

    fn composing(&self) -> Option<(usize, usize)> {
        let typist = self.typist.borrow();
        let app = typist.fixture.driver.core.app();
        app.ime_selection()
            .and_then(|(selection, _)| selection.composing)
    }

    /// The log lines about a panic or a missing framework.
    fn trouble(&self) -> Vec<String> {
        let mut lines = framebind_host::testing::lines(&self.lines);
        lines.retain(|line| line.starts_with("panic=") || line == "limit=text_services");
        lines
    }
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// Reads the selected text in a session, as reconversion does.
fn read_selection(rig: &Rig, context: &ITfContext) -> Option<String> {
    let read = context.clone();
    let text = Rc::new(RefCell::new(None));
    let text_inside = Rc::clone(&text);
    let tried = rig.try_edit(context, TF_ES_READ, move |cookie| {
        let mut selection = [TF_SELECTION::default()];
        let mut fetched = 0;
        // SAFETY: the cookie is this session's, and there is room for one selection.
        let found = unsafe {
            read.GetSelection(cookie, TF_DEFAULT_SELECTION, &mut selection, &mut fetched)
        };
        if found.is_err() || fetched != 1 {
            return code(&found);
        }
        // SAFETY: TSF wrote the range with a reference of its own, which is taken once here.
        let Some(range) = (unsafe { ManuallyDrop::take(&mut selection[0].range) }) else {
            return E_FAIL;
        };
        let mut units = [0_u16; 32];
        let mut count = 0;
        // SAFETY: the cookie is this session's. The buffer and the count outlive the call.
        let got = unsafe { range.GetText(cookie, 0, &mut units, &mut count) };
        if got.is_err() {
            return code(&got);
        }
        let count = usize::try_from(count).unwrap_or(0).min(units.len());
        *text_inside.borrow_mut() = Some(String::from_utf16_lossy(&units[..count]));
        S_OK
    });
    println!("read_selection: session={tried:?}");
    text.take()
}

/// The steps of a session with their results, for the log.
type Steps = Rc<RefCell<Vec<(&'static str, HRESULT)>>>;

fn code<T>(result: &windows::core::Result<T>) -> HRESULT {
    result
        .as_ref()
        .map_or_else(windows::core::Error::code, |_| S_OK)
}

/// Composes `text` at the selection, as an input method does.
fn compose(
    context: &ITfContext,
    cookie: u32,
    text: &str,
    steps: &Steps,
    sink: &ITfCompositionSink,
) -> Result<(ITfComposition, ITfRange), HRESULT> {
    let step = |name, result: HRESULT| {
        steps.borrow_mut().push((name, result));
        if result == S_OK { Ok(()) } else { Err(result) }
    };
    let insert = context.cast::<ITfInsertAtSelection>();
    step("cast_insert", code(&insert))?;
    let composer = context.cast::<ITfContextComposition>();
    step("cast_composer", code(&composer))?;
    let (Ok(insert), Ok(composer)) = (insert, composer) else {
        return Err(E_NOINTERFACE);
    };
    // SAFETY: the cookie is this session's.
    let range = unsafe { insert.InsertTextAtSelection(cookie, TF_IAS_QUERYONLY, &[]) };
    step("insert_query", code(&range))?;
    let range = range.map_err(|error| error.code())?;
    // SAFETY: TSF gave the range, and it is held.
    let owner = unsafe { range.GetContext() };
    let same = owner
        .as_ref()
        .is_ok_and(|owner| same_object(owner, context));
    println!("compose: range_same_context={same}");
    // SAFETY: as above.
    let composition = unsafe { composer.StartComposition(cookie, Some(&range), Some(sink)) };
    step("start_composition", code(&composition))?;
    let composition = composition.map_err(|error| error.code())?;
    // SAFETY: as above.
    let set = unsafe { range.SetText(cookie, 0, &units(text)) };
    step("set_text", code(&set))?;
    Ok((composition, range))
}

/// Compares by `IUnknown`, as COM asks.
fn same_object(a: &impl Interface, b: &impl Interface) -> bool {
    match (a.cast::<IUnknown>(), b.cast::<IUnknown>()) {
        (Ok(a), Ok(b)) => a.as_raw() == b.as_raw(),
        _ => false,
    }
}

/// Prints every result other than `S_OK` since the last print: the session's steps, the store's
/// refusals by line, and the calls that move the focus.
fn print_answers(test: &str, steps: &Steps) {
    for (name, result) in steps.borrow().iter() {
        println!("{test}: step={name} result={:#010x}", result.0);
    }
    let refusals = std::mem::take(
        &mut *object::STORE_REFUSALS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    );
    for (line, result) in refusals {
        println!("{test}: store_refused line={line} result={result:#010x}");
    }
    for (name, result) in take_focus_calls() {
        println!("{test}: focus_call={name} result={result:#010x}");
    }
}

fn take_focus_calls() -> Vec<(&'static str, i32)> {
    std::mem::take(
        &mut *super::super::win32::FOCUS_CALLS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
}

/// Gets the session's edit cookie.
type Body = Box<dyn FnOnce(u32) -> HRESULT>;

/// An `ITfEditSession`, written by hand. `body` runs once.
#[repr(C)]
struct Session {
    methods: &'static ITfEditSession_Vtbl,
    references: AtomicU32,
    body: RefCell<Option<Body>>,
}

static SESSION_METHODS: ITfEditSession_Vtbl = ITfEditSession_Vtbl {
    base__: IUnknown_Vtbl {
        QueryInterface: session_query_interface,
        AddRef: session_add_ref,
        Release: session_release,
    },
    DoEditSession: do_edit_session,
};

fn session(body: impl FnOnce(u32) -> HRESULT + 'static) -> ITfEditSession {
    let object = Box::new(Session {
        methods: &SESSION_METHODS,
        references: AtomicU32::new(1),
        body: RefCell::new(Some(Box::new(body))),
    });
    // SAFETY: the block starts with the method table. Its one reference goes to the value made
    // here, whose drop calls `session_release`.
    unsafe { ITfEditSession::from_raw(Box::into_raw(object).cast()) }
}

/// # Safety
/// `this` is a held session. `iid` is valid for reads and `found` for writes.
unsafe extern "system" fn session_query_interface(
    this: *mut c_void,
    iid: *const GUID,
    found: *mut *mut c_void,
) -> HRESULT {
    if iid.is_null() || found.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller upholds the contract.
    unsafe {
        if ![ITfEditSession::IID, IUnknown::IID].contains(&*iid) {
            found.write(ptr::null_mut());
            return E_NOINTERFACE;
        }
        session_add_ref(this);
        found.write(this);
    }
    S_OK
}

/// # Safety
/// `this` is a held session.
unsafe extern "system" fn session_add_ref(this: *mut c_void) -> u32 {
    // SAFETY: the caller upholds the contract.
    let references = unsafe { &(*this.cast::<Session>()).references };
    references.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
}

/// # Safety
/// `this` is a held session, and the caller gives up one reference.
unsafe extern "system" fn session_release(this: *mut c_void) -> u32 {
    let block = this.cast::<Session>();
    // SAFETY: the caller upholds the contract.
    let left = unsafe { &(*block).references }.fetch_sub(1, Ordering::Release) - 1;
    if left == 0 {
        fence(Ordering::Acquire);
        // SAFETY: that was the last reference, and `session` made the block with `Box::into_raw`.
        drop(unsafe { Box::from_raw(block) });
    }
    left
}

/// # Safety
/// `this` is a held session.
unsafe extern "system" fn do_edit_session(this: *mut c_void, cookie: u32) -> HRESULT {
    // SAFETY: the caller upholds the contract.
    let session = unsafe { &*this.cast::<Session>() };
    let body = session.body.borrow_mut().take();
    body.map_or(E_FAIL, |body| body(cookie))
}

#[test]
fn a_secret_field_is_invisible_to_text_services() {
    take_focus_calls();
    let rig = rig(InputKind::Secret { revealed: false }, "");
    rig.in_front();
    rig.focus_first();
    let focus_calls = take_focus_calls();
    for (name, result) in &focus_calls {
        println!("secret: focus_call={name} result={result:#010x}");
    }
    print_answers("secret", &Steps::default());
    assert!(
        focus_calls.iter().all(|(_, result)| *result >= 0),
        "the framework took the empty document manager: {focus_calls:?}"
    );
    let calls = STORE_CALLS.load(Ordering::Relaxed);
    // The context of the empty document manager has no text store, so a session reads nothing.
    match rig.focused_context() {
        Some(context) => {
            let read = read_selection(&rig, &context);
            // The length only: a test prints no text of a field.
            let length = read.as_ref().map(String::len);
            println!("secret: focus_context=yes read_length={length:?}");
            assert!(
                read.is_none_or(|text| text.is_empty()),
                "no text of the secret"
            );
        }
        None => println!("secret: focus_context=no"),
    }
    assert_eq!(
        STORE_CALLS.load(Ordering::Relaxed),
        calls,
        "the store is not asked"
    );
    let offered = KEYS_OFFERED.load(Ordering::Relaxed);
    assert!(keys(&[
        (VK_A, false),
        (VK_A, true),
        (VK_B, false),
        (VK_B, true)
    ]));
    rig.pump_until(|rig| rig.first_text() == "ab");
    assert_eq!(rig.first_text(), "ab", "typed as characters");
    assert_eq!(
        STORE_CALLS.load(Ordering::Relaxed),
        calls,
        "no call of the store"
    );
    assert_eq!(
        KEYS_OFFERED.load(Ordering::Relaxed),
        offered,
        "no key offered"
    );
    assert!(rig.trouble().is_empty(), "{:?}", rig.trouble());
}

/// The thread's keyboard layout and, when the window has an input context, whether the input method
/// is on, its conversion mode and its sentence mode.
fn input_state(rig: &Rig) -> (isize, Option<(bool, u32, u32)>) {
    let hwnd = rig.window.window_ref().hwnd();
    // SAFETY: no pointer. 0 is the calling thread.
    let layout = unsafe { GetKeyboardLayout(0) }.0.addr().cast_signed();
    // SAFETY: the window belongs to this thread. The context is released below.
    let context = unsafe { ImmGetContext(hwnd) };
    if context.is_invalid() {
        return (layout, None);
    }
    let (mut conversion, mut sentence) = Default::default();
    // SAFETY: the context is held. Both numbers outlive the call.
    let open = unsafe {
        let _ = ImmGetConversionStatus(context, Some(&mut conversion), Some(&mut sentence));
        ImmGetOpenStatus(context).as_bool()
    };
    // SAFETY: matches the `ImmGetContext` above.
    let _ = unsafe { ImmReleaseContext(hwnd, context) };
    (layout, Some((open, conversion.0, sentence.0)))
}

/// Whether the context that has TSF's focus is marked as closed to the keyboard.
fn closed_to_keyboard(rig: &Rig) -> bool {
    let marks = rig
        .focused_context()
        .and_then(|context| context.cast::<ITfCompartmentMgr>().ok());
    marks.is_some_and(|marks| {
        // SAFETY: the context is this thread's, and the id outlives the calls.
        let value = unsafe {
            marks
                .GetCompartment(&GUID_COMPARTMENT_KEYBOARD_DISABLED)
                .and_then(|mark| mark.GetValue())
        };
        value.is_ok_and(|value| i32::try_from(&value) == Ok(1))
    })
}

/// The test machine may have no input context at all, so the state is compared with the one before.
#[test]
fn a_secret_field_leaves_the_input_method_as_it_was() {
    let rig = rig(InputKind::Secret { revealed: false }, "");
    rig.in_front();
    rig.focus_second();
    let before = input_state(&rig);
    println!("input_method: before={before:?}");
    assert!(!closed_to_keyboard(&rig), "a plain field");
    let secret = (before.0, None);
    rig.focus_first();
    assert_eq!(input_state(&rig), secret, "the layout alone");
    assert!(closed_to_keyboard(&rig));
    rig.focus_second();
    assert_eq!(input_state(&rig), before);
    assert!(!closed_to_keyboard(&rig));

    // The keyboard leaves the window and comes back.
    rig.focus_first();
    let hwnd = rig.window.window_ref().hwnd();
    // SAFETY: the window belongs to this thread. Without a window the thread has no focus.
    let _ = unsafe { SetFocus(None) };
    assert_eq!(
        input_state(&rig),
        before,
        "back while the window has no focus"
    );
    // SAFETY: as above.
    let _ = unsafe { SetFocus(Some(hwnd)) };
    assert_eq!(input_state(&rig), secret);
    assert!(rig.trouble().is_empty(), "{:?}", rig.trouble());
}

#[test]
fn a_text_service_edit_reaches_the_field() {
    let rig = rig(InputKind::Text, "");
    rig.in_front();
    rig.focus_first();
    let context = rig.focused_context().expect("the field's context");
    let inserted = context.clone();
    let result = rig.edit(&context, TF_ES_READWRITE, move |cookie| {
        let Ok(insert) = inserted.cast::<ITfInsertAtSelection>() else {
            return E_NOINTERFACE;
        };
        // SAFETY: the write cookie is this session's.
        match unsafe { insert.InsertTextAtSelection(cookie, Default::default(), &units("abc")) } {
            Ok(_) => S_OK,
            Err(error) => error.code(),
        }
    });
    assert_eq!(result, S_OK);
    assert_eq!(rig.first_text(), "abc");
    assert!(rig.trouble().is_empty(), "{:?}", rig.trouble());
}

#[test]
fn a_composition_through_the_framework_composes() {
    let rig = rig(InputKind::Text, "");
    println!("composition: client={} service={}", rig.client, rig.service);
    rig.in_front();
    rig.focus_first();
    let context = rig.focused_context().expect("the field's context");
    let composed = context.clone();
    let typist = Rc::clone(&rig.typist);
    let seen = Rc::new(Cell::new(None));
    let seen_inside = Rc::clone(&seen);
    let steps = Steps::default();
    let steps_inside = Rc::clone(&steps);
    let sink = composition_sink();
    let result = rig.edit_as_service(&context, TF_ES_READWRITE, move |cookie| {
        let made = compose(&composed, cookie, "ka", &steps_inside, &sink);
        let (composition, _range) = match made {
            Ok(made) => made,
            Err(result) => return result,
        };
        {
            let typist = typist.borrow();
            let app = typist.fixture.driver.core.app();
            seen_inside.set(app.ime_selection().and_then(|(s, _)| s.composing));
        }
        // SAFETY: the write cookie is this session's.
        let ended = unsafe { composition.EndComposition(cookie) };
        steps_inside
            .borrow_mut()
            .push(("end_composition", code(&ended)));
        code(&ended)
    });
    print_answers("composition", &steps);
    assert_eq!(result, S_OK);
    assert_eq!(
        seen.get(),
        Some((0, 2)),
        "the field marked what was composed"
    );
    assert_eq!(rig.composing(), None, "the composition ended");
    assert_eq!(rig.first_text(), "ka", "its text stays");
}

#[test]
fn reconversion_reads_the_selection() {
    let rig = rig(InputKind::Text, "hello world");
    {
        let mut typist = rig.typist.borrow_mut();
        let buffer = typist.first.buffer;
        typist.app(|| buffer.update(|b| b.select(6, 11)));
    }
    rig.in_front();
    rig.focus_first();
    let context = rig.focused_context().expect("the field's context");
    let read = read_selection(&rig, &context);
    print_answers("reconversion", &Steps::default());
    assert_eq!(
        read.as_deref(),
        Some("world"),
        "the field's selected text, read through the store"
    );
}

#[test]
fn a_key_is_offered_to_the_keystroke_manager() {
    let rig = rig(InputKind::Text, "");
    rig.in_front();
    rig.focus_first();
    assert!(
        rig.focused_context().is_some(),
        "the field's context has the focus"
    );
    let offered = KEYS_OFFERED.load(Ordering::Relaxed);
    assert!(keys(&[(VK_A, false), (VK_A, true)]));
    rig.pump_until(|rig| rig.first_text() == "a");
    assert_eq!(rig.first_text(), "a", "no text service ate it here");
    let now = KEYS_OFFERED.load(Ordering::Relaxed);
    println!("keys_offered={}", now - offered);
    assert!(now - offered >= 2, "the press and the release were offered");
}

/// Another sink is advised already, or the given one is not.
const CONNECT_E_ADVISELIMIT: HRESULT = HRESULT(0x8004_0201_u32.cast_signed());
const CONNECT_E_NOCONNECTION: HRESULT = HRESULT(0x8004_0200_u32.cast_signed());

/// A sink with the method table `V` that answers every call with `S_OK`.
#[repr(C)]
struct Sink<V: 'static> {
    methods: &'static V,
    references: AtomicU32,
}

trait SinkTable: 'static {
    const IID: GUID;
}

impl SinkTable for ITextStoreACPSink_Vtbl {
    const IID: GUID = ITextStoreACPSink::IID;
}

impl SinkTable for ITfCompositionSink_Vtbl {
    const IID: GUID = ITfCompositionSink::IID;
}

static SINK_METHODS: ITextStoreACPSink_Vtbl = ITextStoreACPSink_Vtbl {
    base__: IUnknown_Vtbl {
        QueryInterface: sink_query_interface::<ITextStoreACPSink_Vtbl>,
        AddRef: sink_add_ref::<ITextStoreACPSink_Vtbl>,
        Release: sink_release::<ITextStoreACPSink_Vtbl>,
    },
    OnTextChange: sink_text_change,
    OnSelectionChange: sink_call,
    OnLayoutChange: sink_layout_change,
    OnStatusChange: sink_status_change,
    OnAttrsChange: sink_attrs_change,
    OnLockGranted: sink_lock_granted,
    OnStartEditTransaction: sink_call,
    OnEndEditTransaction: sink_call,
};

extern "system" fn sink_call(_this: *mut c_void) -> HRESULT {
    S_OK
}

extern "system" fn sink_text_change(
    _this: *mut c_void,
    _flags: TEXT_STORE_TEXT_CHANGE_FLAGS,
    _change: *const TS_TEXTCHANGE,
) -> HRESULT {
    S_OK
}

extern "system" fn sink_layout_change(
    _this: *mut c_void,
    _code: TsLayoutCode,
    _view: u32,
) -> HRESULT {
    S_OK
}

extern "system" fn sink_status_change(_this: *mut c_void, _flags: u32) -> HRESULT {
    S_OK
}

extern "system" fn sink_attrs_change(
    _this: *mut c_void,
    _start: i32,
    _end: i32,
    _count: u32,
    _attrs: *const GUID,
) -> HRESULT {
    S_OK
}

extern "system" fn sink_lock_granted(_this: *mut c_void, _flags: TEXT_STORE_LOCK_FLAGS) -> HRESULT {
    S_OK
}

static COMPOSITION_SINK_METHODS: ITfCompositionSink_Vtbl = ITfCompositionSink_Vtbl {
    base__: IUnknown_Vtbl {
        QueryInterface: sink_query_interface::<ITfCompositionSink_Vtbl>,
        AddRef: sink_add_ref::<ITfCompositionSink_Vtbl>,
        Release: sink_release::<ITfCompositionSink_Vtbl>,
    },
    OnCompositionTerminated: composition_terminated,
};

extern "system" fn composition_terminated(
    _this: *mut c_void,
    _cookie: u32,
    _composition: *mut c_void,
) -> HRESULT {
    S_OK
}

fn sink() -> ITextStoreACPSink {
    new_sink(&SINK_METHODS)
}

/// What `StartComposition` takes.
fn composition_sink() -> ITfCompositionSink {
    new_sink(&COMPOSITION_SINK_METHODS)
}

fn new_sink<V: SinkTable, I: Interface>(methods: &'static V) -> I {
    let object = Box::new(Sink {
        methods,
        references: AtomicU32::new(1),
    });
    // SAFETY: the block starts with the method table of `I`. Its one reference goes to the value
    // made here, whose drop calls `sink_release`.
    unsafe { I::from_raw(Box::into_raw(object).cast()) }
}

/// # Safety
/// `this` is a held sink. `iid` is valid for reads and `found` for writes.
unsafe extern "system" fn sink_query_interface<V: SinkTable>(
    this: *mut c_void,
    iid: *const GUID,
    found: *mut *mut c_void,
) -> HRESULT {
    if iid.is_null() || found.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller upholds the contract.
    unsafe {
        if ![V::IID, IUnknown::IID].contains(&*iid) {
            found.write(ptr::null_mut());
            return E_NOINTERFACE;
        }
        sink_add_ref::<V>(this);
        found.write(this);
    }
    S_OK
}

/// # Safety
/// `this` is a held sink.
unsafe extern "system" fn sink_add_ref<V: SinkTable>(this: *mut c_void) -> u32 {
    // SAFETY: the caller upholds the contract.
    let references = unsafe { &(*this.cast::<Sink<V>>()).references };
    references.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
}

/// # Safety
/// `this` is a held sink, and the caller gives up one reference.
unsafe extern "system" fn sink_release<V: SinkTable>(this: *mut c_void) -> u32 {
    let block = this.cast::<Sink<V>>();
    // SAFETY: the caller upholds the contract.
    let left = unsafe { &(*block).references }.fetch_sub(1, Ordering::Release) - 1;
    if left == 0 {
        fence(Ordering::Acquire);
        // SAFETY: that was the last reference, and `new_sink` made the block with `Box::into_raw`.
        drop(unsafe { Box::from_raw(block) });
    }
    left
}

#[test]
fn the_store_takes_one_sink_at_a_time() {
    let rig = rig(InputKind::Text, "");
    let store = rig.store();
    let table = Interface::vtable(&store);
    let (first, second) = (sink(), sink());
    let advise = |sink: *mut c_void, iid: &GUID, mask: u32| {
        // SAFETY: the store and the sinks are held, and `iid` outlives the call.
        unsafe { (table.AdviseSink)(store.as_raw(), iid, sink, mask) }
    };
    let unadvise = |sink: *mut c_void| {
        // SAFETY: the store and the sink are held.
        unsafe { (table.UnadviseSink)(store.as_raw(), sink) }
    };
    let acp = ITextStoreACPSink::IID;
    assert_eq!(advise(first.as_raw(), &acp, 0x1f), S_OK);
    assert_eq!(
        advise(first.as_raw(), &acp, 0x1),
        S_OK,
        "the same sink: a new mask"
    );
    assert_eq!(advise(second.as_raw(), &acp, 0x1f), CONNECT_E_ADVISELIMIT);
    assert_eq!(advise(ptr::null_mut(), &acp, 0x1f), E_INVALIDARG);
    assert_eq!(
        advise(first.as_raw(), &IUnknown::IID, 0x1f),
        E_INVALIDARG,
        "another interface"
    );
    assert_eq!(unadvise(second.as_raw()), CONNECT_E_NOCONNECTION);
    assert_eq!(unadvise(first.as_raw()), S_OK);
    assert_eq!(unadvise(first.as_raw()), CONNECT_E_NOCONNECTION, "gone");
}

#[test]
fn the_store_refuses_places_it_cannot_write() {
    let rig = rig(InputKind::Text, "abc");
    rig.focus_first();
    let store = rig.store();
    let table = Interface::vtable(&store);
    let raw = store.as_raw();
    let mut change = TS_TEXTCHANGE::default();
    let mut count = 0_u32;
    let count = ptr::addr_of_mut!(count);
    // SAFETY: the store is held. It has to refuse the null addresses.
    let answers = unsafe {
        [
            (table.GetText)(
                raw,
                0,
                -1,
                PWSTR::null(),
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                0,
                ptr::null_mut(),
                ptr::null_mut(),
            ),
            (table.GetText)(
                raw,
                0,
                -1,
                PWSTR::null(),
                4,
                count,
                ptr::null_mut(),
                0,
                count,
                ptr::null_mut(),
            ),
            (table.GetSelection)(raw, 0, 1, ptr::null_mut(), ptr::null_mut()),
            (table.RequestLock)(raw, 0x2, ptr::null_mut()),
            (table.GetStatus)(raw, ptr::null_mut()),
            (table.SetText)(raw, 0, 0, 0, PCWSTR::null(), 3, &mut change),
            (table.GetTextExt)(raw, 1, 0, 0, ptr::null_mut(), ptr::null_mut()),
            (table.GetEndACP)(raw, ptr::null_mut()),
        ]
    };
    assert_eq!(answers, [E_INVALIDARG; 8]);
    assert_eq!(rig.first_text(), "abc");
}

#[test]
fn a_move_to_a_secret_mid_composition_reaches_nothing_of_it() {
    let rig = rig(InputKind::Secret { revealed: false }, "");
    println!(
        "secret_mid_composition: client={} service={}",
        rig.client, rig.service
    );
    rig.in_front();
    rig.focus_second();
    let context = rig.focused_context().expect("the plain field's context");
    let composed = context.clone();
    let kept: Rc<RefCell<Option<(ITfComposition, ITfRange)>>> = Rc::default();
    let kept_inside = Rc::clone(&kept);
    let steps = Steps::default();
    let steps_inside = Rc::clone(&steps);
    let sink = composition_sink();
    let started = rig.edit_as_service(&context, TF_ES_READWRITE, move |cookie| {
        match compose(&composed, cookie, "ka", &steps_inside, &sink) {
            Ok(made) => {
                *kept_inside.borrow_mut() = Some(made);
                S_OK
            }
            Err(result) => result,
        }
    });
    print_answers("secret_mid_composition", &steps);
    assert_eq!(started, S_OK);
    // The field holds "other", and the composition goes in at its caret.
    assert_eq!(rig.second_text(), "otherka");
    // The app moves the focus into the secret field while the composition runs.
    rig.focus_first();
    print_answers("secret_mid_composition", &Steps::default());
    let focused = rig.focused_context();
    println!(
        "secret_mid_composition: focus_context={}",
        focused.is_some()
    );
    assert!(
        focused.is_none_or(|focused| focused != context),
        "the framework's focus left the plain field's context"
    );
    let Some((composition, range)) = kept.borrow_mut().take() else {
        panic!("the composition was kept");
    };
    let tried = rig.try_edit_as(rig.service, &context, TF_ES_READWRITE, move |cookie| {
        // SAFETY: the write cookie is this session's.
        let wrote = unsafe { range.SetText(cookie, 0, &units("pw")) };
        // SAFETY: as above.
        let ended = unsafe { composition.EndComposition(cookie) };
        if wrote.is_ok() || ended.is_ok() {
            S_OK
        } else {
            E_FAIL
        }
    });
    println!("late_edit={tried:?}");
    assert_eq!(rig.first_text(), "", "nothing reached the secret");
    assert_eq!(
        rig.second_text(),
        "otherka",
        "nor the field it left, beyond its composed text"
    );
    assert!(rig.trouble().is_empty(), "{:?}", rig.trouble());
}
