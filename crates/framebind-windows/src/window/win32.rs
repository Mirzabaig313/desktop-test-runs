//! The window on Windows: its class, its procedure, how it is made and destroyed, and the calls of
//! [`WindowCalls`].
//!
//! The procedure finds a window's [`WindowState`] in a table of this thread's ([`WindowTable`]),
//! by the window's handle: the state is put there once the window is made and taken out at
//! `WM_NCDESTROY`, the last message it gets. Neither the window's own number (`GWLP_USERDATA`),
//! which any process of the session can write, nor an address that a message carries is
//! followed ([`WindowCalls::suggested_rect`] has Windows copy what is behind one).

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
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, FillRect, HDC};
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
    IsIconic, LoadCursorW, MB_ICONERROR, MB_OK, MessageBoxW, PostMessageW, RegisterClassExW,
    SHOW_WINDOW_CMD, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetTimer, SetWindowPos, ShowWindow,
    WINDOW_EX_STYLE, WM_NCDESTROY, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{HSTRING, PCWSTR, w};

use super::input::{InputReads, Readings};
use super::sizing::default_client_px;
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
use crate::tsf::win32::TextServices;
use crate::tsf::{NoTextServices, TextServicesPort};
use crate::vsync::clock::SystemClock;
use crate::vsync::{VsyncNews, VsyncSource};

/// The entry names of a panic in the procedure and in a step of the loop.
const PROCEDURE_ENTRY: &str = "wnd_proc";
const LOOP_ENTRY: &str = "event_loop";

/// The window's class, for this program only.
const CLASS_NAME: PCWSTR = w!("framebind-window");

thread_local! {
    /// The states of this thread's windows: a window's procedure runs on the thread that made it.
    static STATES: WindowTable<WindowState<Win32Calls>> = const { WindowTable::new() };
}

/// A window and the program's module, as numbers: they keep nothing alive.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WindowRef {
    hinstance: NonZero<isize>,
    hwnd: NonZero<isize>,
}

impl WindowRef {
    /// The window as the Vulkan backend's surface.
    ///
    /// # Safety
    /// The window is there when a backend is made with the surface, and stays until every one made
    /// with it is dropped: the duty of [`Win32Surface::new`]. A client that drops its backends in
    /// [`WindowClient::close`] keeps it, since the window is destroyed only after that returned.
    pub(crate) unsafe fn surface(self) -> Win32Surface {
        // SAFETY: the caller's duty. The module is the program's own, which is never unloaded.
        unsafe { Win32Surface::new(self.hinstance, self.hwnd) }
    }

    pub(crate) fn hwnd(self) -> HWND {
        HWND(std::ptr::with_exposed_provenance_mut(
            self.hwnd.get().cast_unsigned(),
        ))
    }

    /// The window's key in [`STATES`].
    fn key(self) -> isize {
        self.hwnd.get()
    }
}

impl SurfaceWindow for WindowRef {
    fn same_window(&self, other: &Self) -> bool {
        self.hwnd == other.hwnd
    }
}

/// The sentence of the start-up failure's message box: no backend draws into the window.
const NO_DEVICE_SENTENCE: PCWSTR =
    w!("This app cannot start: no graphics device on this computer can draw its window.");

/// Why there is no window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OpenFailure {
    /// The class was refused.
    Class,
    /// The window was refused.
    Window,
    /// No vsync thread.
    Vsync,
}

/// Makes this process see every display at its own scale (per-monitor awareness, version 2), and
/// says whether it does. It is the process's first call of Windows' window functions: Windows
/// takes one answer for the life of the process, and a window made before it has another. Called
/// again it changes nothing.
pub(crate) fn declare_dpi_awareness() -> bool {
    // SAFETY: the calls take a constant of Windows' own and the context the thread has.
    unsafe {
        // Refused when the process has an answer, which the comparison then reads.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        AreDpiAwarenessContextsEqual(
            GetThreadDpiAwarenessContext(),
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        )
        .as_bool()
    }
}

