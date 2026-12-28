//! The window's class, its procedure, and the Win32 calls behind [`WindowCalls`].
//!
//! Messages can come from any process of the session, so an address in one is not followed:
//! Windows copies what is there ([`WindowCalls::suggested_rect`]). The one exception is
//! `WM_GETMINMAXINFO` from this thread, which Windows itself sends.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::mem::size_of;
use std::num::NonZero;
use std::rc::Rc;
use std::sync::OnceLock;

use framebind_core::Modifiers;
use framebind_host::boundary::guard_callback;
use framebind_host::host::Log;
use framebind_host::surface::SurfaceWindow;
use framebind_render::color::Rgba;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, FillRect, GetMonitorInfoW, HDC, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, AreDpiAwarenessContextsEqual,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, GetThreadDpiAwarenessContext,
    SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, IDC_ARROW,
    ISMEX_NOSEND, InSendMessageEx, IsIconic, LoadCursorW, MB_ICONERROR, MB_OK, MINMAXINFO,
    MessageBoxW, PostMessageW, RegisterClassExW, SHOW_WINDOW_CMD, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOZORDER, SetTimer, SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WM_GETMINMAXINFO,
    WM_NCDESTROY, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{HSTRING, PCWSTR, w};

use super::input::{InputReads, Readings};
use super::sizing::{AskedSizes, client_px, fitted};
use super::state::{WindowCalls, WindowState};
use super::table::WindowTable;
use super::{CHECK_TIMER_ID, ShowAs, WM_VSYNC, WindowClient, WindowEvent, colorref, show_command};
use crate::accessibility::AccessibilityPort;
use crate::accessibility::win32::Win32Accessibility;
use crate::clipboard::ClipboardPort;
use crate::clipboard::win32::Win32Clipboard;
use crate::event_loop::TimerSetting;
use crate::event_loop::waits::{Waits, now_ns};
use crate::input::win32 as input;
use crate::log_sink::write_line;
use crate::manipulation::ManipulationPort;
use crate::manipulation::win32::Win32Manipulation;
use crate::messages::ScreenPoint;
use crate::messages::window::WindowRect;
use crate::security::win32::{
    os_build, set_display_affinity, set_title_dark, unwatch_session, watch_session,
};
use crate::security::{
    AFFINITY_REFUSED_LINE, ALLOW_SCREENSHOTS, SESSION_UNWATCHED_LINE, WDA_NONE, display_affinity,
    sets_title_bar,
};
use crate::settings::win32::WindowWatches;
use crate::settings::{POWER_SETTING_BYTES, end_watches_then};
use crate::surface::Win32Surface;
use crate::tsf::win32::{TextServices, attach_input_method};
use crate::tsf::{NoTextServices, TextServicesPort};
use crate::vsync::clock::SystemClock;
use crate::vsync::{VsyncNews, VsyncSource};

/// The entry names in a panic's log line.
const PROCEDURE_ENTRY: &str = "wnd_proc";
const LOOP_ENTRY: &str = "event_loop";

const CLASS_NAME: PCWSTR = w!("framebind-window");

thread_local! {
    /// A window's procedure runs on the thread that made the window.
    static STATES: WindowTable<WindowState<Win32Calls>> = const { WindowTable::new() };
}

/// A window and the program's module, as numbers. They keep nothing alive.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WindowRef {
    hinstance: NonZero<isize>,
    hwnd: NonZero<isize>,
}

impl WindowRef {
    /// # Safety
    /// The window exists when a backend is made with the surface, and until every such backend is
    /// dropped, as [`Win32Surface::new`] asks. A client that drops its backends in
    /// [`WindowClient::close`] upholds this.
    pub(crate) unsafe fn surface(self) -> Win32Surface {
        // SAFETY: the caller upholds the contract for the window. The module is the program's own
        // and never unloaded.
        unsafe { Win32Surface::new(self.hinstance, self.hwnd) }
    }

    pub(crate) fn hwnd(self) -> HWND {
        hwnd_of(self.hwnd.get())
    }

    fn key(self) -> isize {
        self.hwnd.get()
    }
}

