//! The window on Windows: its class, its procedure, how it is made and destroyed, and the calls of
//! [`WindowCalls`].
//!
//! Windows keeps one number for a window (`GWLP_USERDATA`): here a counted reference to its
//! [`WindowState`], set once the window is made and taken back at `WM_NCDESTROY`, the last message
//! it gets. No address that a message carries is followed, since any process of the session can
//! send one ([`WindowCalls::suggested_rect`] has Windows copy what is behind one).

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::mem::size_of;
use std::num::NonZero;
use std::rc::Rc;
use std::sync::OnceLock;

use framebind_host::app_config::write_stderr_line;
use framebind_host::boundary::guard_callback;
use framebind_host::host::Log;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, AreDpiAwarenessContextsEqual,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, GetThreadDpiAwarenessContext,
    SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetClientRect,
    GetWindowLongPtrW, IDC_ARROW, LoadCursorW, PostMessageW, RegisterClassExW, SW_HIDE,
    SW_MINIMIZE, SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WM_NCDESTROY, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{HSTRING, PCWSTR, w};

use super::sizing::default_client_px;
use super::state::{WindowCalls, WindowState};
use super::{ShowAs, WM_VSYNC, WindowClient, WindowEvent};
use crate::event_loop::TimerSetting;
use crate::event_loop::waits::{Waits, now_ns};
use crate::messages::window::WindowRect;
use crate::surface::Win32Surface;
use crate::vsync::clock::SystemClock;
use crate::vsync::{VsyncNews, VsyncSource};

/// The entry names of a panic in the procedure and in a step of the loop.
const PROCEDURE_ENTRY: &str = "wnd_proc";
const LOOP_ENTRY: &str = "event_loop";

/// The window's class, for this program only.
const CLASS_NAME: PCWSTR = w!("framebind-window");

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

    fn hwnd(self) -> HWND {
        HWND(std::ptr::with_exposed_provenance_mut(
            self.hwnd.get().cast_unsigned(),
        ))
    }
}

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
        // Owned from here on: whatever fails or panics below, its drop destroys the window.
        let calls = Win32Calls {
            at: Cell::new(Some(at)),
            waits: Rc::clone(waits),
            vsync: RefCell::new(None),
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
    fn drop(&mut self) {
        self.close();
    }
}

/// The calls of one window.
struct Win32Calls {
    /// The window, until it is destroyed.
    at: Cell<Option<WindowRef>>,
    waits: Rc<Waits>,
    /// Until the close. Borrowed for one call of its own only, which runs nothing of a window's.
    vsync: RefCell<Option<VsyncSource>>,
}

impl WindowCalls for Win32Calls {
    fn now_ns(&self) -> i64 {
        now_ns()
    }

    fn set_timer(&self, setting: TimerSetting) -> bool {
        self.waits.set_timer(setting)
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
        let how = match how {
            ShowAs::Shown => SW_SHOWNORMAL,
            ShowAs::Hidden => SW_HIDE,
            ShowAs::Minimised => SW_MINIMIZE,
        };
        // SAFETY: as in `place`; the client has returned (`WindowState::carry_out`).
        let _ = unsafe { ShowWindow(at.hwnd(), how) };
    }

    fn destroy(&self) {
        if let Some(at) = self.at.take() {
            destroy(at);
        }
    }
}

impl Drop for Win32Calls {
    /// For a window whose state was never made: the close path has taken both by the time any
    /// other one drops.
    fn drop(&mut self) {
        self.end_vsync();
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
    let answer = guard_callback(&write_stderr_line, PROCEDURE_ENTRY, None, || {
        let state = state_of(hwnd)?;
        let answer = state.guarded(PROCEDURE_ENTRY, |state| {
            state.message(msg, wparam.0, lparam.0)
        });
        if msg == WM_NCDESTROY {
            forget_state(hwnd);
        }
        answer.flatten()
    });
    match answer {
        Some(answer) => LRESULT(answer),
        // SAFETY: the window and the message are the ones Windows called this with.
        None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Gives the window its state: one reference, which [`forget_state`] takes back.
fn keep_state(at: WindowRef, state: &Rc<WindowState<Win32Calls>>) {
    let kept = Rc::into_raw(Rc::clone(state));
    // SAFETY: the window is this thread's and live: it was just made.
    unsafe {
        SetWindowLongPtrW(
            at.hwnd(),
            GWLP_USERDATA,
            kept.expose_provenance().cast_signed(),
        )
    };
}

/// The state `hwnd` keeps, or `None` before it has one and after its last message.
fn state_of(hwnd: HWND) -> Option<Rc<WindowState<Win32Calls>>> {
    // SAFETY: `hwnd` is the window Windows called its procedure with.
    let kept = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
    if kept == 0 {
        return None;
    }
    let kept: *const WindowState<Win32Calls> =
        std::ptr::with_exposed_provenance(kept.cast_unsigned());
    // SAFETY: only `keep_state` writes the number, for a window of this class, which no other
    // process can do to it, so it is the address of a state whose reference the window holds until
    // `forget_state`. A window's procedure runs on the thread that made it, so the count is not
    // shared. The count goes up for the reference made here, and down when it drops.
    unsafe {
        Rc::increment_strong_count(kept);
        Some(Rc::from_raw(kept))
    }
}

/// Takes back the reference `hwnd` keeps, at its last message.
fn forget_state(hwnd: HWND) {
    // SAFETY: as in `state_of`. The number is 0 from here on, so the reference is taken once.
    let kept = unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
    if kept != 0 {
        let kept: *const WindowState<Win32Calls> =
            std::ptr::with_exposed_provenance(kept.cast_unsigned());
        // SAFETY: the reference `keep_state` gave, which the window held alone.
        let state = unsafe { Rc::from_raw(kept) };
        // A window destroyed from outside the close path is not destroyed again.
        state.calls.at.set(None);
    }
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

/// Destroys the window, which runs its procedure; on the thread that made it.
fn destroy(at: WindowRef) {
    // SAFETY: the window is this thread's and not destroyed: `Win32Calls::destroy`, the one
    // caller, takes it once. Its client is gone (`WindowState::close_with`) or was never made, so
    // nothing draws into it.
    let _ = unsafe { DestroyWindow(at.hwnd()) };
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
pub(super) fn post_close(at: WindowRef) {
    post(at, super::WM_CLOSE);
}

/// Sends the window a message, as another process could, and waits for its answer.
#[cfg(test)]
pub(super) fn send(at: WindowRef, msg: u32, wparam: usize, lparam: isize) {
    use windows::Win32::UI::WindowsAndMessaging::SendMessageW;

    // SAFETY: the messages the tests send are handled by `WindowState::message`, which follows no
    // address, or carry none.
    unsafe { SendMessageW(at.hwnd(), msg, Some(WPARAM(wparam)), Some(LPARAM(lparam))) };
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