/// The app's window, on the thread that made it. Dropping it closes it, so it never outlives its
/// owner and its client never outlives it.
pub(crate) struct Window {
    state: Rc<WindowState<Win32Calls>>,
    at: WindowRef,
}

impl Window {
    /// Makes the window, hidden, with `title` and the default size, and its vsync thread. `waits`
    /// is the loop's, which this window's deadline is set on. `client` makes the window's client,
    /// which is told nothing before [`Window::start`]. Lines go to `errors`: the guard's, and
    /// what this Windows lacks.
    ///
    /// # Errors
    /// What Windows refused; no window is left then.
    pub(crate) fn open(
        title: &str,
        waits: &Rc<Waits>,
        errors: &Log,
        client: impl FnOnce(WindowRef) -> Box<dyn WindowClient>,
    ) -> Result<Window, OpenFailure> {
        let module = window_class().ok_or(OpenFailure::Class)?;
        let at = create_hidden(title, module).ok_or(OpenFailure::Window)?;
        guard_window(at, errors);
        // Owned from here on: whatever fails or panics below, its drop destroys the window.
        let calls = Win32Calls {
            at: Cell::new(Some(at)),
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
            // Within `i32`: they come from one.
            state.resized(width_px.cast_signed(), height_px.cast_signed());
        });
    }

    /// What a step of the loop brought, inside the guard.
    pub(crate) fn deliver(&self, event: WindowEvent) {
        self.state.guarded(LOOP_ENTRY, |state| state.deliver(event));
    }

    /// Starts the check run's timer, `delay_ms` from now.
    pub(crate) fn check_in(&self, delay_ms: u32) {
        self.state
            .guarded(LOOP_ENTRY, |state| state.check_in(delay_ms));
    }

    /// Closes the window because the loop's wait failed.
    pub(crate) fn fail(&self) {
        self.state.guarded(LOOP_ENTRY, WindowState::fail);
    }

    /// The close path, once.
    pub(crate) fn close(&self) {
        self.state.guarded(LOOP_ENTRY, WindowState::close);
    }

    /// The process's exit code, once the window is closed.
    pub(crate) fn exit_code(&self) -> Option<i32> {
        self.state.exit_code()
    }

    /// Makes the window's deactivation a move to the background, for an app that asked.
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
    /// Closes the window, and takes its state out of the table when its last message did not: a
    /// window Windows refused to destroy keeps no state for ever.
    fn drop(&mut self) {
        self.close();
        let state = Rc::as_ptr(&self.state);
        drop(STATES.try_with(|states| states.remove(self.at.key(), state)));
    }
}