impl SurfaceWindow for WindowRef {
    fn same_window(&self, other: &Self) -> bool {
        self.hwnd == other.hwnd
    }
}

const NO_DEVICE_SENTENCE: PCWSTR =
    w!("This app cannot start: no graphics device on this computer can draw its window.");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenFailure {
    Class,
    Window,
    /// The vsync thread did not start.
    Vsync,
}

/// Asks for per-monitor DPI awareness (version 2) and returns whether the process has it. Windows
/// takes one answer per process, so call this before anything makes a window.
pub(crate) fn declare_dpi_awareness() -> bool {
    // SAFETY: the calls take a constant of Windows and this thread's own context.
    unsafe {
        // Refused if the process has an answer already. The comparison reads that one.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        AreDpiAwarenessContextsEqual(
            GetThreadDpiAwarenessContext(),
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        )
        .as_bool()
    }
}

/// The app's window. Dropping it closes it.
pub(crate) struct Window {
    state: Rc<WindowState<Win32Calls>>,
    at: WindowRef,
}

impl Window {
    /// Makes a hidden window and its vsync thread. `client` makes the client, which is told nothing
    /// before [`Window::start`].
    ///
    /// # Errors
    /// What Windows refused. No window is left then.
    pub(crate) fn open(
        title: &str,
        sizes: AskedSizes,
        waits: &Rc<Waits>,
        errors: &Log,
        client: impl FnOnce(WindowRef) -> Box<dyn WindowClient>,
    ) -> Result<Window, OpenFailure> {
        let module = window_class().ok_or(OpenFailure::Class)?;
        let at = create_hidden(title, module, sizes.start).ok_or(OpenFailure::Window)?;
        guard_window(at, errors);
        // From here on the drop of `calls` destroys the window if a step fails or panics.
        let calls = Win32Calls {
            at: Cell::new(Some(at)),
            smallest: sizes.smallest,
            waits: Rc::clone(waits),
            vsync: RefCell::new(None),
            clipboard: Win32Clipboard::new(at.key()),
            text: TextServices::start(at.hwnd(), errors),
            manipulation: Win32Manipulation::start(at.hwnd(), errors),
            accessibility: Win32Accessibility::new(at.key(), errors),
            watches: RefCell::new(Some(WindowWatches::new(at.key(), &**errors))),
        };
        let nudge = move || post(at, WM_VSYNC);
        let vsync = VsyncSource::start(SystemClock::find(errors), errors.clone(), nudge)
            .map_err(|_| OpenFailure::Vsync)?;
        calls.vsync.replace(Some(vsync));
        let client = client(at);
        let state = WindowState::new(client, calls, errors.clone(), dpi_of(at));
        let state = Rc::new(state);
        keep_state(at, &state);
        Ok(Window { state, at })
    }

    /// Tells the client its first size. It draws, and asks for the window to be shown.
    pub(crate) fn start(&self) {
        let (width_px, height_px) = client_size(self.at);
        self.state.guarded(LOOP_ENTRY, |state| {
            // They were `i32`s in `client_size`.
            state.resized(width_px.cast_signed(), height_px.cast_signed());
        });
    }

    /// Delivers an event of the loop.
    pub(crate) fn deliver(&self, event: WindowEvent) {
        self.state.guarded(LOOP_ENTRY, |state| state.deliver(event));
    }

    pub(crate) fn check_in(&self, delay_ms: u32) {
        self.state
            .guarded(LOOP_ENTRY, |state| state.check_in(delay_ms));
    }

    /// Closes the window because the loop's wait failed.
    pub(crate) fn fail(&self) {
        self.state.guarded(LOOP_ENTRY, WindowState::fail);
    }

    pub(crate) fn close(&self) {
        self.state.guarded(LOOP_ENTRY, WindowState::close);
    }

    /// The process's exit code, once the window is closed.
    pub(crate) fn exit_code(&self) -> Option<i32> {
        self.state.exit_code()
    }

