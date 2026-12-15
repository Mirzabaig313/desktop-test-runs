//! The app's window, and the seam that joins it to the app.
//!
//! **The seam is [`WindowClient`].** The window tells its client what happened, one
//! [`WindowEvent`] at a time, and the client answers what Windows does next ([`Answer`]: the next
//! wake, and at most one thing to do to the window). Nothing in this crate implements it outside
//! the tests, so no window opens. What fills it is a small adapter over the desktop driver (today
//! `framebind-linux`'s `driver::Driver`), which has a method for every event:
//!
//! | Event | The driver |
//! | --- | --- |
//! | [`Sized`](WindowEvent::Sized), [`Moved`](WindowEvent::Moved) | `configure`, with the size, the scale and whether the app is in the background; the first one makes the backend from [`WindowRef::surface`](win32::WindowRef::surface) of the window the adapter was made with |
//! | [`Tick`](WindowEvent::Tick), [`Deadline`](WindowEvent::Deadline), [`Wake`](WindowEvent::Wake) | `tick`, `deadline_reached`, `wake` |
//! | [`CloseAsked`](WindowEvent::CloseAsked) | `finish` with the closed code; the answer then asks for [`Close`](WindowAsk::Close), as it does whenever `exit_code` is set |
//! | [`WindowClient::close`] | `close`, then the exit code |
//!
//! **Windows is called only after the client returned.** Some calls send messages to the window
//! before they return, and its procedure would find the client borrowed. So the client cannot
//! make them: it answers, and the state ([`state`]) makes the call once the client is free. The
//! calls that send messages back, and where each is made:
//!
//! | Call | Sends | Made |
//! | --- | --- | --- |
//! | `CreateWindowExW` | `WM_NCCREATE`, `WM_CREATE`, `WM_SIZE` and others | before the window has a state, so its procedure hands them to Windows |
//! | `SetWindowPos` | `WM_WINDOWPOSCHANGED`, and from it `WM_SIZE` and `WM_DPICHANGED` | at the start, before the state; then for a suggested rectangle, with nothing borrowed |
//! | `ShowWindow` | `WM_SHOWWINDOW`, `WM_SIZE`, the activation and focus messages | after the client's answer |
//! | `DestroyWindow` | `WM_DESTROY`, `WM_NCDESTROY`, the focus messages | after [`WindowClient::close`] returned and the client is gone |
//! | `DispatchMessageW`, `PeekMessageW` | whatever waits, a message another thread sent too | from the loop, with nothing borrowed |
//! | `DefWindowProcW` | depends on the message; for a drag of the frame it runs a loop of its own | last in the procedure, with nothing borrowed |
//!
//! Every other call sends nothing: `SetEvent`, the timer's and the vsync thread's calls,
//! `PostMessageW` (it queues), `GetClientRect`, `GetDpiForWindow` and the window's own pointer.
//! A message that comes while the client runs all the same, because a graphics driver or an input
//! method sent it, is held and told right after ([`state::Held`]).
//!
//! **The close path** is one function ([`state::WindowState::close`]): the client closes, which
//! stops the render thread and drops every backend; the vsync thread ends; then the window is
//! destroyed. [`WindowClient::close`] takes the client itself, so nothing of it outlives the call.
//!
//! Not here: the window's background before its first frame, its theme, its icon and cursor, its
//! input, and the settings it follows.

use framebind_host::host::viewport::Viewport;
use framebind_host::vsync_arm::NextWake;

use crate::background::AppMove;

pub(crate) mod sizing;
pub(crate) mod state;
#[cfg(target_os = "windows")]
#[expect(unsafe_code, reason = "the Win32 calls of a window and its procedure")]
pub(crate) mod win32;

#[cfg(test)]
mod tests;

/// The close button, Alt+F4, or another process that asks.
pub(crate) const WM_CLOSE: u32 = 0x0010;
/// The window is being destroyed and is still there.
pub(crate) const WM_DESTROY: u32 = 0x0002;
/// The window's own message (`WM_APP`): the vsync thread has news. It carries nothing, since any
/// process of the session can post it: the window asks the thread's own record.
pub(crate) const WM_VSYNC: u32 = 0x8000;

/// The exit code after a panic closed the window: Rust's own code for a process whose main thread
/// panicked, as the Linux host's.
pub(crate) const PANIC_EXIT_CODE: i32 = 101;

/// The exit code when Windows refuses the window, its timer or its wait, as the Linux host's
/// without a display.
pub(crate) const LOOP_FAILED_EXIT_CODE: i32 = 4;

/// The line when the event, the timer or the wait fails, as the Linux host's.
pub(crate) const LOOP_FAILED_LINE: &str = "start_error=EventLoop";

/// What happened to the window, or to the loop that runs it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum WindowEvent {
    /// The drawing area has this size and scale now. Both come in one event, so the app lays out
    /// once, and the same values are not told twice.
    Sized(Viewport),
    /// The app went to the background or came back. The size of a window that comes back has its
    /// own event, if it changed.
    Moved(AppMove),
    /// The tick the client asked for with [`NextWake::Vsync`].
    Tick,
    /// The deadline timer fired.
    Deadline,
    /// The wake hook was called: something waits to be delivered.
    Wake,
    /// The user wants the window closed. It stays until the client asks for it
    /// ([`WindowAsk::Close`]).
    CloseAsked,
}

/// How a window is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShowAs {
    /// On the screen at its own size, in front: also the way back from minimised.
    Shown,
    /// Not on the screen and not in the taskbar.
    Hidden,
    /// In the taskbar only.
    Minimised,
}

/// What the client wants done to the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowAsk {
    /// Nothing.
    Nothing,
    /// `ShowWindow`. A new window is hidden until the first of these, so it can wait for its
    /// first frame.
    Show(ShowAs),
    /// The close path.
    Close,
}

/// What a client answers to an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "the window carries it out"]
pub(crate) struct Answer {
    /// What wakes the client next.
    pub(crate) next: NextWake,
    /// What happens to the window, after `next` is arranged.
    pub(crate) ask: WindowAsk,
}

impl Answer {
    pub(crate) const fn new(next: NextWake, ask: WindowAsk) -> Answer {
        Answer { next, ask }
    }
}

/// The app behind a window (module docs). Every call comes on the window's thread, and none
/// while another runs.
pub(crate) trait WindowClient {
    /// `event` happened at `now_ns` on the frame clock. It makes no call that can send the window
    /// a message (module docs).
    fn event(&mut self, event: WindowEvent, now_ns: i64) -> Answer;

    /// The window goes: stops the render thread, drops every backend that draws into the window,
    /// and returns the process's exit code. The window is still there while it runs, and is
    /// destroyed right after, so this is where the duty of `Win32Surface::new` is kept.
    ///
    /// The render thread must not wait for the window's thread meanwhile: no message is run
    /// before this returns, so a call that sends the window one from there never ends.
    fn close(self: Box<Self>) -> i32;
}