/// The calls of one window.
pub(crate) struct Win32Calls {
    /// The window, until it is destroyed.
    at: Cell<Option<WindowRef>>,
    waits: Rc<Waits>,
    /// Until the close. Borrowed for one call of its own only, which runs nothing of a window's.
    vsync: RefCell<Option<VsyncSource>>,
    clipboard: Win32Clipboard,
    /// `None` when the framework did not start for the window.
    text: Option<TextServices>,
    /// Ended in the close path, before the window is destroyed.
    manipulation: Win32Manipulation,
    /// The accessibility adapter, made before the window has a state, so before any
    /// `WM_GETOBJECT` reaches it; ended in the close path, before the window is destroyed.
    accessibility: Win32Accessibility,
    /// The text size's and the energy saver's watches, which post to the window
    /// (`crate::settings::win32`); ended before it is destroyed.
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
        // SAFETY: the window is this thread's and not destroyed (`at`). It posts `WM_TIMER` later
        // and sends nothing; no routine is called.
        unsafe { SetTimer(Some(at.hwnd()), CHECK_TIMER_ID, delay_ms, None) != 0 }
    }

    fn erase(&self, context: usize, color: Rgba) {
        let Some(at) = self.at.get() else {
            return;
        };
        let mut area = RECT::default();
        // SAFETY: `area` takes the four numbers; a window that is gone is refused.
        if unsafe { GetClientRect(at.hwnd(), &mut area) }.is_err() {
            return;
        }
        let context = HDC(std::ptr::with_exposed_provenance_mut(context));
        // SAFETY: the brush is made, used once and deleted here. The drawing context is the
        // message's: Windows refuses one that is not a context, and nothing is painted then.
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
        // Its drop ends the thread.
        drop(self.vsync.take());
    }

    fn power_setting(&self, lparam: isize) -> Option<[u8; POWER_SETTING_BYTES]> {
        let mut bytes = [0u8; POWER_SETTING_BYTES];
        // SAFETY: Windows copies the bytes into `bytes`, which is as long as asked and outlives
        // the call, and refuses an address that cannot be read. Nothing here reads that address.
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
        // SAFETY: Windows copies the bytes into `rect`, which is as long as asked and outlives the
        // call, and refuses an address that cannot be read. Nothing here reads that address.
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
        // SAFETY: the window is this thread's and not destroyed (`at`). The call runs the window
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
        // SAFETY: as in `place`; it reads one flag and sends nothing.
        let minimised = unsafe { IsIconic(at.hwnd()) }.as_bool();
        let command = SHOW_WINDOW_CMD(show_command(how, minimised));
        // SAFETY: as in `place`; the client has returned (`WindowState::carry_out`).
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
    /// For a window whose state was never made: the close path has taken both by the time any
    /// other one drops.
    fn drop(&mut self) {
        self.end_vsync();
        self.manipulation.end();
        self.accessibility.end();
        self.destroy();
    }
}

