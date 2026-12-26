//! The Text Services Framework for real, on a real window of the test app, for GitHub's Windows
//! machine. No input method is known to be installed there, so each test acts as a text service
//! does, through the framework's own interfaces: an edit session of the test's, in which it
//! inserts, composes or reads. The framework then calls the store as it would for an input
//! method: its locks, its sink, its methods.
//!
//! Each test holds the one real window of the process (`real_window`), enters the thread's COM
//! apartment before its window, as the start does, and bounds every pump.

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
use windows::Win32::UI::TextServices::{
    CLSID_TF_ThreadMgr, ITextStoreACP, ITextStoreACPSink, ITextStoreACPSink_Vtbl, ITfComposition,
    ITfCompositionSink, ITfContext, ITfContextComposition, ITfEditSession, ITfEditSession_Vtbl,
    ITfInsertAtSelection, ITfRange, ITfThreadMgr, TEXT_STORE_LOCK_FLAGS,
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
use crate::window::win32::{Window, declare_dpi_awareness};

/// The most turns a pump takes, each ended by the deadline timer 10 ms on: no wait is for ever.
const TURNS: u32 = 100;

const VK_A: u16 = 0x41;
const VK_B: u16 = 0x42;

/// A real window of the test app with its first field of `kind`, the thread manager the test's
/// edit sessions go through, and its client id.
struct Rig {
    window: Window,
    waits: Rc<Waits>,
    typist: Rc<RefCell<Typist>>,
    thread: ITfThreadMgr,
    client: u32,
    lines: Arc<std::sync::Mutex<Vec<String>>>,
    log: Log,
    /// Ends after every object above: fields drop in their order.
    _apartment: Option<Apartment>,
    _alone: std::sync::MutexGuard<'static, ()>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        // SAFETY: the one `Activate` of `rig`, on this thread.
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
    let window = Window::open("framebind-tsf-test", &waits, &log.clone(), |_| {
        Box::new(Client {
            typist: client_typist,
            record: Rc::new(Record::default()),
        })
    })
    .unwrap_or_else(|failure| panic!("no window: {failure:?}"));
    window.start();
    // SAFETY: no outer object; the thread is the apartment entered above.
    let thread: ITfThreadMgr =
        unsafe { CoCreateInstance(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER) }
            .unwrap_or_else(|error| panic!("no thread manager: {error}"));
    // SAFETY: this thread's thread manager; `Rig`'s drop deactivates it.
    let client = unsafe { thread.Activate() }.unwrap_or_else(|error| panic!("{error}"));
    Rig {
        window,
        waits,
        typist,
        thread,
        client,
        lines,
        log,
        _apartment: apartment,
        _alone: alone,
    }
}

impl Rig {
    /// Runs turns of the loop until `done` holds, [`TURNS`] at most.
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

    /// The window in front with the keyboard's focus, where the framework's focus follows it;
    /// the test fails here otherwise.
    fn in_front(&self) {
        let at = self.window.window_ref();
        let corner = client_origin(at.hwnd()).expect("the client area's place");
        // Well inside the client area, which opens far larger.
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

    /// The app's code gives the first field the focus; the window's turn tells the framework.
    fn focus_first(&self) {
        self.typist.borrow_mut().focus_first();
        self.window.deliver(WindowEvent::Wake);
        self.pump_until(|_| false);
    }

    /// The app's code gives the second field, a plain one, the focus; the window's turn tells the
    /// framework.
    fn focus_second(&self) {
        self.typist.borrow_mut().focus_second();
        self.window.deliver(WindowEvent::Wake);
        self.pump_until(|_| false);
    }

    fn second_text(&self) -> String {
        self.typist.borrow_mut().second_text()
    }

    /// A store of this window, as its text services make one, through the crate's interface.
    fn store(&self) -> ITextStoreACP {
        object::new(self.window.window_ref().hwnd(), self.log.clone())
            .cast()
            .unwrap_or_else(|error| panic!("no ITextStoreACP: {error}"))
    }

    /// The context of the framework's focus, `None` when its document manager holds none.
    fn focused_context(&self) -> Option<ITfContext> {
        // SAFETY: this thread's activated thread manager.
        let manager = unsafe { self.thread.GetFocus() }.ok()?;
        // SAFETY: a document manager of this thread.
        unsafe { manager.GetTop() }.ok()
    }

    /// Runs `body` in a synchronous edit session of `flags` on `context`, as a text service
    /// does; the session's own result.
    fn edit(
        &self,
        context: &ITfContext,
        flags: TF_CONTEXT_EDIT_CONTEXT_FLAGS,
        body: impl FnOnce(u32) -> HRESULT + 'static,
    ) -> HRESULT {
        self.try_edit(context, flags, body)
            .unwrap_or_else(|error| panic!("no edit session: {error}"))
    }

    /// [`Rig::edit`], with the framework's refusal of the session given back.
    fn try_edit(
        &self,
        context: &ITfContext,
        flags: TF_CONTEXT_EDIT_CONTEXT_FLAGS,
        body: impl FnOnce(u32) -> HRESULT + 'static,
    ) -> windows::core::Result<HRESULT> {
        let session = session(body);
        let flags = TF_CONTEXT_EDIT_CONTEXT_FLAGS(flags.0 | TF_ES_SYNC.0);
        // SAFETY: the test's client id on this thread; the session is held through the call.
        unsafe { context.RequestEditSession(self.client, Some(&session), flags) }
    }

    fn first_text(&self) -> String {
        self.typist.borrow_mut().first_text()
    }

    /// The first field's composing range.
    fn composing(&self) -> Option<(usize, usize)> {
        let typist = self.typist.borrow();
        let app = typist.fixture.driver.core.app();
        app.ime_selection()
            .and_then(|(selection, _)| selection.composing)
    }

    /// The lines that say something went wrong with the text services: a panic, or no framework.
    fn trouble(&self) -> Vec<String> {
        let mut lines = framebind_host::testing::lines(&self.lines);
        lines.retain(|line| line.starts_with("panic=") || line == "limit=text_services");
        lines
    }
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// The selected text of `context`, read in a session as reconversion reads it; `None` when the
/// framework refuses a step.
fn read_selection(rig: &Rig, context: &ITfContext) -> Option<String> {
    let read = context.clone();
    let text = Rc::new(RefCell::new(None));
    let text_inside = Rc::clone(&text);
    let tried = rig.try_edit(context, TF_ES_READ, move |cookie| {
        let mut selection = [TF_SELECTION::default()];
        let mut fetched = 0;
        // SAFETY: the session's read cookie, inside the session; one place for one selection.
        let found = unsafe {
            read.GetSelection(cookie, TF_DEFAULT_SELECTION, &mut selection, &mut fetched)
        };
        if found.is_err() || fetched != 1 {
            return code(&found);
        }
        // SAFETY: the framework wrote the range with a reference of its own, taken once here.
        let Some(range) = (unsafe { ManuallyDrop::take(&mut selection[0].range) }) else {
            return E_FAIL;
        };
        let mut units = [0_u16; 32];
        let mut count = 0;
        // SAFETY: the read cookie, and a buffer of 32 units with its count's place.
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

/// The steps of a session, each named with its result, for a run to print.
type Steps = Rc<RefCell<Vec<(&'static str, HRESULT)>>>;

/// The result of a call of the framework, for the steps.
fn code<T>(result: &windows::core::Result<T>) -> HRESULT {
    result
        .as_ref()
        .map_or_else(windows::core::Error::code, |_| S_OK)
}

/// Starts a composition at the selection of `context` and composes `text` in it, as an input
/// method does, inside the session of `cookie`; each step goes to `steps`.
fn compose(
    context: &ITfContext,
    cookie: u32,
    text: &str,
    steps: &Steps,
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
    // SAFETY: the session's cookie, inside the session, for each call below.
    let range = unsafe { insert.InsertTextAtSelection(cookie, TF_IAS_QUERYONLY, &[]) };
    step("insert_query", code(&range))?;
    let range = range.map_err(|error| error.code())?;
    // SAFETY: as above.
    let composition =
        unsafe { composer.StartComposition(cookie, Some(&range), None::<&ITfCompositionSink>) };
    step("start_composition", code(&composition))?;
    let composition = composition.map_err(|error| error.code())?;
    // SAFETY: as above.
    let set = unsafe { range.SetText(cookie, 0, &units(text)) };
    step("set_text", code(&set))?;
    Ok((composition, range))
}

/// Prints what the framework and the store answered other than `S_OK` since the last print, for
/// the run's log: the steps of a session, the store's refusals by their method's line, and the
/// focus's calls.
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

/// The focus's calls and their answers since the last take (`FOCUS_CALLS`).
fn take_focus_calls() -> Vec<(&'static str, i32)> {
    std::mem::take(
        &mut *super::super::win32::FOCUS_CALLS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
}

/// What a session runs, with its edit cookie.
type Body = Box<dyn FnOnce(u32) -> HRESULT>;

/// An edit session of the test's own (`ITfEditSession`), written out by hand: `body` runs once,
/// with the session's edit cookie.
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
    // SAFETY: the block starts with the method table, and its one reference goes to the value made
    // here, whose drop calls `session_release`.
    unsafe { ITfEditSession::from_raw(Box::into_raw(object).cast()) }
}

/// # Safety
/// COM's: `this` is a held session; `iid` may be read and `found` written.
unsafe extern "system" fn session_query_interface(
    this: *mut c_void,
    iid: *const GUID,
    found: *mut *mut c_void,
) -> HRESULT {
    if iid.is_null() || found.is_null() {
        return E_POINTER;
    }
    // SAFETY: neither is null (the caller's duty for the rest).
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
/// COM's: `this` is a held session.
unsafe extern "system" fn session_add_ref(this: *mut c_void) -> u32 {
    // SAFETY: the caller's duty.
    let references = unsafe { &(*this.cast::<Session>()).references };
    references.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
}

/// # Safety
/// COM's: `this` is a held session, and the caller gives up one reference.
unsafe extern "system" fn session_release(this: *mut c_void) -> u32 {
    let block = this.cast::<Session>();
    // SAFETY: the caller's duty.
    let left = unsafe { &(*block).references }.fetch_sub(1, Ordering::Release) - 1;
    if left == 0 {
        fence(Ordering::Acquire);
        // SAFETY: the last reference, of a block `session` made with `Box::into_raw`.
        drop(unsafe { Box::from_raw(block) });
    }
    left
}

/// # Safety
/// COM's: `this` is a held session.
unsafe extern "system" fn do_edit_session(this: *mut c_void, cookie: u32) -> HRESULT {
    // SAFETY: the caller's duty.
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
    // The empty document manager's context has no text store: a session on it reads nothing,
    // and the window's store is not called.
    match rig.focused_context() {
        Some(context) => {
            let read = read_selection(&rig, &context);
            // Only the length: a test prints no text of a field (rule 7).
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
        // SAFETY: the session's write cookie, inside the session.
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
    println!("composition: client={}", rig.client);
    rig.in_front();
    rig.focus_first();
    let context = rig.focused_context().expect("the field's context");
    let composed = context.clone();
    let typist = Rc::clone(&rig.typist);
    let seen = Rc::new(Cell::new(None));
    let seen_inside = Rc::clone(&seen);
    let steps = Steps::default();
    let steps_inside = Rc::clone(&steps);
    let result = rig.edit(&context, TF_ES_READWRITE, move |cookie| {
        let (composition, _range) = match compose(&composed, cookie, "ka", &steps_inside) {
            Ok(made) => made,
            Err(result) => return result,
        };
        {
            let typist = typist.borrow();
            let app = typist.fixture.driver.core.app();
            seen_inside.set(app.ime_selection().and_then(|(s, _)| s.composing));
        }
        // SAFETY: the session's write cookie, inside the session.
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

/// `AdviseSink` while another sink is advised, and `UnadviseSink` of one that is not.
const CONNECT_E_ADVISELIMIT: HRESULT = HRESULT(0x8004_0201_u32.cast_signed());
const CONNECT_E_NOCONNECTION: HRESULT = HRESULT(0x8004_0200_u32.cast_signed());

/// A sink of the test's own (`ITextStoreACPSink`) that answers every call `S_OK`.
#[repr(C)]
struct Sink {
    methods: &'static ITextStoreACPSink_Vtbl,
    references: AtomicU32,
}

static SINK_METHODS: ITextStoreACPSink_Vtbl = ITextStoreACPSink_Vtbl {
    base__: IUnknown_Vtbl {
        QueryInterface: sink_query_interface,
        AddRef: sink_add_ref,
        Release: sink_release,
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

fn sink() -> ITextStoreACPSink {
    let object = Box::new(Sink {
        methods: &SINK_METHODS,
        references: AtomicU32::new(1),
    });
    // SAFETY: the block starts with the method table, and its one reference goes to the value made
    // here, whose drop calls `sink_release`.
    unsafe { ITextStoreACPSink::from_raw(Box::into_raw(object).cast()) }
}

/// # Safety
/// COM's: `this` is a held sink; `iid` may be read and `found` written.
unsafe extern "system" fn sink_query_interface(
    this: *mut c_void,
    iid: *const GUID,
    found: *mut *mut c_void,
) -> HRESULT {
    if iid.is_null() || found.is_null() {
        return E_POINTER;
    }
    // SAFETY: neither is null (the caller's duty for the rest).
    unsafe {
        if ![ITextStoreACPSink::IID, IUnknown::IID].contains(&*iid) {
            found.write(ptr::null_mut());
            return E_NOINTERFACE;
        }
        sink_add_ref(this);
        found.write(this);
    }
    S_OK
}

/// # Safety
/// COM's: `this` is a held sink.
unsafe extern "system" fn sink_add_ref(this: *mut c_void) -> u32 {
    // SAFETY: the caller's duty.
    let references = unsafe { &(*this.cast::<Sink>()).references };
    references.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
}

/// # Safety
/// COM's: `this` is a held sink, and the caller gives up one reference.
unsafe extern "system" fn sink_release(this: *mut c_void) -> u32 {
    let block = this.cast::<Sink>();
    // SAFETY: the caller's duty.
    let left = unsafe { &(*block).references }.fetch_sub(1, Ordering::Release) - 1;
    if left == 0 {
        fence(Ordering::Acquire);
        // SAFETY: the last reference, of a block `sink` made with `Box::into_raw`.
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
        // SAFETY: the store and the sinks are held; the iid is a value on this stack.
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
    // SAFETY: the store is held; each call hands it null places, which it must refuse.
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
    println!("secret_mid_composition: client={}", rig.client);
    rig.in_front();
    rig.focus_second();
    let context = rig.focused_context().expect("the plain field's context");
    let composed = context.clone();
    let kept: Rc<RefCell<Option<(ITfComposition, ITfRange)>>> = Rc::default();
    let kept_inside = Rc::clone(&kept);
    let steps = Steps::default();
    let steps_inside = Rc::clone(&steps);
    let started = rig.edit(&context, TF_ES_READWRITE, move |cookie| {
        match compose(&composed, cookie, "ka", &steps_inside) {
            Ok(made) => {
                *kept_inside.borrow_mut() = Some(made);
                S_OK
            }
            Err(result) => result,
        }
    });
    print_answers("secret_mid_composition", &steps);
    assert_eq!(started, S_OK);
    assert_eq!(rig.second_text(), "ka");
    // The app moves the focus into the secret while the composition runs.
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
    let tried = rig.try_edit(&context, TF_ES_READWRITE, move |cookie| {
        // SAFETY: the session's write cookie, inside the session.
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
        "ka",
        "nor the field it left, beyond its composed text"
    );
    assert!(rig.trouble().is_empty(), "{:?}", rig.trouble());
}