    /// Makes a lost focus a move to the background.
    pub(crate) fn mask_on_focus_loss(&self, on: bool) {
        self.state.mask_on_focus_loss(on);
    }

    #[cfg(test)]
    pub(crate) fn window_ref(&self) -> WindowRef {
        self.at
    }

    #[cfg(test)]
    pub(crate) fn show(&self, how: ShowAs) {
        self.state.calls.show(how);
    }
}

impl Drop for Window {
    /// Also removes the state if Windows refused to destroy the window.
    fn drop(&mut self) {
        self.close();
        let state = Rc::as_ptr(&self.state);
        drop(STATES.try_with(|states| states.remove(self.at.key(), state)));
    }
}

pub(crate) struct Win32Calls {
    /// `None` once the window is destroyed.
    at: Cell<Option<WindowRef>>,
    /// The smallest drawing area in dp, if the app set one.
    smallest: Option<(i32, i32)>,
    waits: Rc<Waits>,
    /// Borrowed for one call at a time, none of which runs code of the window.
    vsync: RefCell<Option<VsyncSource>>,
    clipboard: Win32Clipboard,
    /// `None` when the text services did not start.
    text: Option<TextServices>,
    /// Ended before the window is destroyed.
    manipulation: Win32Manipulation,
    /// Made before the window has a state, so before any `WM_GETOBJECT` reaches it. Ended before
    /// the window is destroyed.
    accessibility: Win32Accessibility,
    /// They post to the window, so they end before it is destroyed.
    watches: RefCell<Option<WindowWatches>>,
}

impl WindowCalls for Win32Calls {
    fn now_ns(&self) -> i64 {
        now_ns()
    }

    fn set_timer(&self, setting: TimerSetting) -> bool {
        self.waits.set_timer(setting)
    }

    fn set_check_timer(&self, delay_ms: u32) -> bool {
        let Some(at) = self.at.get() else {
            return false;
        };
        // SAFETY: the window is this thread's and not destroyed. No callback is passed.
        unsafe { SetTimer(Some(at.hwnd()), CHECK_TIMER_ID, delay_ms, None) != 0 }
    }

    fn erase(&self, context: usize, color: Rgba) {
        let Some(at) = self.at.get() else {
            return;
        };
        let mut area = RECT::default();
        // SAFETY: `area` outlives the call. A window that is gone is refused.
        if unsafe { GetClientRect(at.hwnd(), &mut area) }.is_err() {
            return;
        }
        let context = HDC(std::ptr::with_exposed_provenance_mut(context));
        // SAFETY: the brush is made, used once and deleted here. Windows refuses a `context` that
        // is no drawing context.
        unsafe {
            let brush = CreateSolidBrush(COLORREF(colorref(color)));
            if !brush.is_invalid() {
                FillRect(context, &area, brush);
                let _ = DeleteObject(brush.into());
            }
        }
    }

    fn ask_tick(&self) {
        if let Some(vsync) = &*self.vsync.borrow() {
            vsync.ask();
        }
    }

    fn vsync_news(&self) -> VsyncNews {
        let vsync = self.vsync.borrow();
        vsync.as_ref().map_or(VsyncNews::Nothing, VsyncSource::news)
    }

    fn end_vsync(&self) {
        // The drop ends the thread.
        drop(self.vsync.take());
    }

    fn power_setting(&self, lparam: isize) -> Option<[u8; POWER_SETTING_BYTES]> {
        let mut bytes = [0u8; POWER_SETTING_BYTES];
        // SAFETY: `bytes` is as long as the call is told and outlives it. Windows refuses an
        // address that cannot be read.
        let copied = unsafe {
            ReadProcessMemory(
                GetCurrentProcess(),
                std::ptr::with_exposed_provenance(lparam.cast_unsigned()),
                bytes.as_mut_ptr().cast::<c_void>(),
                POWER_SETTING_BYTES,
                None,
            )
        };
        copied.ok().map(|()| bytes)
    }