/// The window procedure. Its whole body runs inside the boundary guard, and a panic in what the
/// state does closes the window ([`WindowState::guarded`]). Windows handles what the state does
/// not answer, also after a panic.
extern "system" fn window_procedure(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let answer = guard_callback(&write_line, PROCEDURE_ENTRY, None, || {
        let state = state_of(hwnd)?;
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
        // SAFETY: the window and the message are the ones Windows called this with.
        None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Gives the window its state in [`STATES`], which [`forget_state`] takes out.
fn keep_state(at: WindowRef, state: &Rc<WindowState<Win32Calls>>) {
    // A state no window has: an entry of a destroyed window whose number Windows gave again.
    let stale = STATES.with(|states| states.insert(at.key(), Rc::clone(state)));
    drop(stale);
}

/// The key of `hwnd` in [`STATES`].
fn key_of(hwnd: HWND) -> isize {
    hwnd.0.expose_provenance().cast_signed()
}

/// The state of `hwnd`, or `None` before it has one, after its last message, and while the thread
/// ends.
pub(crate) fn state_of(hwnd: HWND) -> Option<Rc<WindowState<Win32Calls>>> {
    STATES.try_with(|states| states.get(key_of(hwnd))).ok()?
}

/// Takes `state` out of [`STATES`] at its window's last message. A window destroyed from outside
/// the close path is not destroyed again.
fn forget_state(hwnd: HWND, state: &Rc<WindowState<Win32Calls>>) {
    state.calls.at.set(None);
    let taken = STATES.try_with(|states| states.remove(key_of(hwnd), Rc::as_ptr(state)));
    // Its drop, the last when the `Window` went first, runs with the table let go of.
    drop(taken);
}

/// The program's module, with the window class registered for it, or `None` when Windows refused
/// it. The class is the process's, so it is registered once.
fn window_class() -> Option<NonZero<isize>> {
    static MODULE: OnceLock<Option<NonZero<isize>>> = OnceLock::new();
    *MODULE.get_or_init(|| {
        // SAFETY: no name asks for the program's own module, which is never unloaded.
        let module: HINSTANCE = unsafe { GetModuleHandleW(None) }.ok()?.into();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_procedure),
            hInstance: module,
            // SAFETY: an arrow of Windows' own, shared and never freed.
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        // SAFETY: `class` is filled in, its name is a constant and its procedure is in this
        // program; Windows copies what it keeps.
        let atom = unsafe { RegisterClassExW(&class) };
        let module = NonZero::new(module.0.expose_provenance().cast_signed())?;
        (atom != 0).then_some(module)
    })
}

/// A window of the class, hidden, where Windows puts it, with a drawing area of the default size
/// at its display's scale. Its messages go to Windows alone: it has no state so far.
fn create_hidden(title: &str, hinstance: NonZero<isize>) -> Option<WindowRef> {
    let module = std::ptr::with_exposed_provenance_mut(hinstance.get().cast_unsigned());
    // SAFETY: the class is registered (`window_class` gave the module), and the title lives through
    // the call. The messages it sends back find no state, so the procedure touches none.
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
    // The display, and with it the scale, is known only now.
    let dpi = dpi_of(at);
    let (width_px, height_px) = default_client_px(dpi);
    let mut frame = RECT {
        left: 0,
        top: 0,
        right: width_px,
        bottom: height_px,
    };
    // SAFETY: `frame` outlives the call.
    let framed = unsafe {
        AdjustWindowRectExForDpi(
            &mut frame,
            WS_OVERLAPPEDWINDOW,
            false,
            WINDOW_EX_STYLE::default(),
            dpi,
        )
    };
    // A refusal leaves the size Windows chose.
    if framed.is_ok() {
        set_outer_size(at, frame.right - frame.left, frame.bottom - frame.top);
    }
    Some(at)
}

/// Gives the window this size, its frame included. It runs the window procedure.
pub(super) fn set_outer_size(at: WindowRef, width_px: i32, height_px: i32) {
    let keep = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
    // SAFETY: the window is this thread's and live. Nothing of it is borrowed: it has no state so
    // far, or a test calls this with none in use.
    let _ = unsafe { SetWindowPos(at.hwnd(), None, 0, 0, width_px, height_px, keep) };
}

/// What a window gets before it is ever shown: it is kept out of
/// captures, and the session's lock messages come to it. A refusal writes its line on `errors`.
fn guard_window(at: WindowRef, errors: &Log) {
    let affinity = display_affinity(os_build(), ALLOW_SCREENSHOTS);
    if affinity != WDA_NONE && !set_display_affinity(at.hwnd(), affinity) {
        errors(AFFINITY_REFUSED_LINE);
    }
    if !watch_session(at.hwnd()) {
        errors(SESSION_UNWATCHED_LINE);
    }
}

/// Destroys the window, which runs its procedure; on the thread that made it. The session's
/// messages end first.
fn destroy(at: WindowRef) {
    unwatch_session(at.hwnd());
    // SAFETY: the window is this thread's and not destroyed: `Win32Calls::destroy`, the one
    // caller, takes it once. Its client is gone (`WindowState::close_with`) or was never made, so
    // nothing draws into it.
    let _ = unsafe { DestroyWindow(at.hwnd()) };
}

/// Tells the user, in a box of Windows' own, that the app cannot start because no backend draws
/// into its window; `title` is the window's. It runs a loop of its own until the box is closed, so
/// it is called after the window is gone.
pub(crate) fn tell_start_failure(title: &str) {
    // SAFETY: both texts live through the call, and the box has no owner window.
    let _ = unsafe {
        MessageBoxW(
            None,
            NO_DEVICE_SENTENCE,
            &HSTRING::from(title),
            MB_OK | MB_ICONERROR,
        )
    };
}

/// The drawing area's width and height; zeros for a window that is gone.
pub(super) fn client_size(at: WindowRef) -> (u32, u32) {
    let mut rect = RECT::default();
    // SAFETY: `rect` takes the four numbers; a window that is gone is refused.
    let _ = unsafe { GetClientRect(at.hwnd(), &mut rect) };
    let side = |px: i32| u32::try_from(px).unwrap_or(0);
    (side(rect.right), side(rect.bottom))
}

/// The DPI of the window's display, or 0.
fn dpi_of(at: WindowRef) -> u32 {
    // SAFETY: it reads one number; a window that is gone gives 0.
    unsafe { GetDpiForWindow(at.hwnd()) }
}

/// Puts a message that carries nothing in the window's queue, from any thread; false when the
/// queue is full or the window is gone.
fn post(at: WindowRef, msg: u32) -> bool {
    // SAFETY: the message carries no address, and a window that is gone is refused.
    unsafe { PostMessageW(Some(at.hwnd()), msg, WPARAM(0), LPARAM(0)) }.is_ok()
}

/// Asks the window to close, as its close button does, from any thread.
#[cfg(test)]
pub(crate) fn post_close(at: WindowRef) {
    post(at, super::WM_CLOSE);
}

/// Posts the window a `WM_TIMER` of the timer `id`, as Windows does when the timer fires.
#[cfg(test)]
pub(crate) fn post_timer(at: WindowRef, id: usize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::WM_TIMER;

    // SAFETY: the message carries no address, and a window that is gone is refused.
    unsafe { PostMessageW(Some(at.hwnd()), WM_TIMER, WPARAM(id), LPARAM(0)) }.is_ok()
}

/// Sends the window a message, as another process could, and waits for its answer.
#[cfg(test)]
pub(super) fn send(at: WindowRef, msg: u32, wparam: usize, lparam: isize) {
    use windows::Win32::UI::WindowsAndMessaging::SendMessageW;

    // SAFETY: the messages the tests send are handled by `WindowState::message`, which follows no
    // address, or carry none.
    unsafe { SendMessageW(at.hwnd(), msg, Some(WPARAM(wparam)), Some(LPARAM(lparam))) };
}

/// Sends the window `WM_NULL` and waits for its answer, as a graphics driver's call on another
/// thread may: the window procedure answers it with Windows' own.
#[cfg(test)]
pub(crate) fn send_null(at: WindowRef) {
    send(at, 0, 0, 0);
}

/// Whether the window is there.
#[cfg(test)]
pub(super) fn is_window(at: WindowRef) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::IsWindow;

    // SAFETY: it only looks the number up.
    unsafe { IsWindow(Some(at.hwnd())) }.as_bool()
}

/// Whether the window is shown, minimised or not.
#[cfg(test)]
pub(super) fn is_shown(at: WindowRef) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;

    // SAFETY: as in `is_window`.
    unsafe { IsWindowVisible(at.hwnd()) }.as_bool()
}