    fn suggested_rect(&self, lparam: isize) -> [i32; 4] {
        let mut rect = RECT::default();
        // SAFETY: `rect` is as long as the call is told and outlives it. Windows refuses an address
        // that cannot be read.
        let copied = unsafe {
            ReadProcessMemory(
                GetCurrentProcess(),
                std::ptr::with_exposed_provenance(lparam.cast_unsigned()),
                (&raw mut rect).cast::<c_void>(),
                size_of::<RECT>(),
                None,
            )
        };
        match copied {
            Ok(()) => [rect.left, rect.top, rect.right, rect.bottom],
            Err(_) => [0; 4],
        }
    }

    fn place(&self, rect: WindowRect) {
        let Some(at) = self.at.get() else {
            return;
        };
        // SAFETY: the window is this thread's and not destroyed. The call runs the window
        // procedure, and nothing is borrowed here (`WindowState::dpi_message`).
        let _ = unsafe {
            SetWindowPos(
                at.hwnd(),
                None,
                rect.left_px,
                rect.top_px,
                rect.width_px,
                rect.height_px,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
    }

    fn show(&self, how: ShowAs) {
        let Some(at) = self.at.get() else {
            return;
        };
        // SAFETY: as in `place`.
        let minimised = unsafe { IsIconic(at.hwnd()) }.as_bool();
        let command = SHOW_WINDOW_CMD(show_command(how, minimised));
        // SAFETY: as in `place`. The client has returned (`WindowState::carry_out`).
        let _ = unsafe { ShowWindow(at.hwnd(), command) };
    }

    fn destroy(&self) {
        if let Some(at) = self.at.take() {
            end_watches_then(&self.watches, || destroy(at));
        }
    }

    fn set_cursor(&self, system_cursor: u16) {
        input::show_cursor(system_cursor);
    }

    fn clipboard(&self) -> &dyn ClipboardPort {
        &self.clipboard
    }

    fn text_services(&self) -> &dyn TextServicesPort {
        match &self.text {
            Some(text) => text,
            None => &NoTextServices,
        }
    }

    fn attach_input_method(&self, attach: bool) -> bool {
        self.at
            .get()
            .is_some_and(|at| attach_input_method(at.hwnd(), attach))
    }

    fn post_close(&self) {
        if let Some(at) = self.at.get() {
            post(at, super::WM_CLOSE);
        }
    }

    fn manipulation(&self) -> &dyn ManipulationPort {
        &self.manipulation
    }

    fn accessibility(&self) -> &dyn AccessibilityPort {
        &self.accessibility
    }

    fn set_title_dark(&self, dark: bool) {
        if let Some(at) = self.at.get()
            && sets_title_bar(os_build())
        {
            let _ = set_title_dark(at.hwnd(), dark);
        }
    }
}

impl InputReads for Win32Calls {
    fn pointer_readings(&self, id: u16, history: bool, into: &mut Readings) {
        input::pointer_readings(id, history, into);
    }

    fn client_origin(&self) -> Option<ScreenPoint> {
        input::client_origin(self.at.get()?.hwnd())
    }

    fn mouse_is_pointer(&self) -> bool {
        input::mouse_is_pointer()
    }

    fn message_position(&self) -> ScreenPoint {
        input::message_position()
    }

    fn modifiers(&self) -> Modifiers {
        input::modifiers_held()
    }

    fn base_character(&self, virtual_key: u16) -> Option<char> {
        input::key_character(virtual_key)
    }

    fn wheel_units(&self, horizontal: bool) -> u32 {
        input::wheel_units(horizontal)
    }
}

impl Drop for Win32Calls {
    /// For a window that never got a state. Otherwise the close path has ended all of these before.
    fn drop(&mut self) {
        self.end_vsync();
        self.manipulation.end();
        self.accessibility.end();
        self.destroy();
    }
}

/// The window procedure. A panic must not unwind into Windows. One in the state's code also closes
/// the window ([`WindowState::guarded`]).
extern "system" fn window_procedure(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let answer = guard_callback(&write_line, PROCEDURE_ENTRY, None, || {
        let state = state_of(hwnd)?;
        if msg == WM_GETMINMAXINFO {
            return state
                .calls
                .smallest
                .is_some_and(|smallest| tell_smallest(hwnd, lparam, smallest))
                .then_some(0);
        }
        let answer = state.guarded(PROCEDURE_ENTRY, |state| {
            state.message(msg, wparam.0, lparam.0)
        });
        if msg == WM_NCDESTROY {
            forget_state(hwnd, &state);
        }
        answer.flatten()
    });
    match answer {
        Some(answer) => LRESULT(answer),
        // SAFETY: these are the arguments Windows called this procedure with.
        None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Adds the window's state to [`STATES`].
fn keep_state(at: WindowRef, state: &Rc<WindowState<Win32Calls>>) {
    // Left over from a destroyed window with the same handle.
    let stale = STATES.with(|states| states.insert(at.key(), Rc::clone(state)));
    drop(stale);
}

fn key_of(hwnd: HWND) -> isize {
    hwnd.0.expose_provenance().cast_signed()
}

/// The window whose handle is the number `key`. It may be gone.
pub(crate) fn hwnd_of(key: isize) -> HWND {
    HWND(std::ptr::with_exposed_provenance_mut(key.cast_unsigned()))
}

/// `None` before the window has a state, after its last message, and while the thread ends.
pub(crate) fn state_of(hwnd: HWND) -> Option<Rc<WindowState<Win32Calls>>> {
    STATES.try_with(|states| states.get(key_of(hwnd))).ok()?
}

/// Removes the state at the window's last message. A window that something else destroyed is not
/// destroyed again.
fn forget_state(hwnd: HWND, state: &Rc<WindowState<Win32Calls>>) {
    state.calls.at.set(None);
    let taken = STATES.try_with(|states| states.remove(key_of(hwnd), Rc::as_ptr(state)));
    // Dropped after the table's borrow has ended.
    drop(taken);
}

/// Registers the window class once per process and returns the program's module.
fn window_class() -> Option<NonZero<isize>> {
    static MODULE: OnceLock<Option<NonZero<isize>>> = OnceLock::new();
    *MODULE.get_or_init(|| {
        // SAFETY: without a name the call returns the program's own module, which is never
        // unloaded.
        let module: HINSTANCE = unsafe { GetModuleHandleW(None) }.ok()?.into();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_procedure),
            hInstance: module,
            // SAFETY: the arrow is Windows' own, shared and never freed.
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        // SAFETY: `class` is filled in, its name is a constant, and its procedure is in this
        // program. Windows copies what it keeps.
        let atom = unsafe { RegisterClassExW(&class) };
        let module = NonZero::new(module.0.expose_provenance().cast_signed())?;
        (atom != 0).then_some(module)
    })
}

/// Answers `WM_GETMINMAXINFO` with the smallest size of the window. False when it wrote nothing.
///
/// Its address is followed, unlike that of any other message, and so only when no other thread or
/// process sent it. Windows lets nobody post this message, since it carries an address
/// (`ERROR_MESSAGE_SYNC_ONLY`), so what is left is Windows' own code, as it sizes the window.
fn tell_smallest(hwnd: HWND, lparam: LPARAM, smallest_dp: (i32, i32)) -> bool {
    // SAFETY: the call only asks about the message that is being handled.
    let from_this_thread = unsafe { InSendMessageEx(None) } == ISMEX_NOSEND;
    let info: *mut MINMAXINFO = std::ptr::with_exposed_provenance_mut(lparam.0.cast_unsigned());
    if !from_this_thread || info.is_null() || !info.is_aligned() {
        return false;
    }
    // SAFETY: the window is live while it gets a message.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let Some(window_px) = outer_px(client_px(smallest_dp, dpi), dpi) else {
        return false;
    };
    // Else the window could not be made to fit its screen.
    let (width_px, height_px) = fitted(window_px, free_px(hwnd));
    let smallest = POINT {
        x: width_px,
        y: height_px,
    };
    // SAFETY: Windows sent the message itself, so the address is its filled-in `MINMAXINFO`, which
    // lives until this returns and which nothing else uses meanwhile.
    unsafe { (*info).ptMinTrackSize = smallest };
    true
}

/// The size of a window with its frame. `None` when Windows refuses to say.
fn outer_px((width_px, height_px): (i32, i32), dpi: u32) -> Option<(i32, i32)> {
    let mut frame = RECT {
        left: 0,
        top: 0,
        right: width_px,
        bottom: height_px,
    };
    // SAFETY: `frame` outlives the call.
    unsafe {
        AdjustWindowRectExForDpi(
            &mut frame,
            WS_OVERLAPPEDWINDOW,
            false,
            WINDOW_EX_STYLE::default(),
            dpi,
        )
    }
    .ok()?;
    Some((frame.right - frame.left, frame.bottom - frame.top))
}

/// The size of the screen around the window, without the taskbar.
fn free_px(hwnd: HWND) -> Option<(i32, i32)> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the window is live, and `info` has its size filled in and outlives the call.
    let is_known = unsafe {
        let screen = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(screen, &mut info)
    };
    let free = info.rcWork;
    is_known
        .as_bool()
        .then_some((free.right - free.left, free.bottom - free.top))
}

/// Makes a hidden window whose drawing area is `start_dp` at its display's scale. It has no state
/// yet, so Windows handles its messages.
fn create_hidden(
    title: &str,
    hinstance: NonZero<isize>,
    start_dp: (i32, i32),
) -> Option<WindowRef> {
    let module = std::ptr::with_exposed_provenance_mut(hinstance.get().cast_unsigned());
    // SAFETY: the class is registered, and the title outlives the call. The messages sent meanwhile
    // find no state.
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            CLASS_NAME,
            &HSTRING::from(title),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            None,
            None,
            Some(HINSTANCE(module)),
            None,
        )
    }
    .ok()?;
    let at = WindowRef {
        hinstance,
        hwnd: NonZero::new(hwnd.0.expose_provenance().cast_signed())?,
    };
    // The display and its scale are known only now.
    let dpi = dpi_of(at);
    // If refused, the window keeps the size Windows chose.
    if let Some(window_px) = outer_px(client_px(start_dp, dpi), dpi) {
        let (width_px, height_px) = fitted(window_px, free_px(at.hwnd()));
        set_outer_size(at, width_px, height_px);
    }
    Some(at)
}

/// The size includes the frame. Runs the window procedure.
pub(super) fn set_outer_size(at: WindowRef, width_px: i32, height_px: i32) {
    let keep = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
    // SAFETY: the window is this thread's and live. Nothing of it is borrowed: it has no state yet,
    // or a test calls this between uses.
    let _ = unsafe { SetWindowPos(at.hwnd(), None, 0, 0, width_px, height_px, keep) };
}

/// Keeps the window out of captures and asks for the session's lock messages, before it is ever
/// shown.
fn guard_window(at: WindowRef, errors: &Log) {
    let affinity = display_affinity(os_build(), ALLOW_SCREENSHOTS);
    if affinity != WDA_NONE && !set_display_affinity(at.hwnd(), affinity) {
        errors(AFFINITY_REFUSED_LINE);
    }
    if !watch_session(at.hwnd()) {
        errors(SESSION_UNWATCHED_LINE);
    }
}

/// Destroys the window, which runs its procedure.
fn destroy(at: WindowRef) {
    unwatch_session(at.hwnd());
    // SAFETY: the window is this thread's. `Win32Calls::destroy`, the only caller, takes it once.
    // Its client is closed or was never made, so nothing draws into it.
    let _ = unsafe { DestroyWindow(at.hwnd()) };
}

/// Shows a message box that says why the app cannot start. It runs a loop of its own until the user
/// closes it, so call it after the window is gone.
pub(crate) fn tell_start_failure(title: &str) {
    // SAFETY: both texts outlive the call, and the box has no owner window.
    let _ = unsafe {
        MessageBoxW(
            None,
            NO_DEVICE_SENTENCE,
            &HSTRING::from(title),
            MB_OK | MB_ICONERROR,
        )
    };
}