/// Whether the window fills its display (maximised).
#[cfg(test)]
pub(super) fn is_maximised(at: WindowRef) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::IsZoomed;

    // SAFETY: as in `is_window`.
    unsafe { IsZoomed(at.hwnd()) }.as_bool()
}

/// Maximises the window, as its button does. It runs the window procedure: nothing of the window
/// is borrowed when a test calls it.
#[cfg(test)]
pub(super) fn maximise(at: WindowRef) {
    use windows::Win32::UI::WindowsAndMessaging::SW_MAXIMIZE;

    // SAFETY: the window is this thread's; nothing of it is borrowed.
    let _ = unsafe { ShowWindow(at.hwnd(), SW_MAXIMIZE) };
}

/// Destroys the window outside its close path, as a call of the app's own could. It runs the
/// window procedure: nothing of the window is borrowed when a test calls it.
#[cfg(test)]
pub(super) fn destroy_from_outside(at: WindowRef) {
    // SAFETY: the window is this thread's and live, and nothing of it is borrowed. The test's
    // client makes no backend, so nothing draws into it.
    let _ = unsafe { DestroyWindow(at.hwnd()) };
}

/// Writes the window's own number (`GWLP_USERDATA`), as any process of the session can.
#[cfg(test)]
pub(super) fn forge_user_data(at: WindowRef, value: isize) {
    use windows::Win32::UI::WindowsAndMessaging::{GWLP_USERDATA, SetWindowLongPtrW};

    // SAFETY: the window is this thread's and live, and the number is one nothing here reads.
    unsafe { SetWindowLongPtrW(at.hwnd(), GWLP_USERDATA, value) };
}