/// The drawing area's width and height, or zeros for a window that is gone.
pub(super) fn client_size(at: WindowRef) -> (u32, u32) {
    let mut rect = RECT::default();
    // SAFETY: `rect` outlives the call. A window that is gone is refused.
    let _ = unsafe { GetClientRect(at.hwnd(), &mut rect) };
    let side = |px: i32| u32::try_from(px).unwrap_or(0);
    (side(rect.right), side(rect.bottom))
}

/// 0 for a window that is gone.
fn dpi_of(at: WindowRef) -> u32 {
    // SAFETY: no pointer but the handle. A window that is gone gives 0.
    unsafe { GetDpiForWindow(at.hwnd()) }
}

/// Posts a message without data, from any thread. False when the queue is full or the window is
/// gone.
fn post(at: WindowRef, msg: u32) -> bool {
    // SAFETY: the message carries no address, and a window that is gone is refused.
    unsafe { PostMessageW(Some(at.hwnd()), msg, WPARAM(0), LPARAM(0)) }.is_ok()
}

/// Asks the window to close, from any thread.
#[cfg(test)]
pub(crate) fn post_close(at: WindowRef) {
    post(at, super::WM_CLOSE);
}

/// Posts a `WM_TIMER`, as Windows does when the timer fires.
#[cfg(test)]
pub(crate) fn post_timer(at: WindowRef, id: usize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::WM_TIMER;

    // SAFETY: the message carries no address, and a window that is gone is refused.
    unsafe { PostMessageW(Some(at.hwnd()), WM_TIMER, WPARAM(id), LPARAM(0)) }.is_ok()
}

/// Sends a message, as another process could, and waits for the answer.
#[cfg(test)]
pub(super) fn send(at: WindowRef, msg: u32, wparam: usize, lparam: isize) {
    use windows::Win32::UI::WindowsAndMessaging::SendMessageW;

    // SAFETY: `WindowState::message` handles these messages and follows no address.
    unsafe { SendMessageW(at.hwnd(), msg, Some(WPARAM(wparam)), Some(LPARAM(lparam))) };
}

/// Sends `WM_NULL`, as a graphics driver's call on another thread may.
#[cfg(test)]
pub(crate) fn send_null(at: WindowRef) {
    send(at, 0, 0, 0);
}

#[cfg(test)]
pub(super) fn is_window(at: WindowRef) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::IsWindow;

    // SAFETY: it only looks the handle up.
    unsafe { IsWindow(Some(at.hwnd())) }.as_bool()
}

/// True for a minimised window too.
#[cfg(test)]
pub(super) fn is_shown(at: WindowRef) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

    // SAFETY: as in `is_window`.
    unsafe { IsWindowVisible(at.hwnd()) }.as_bool()
}

#[cfg(test)]
pub(super) fn is_maximised(at: WindowRef) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::IsZoomed;

    // SAFETY: as in `is_window`.
    unsafe { IsZoomed(at.hwnd()) }.as_bool()
}

/// Runs the window procedure.
#[cfg(test)]
pub(super) fn maximise(at: WindowRef) {
    use windows::Win32::UI::WindowsAndMessaging::SW_MAXIMIZE;

    // SAFETY: the window is this thread's, and nothing of it is borrowed.
    let _ = unsafe { ShowWindow(at.hwnd(), SW_MAXIMIZE) };
}

/// Destroys the window outside its close path, as the app's own code could.
#[cfg(test)]
pub(super) fn destroy_from_outside(at: WindowRef) {
    // SAFETY: the window is this thread's and live, and nothing of it is borrowed. The test's
    // client makes no backend, so nothing draws into it.
    let _ = unsafe { DestroyWindow(at.hwnd()) };
}

/// Writes `GWLP_USERDATA`, as any process of the session can.
#[cfg(test)]
pub(super) fn forge_user_data(at: WindowRef, value: isize) {
    use windows::Win32::UI::WindowsAndMessaging::{GWLP_USERDATA, SetWindowLongPtrW};

    // SAFETY: the window is this thread's and live, and nothing reads the number.
    unsafe { SetWindowLongPtrW(at.hwnd(), GWLP_USERDATA, value) };
}
