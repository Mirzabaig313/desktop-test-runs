//! The app's window.
//!
//! The window tells its [`WindowClient`] what happened, one [`WindowEvent`] at a time, and the
//! client answers what Windows has to do next ([`Answer`]). The app's client is
//! [`adapter::DriverClient`].
//!
//! **The client never calls Windows itself.** Some calls send the window messages before they
//! return, and the window procedure would find the client borrowed. [`state`] makes these calls
//! after the client has returned, with nothing borrowed:
//!
//! | Call | Sends |
//! | --- | --- |
//! | `CreateWindowExW` | `WM_CREATE`, `WM_SIZE` and others, before the window has a state |
//! | `SetWindowPos` | `WM_WINDOWPOSCHANGED`, and from it `WM_SIZE` and `WM_DPICHANGED` |
//! | `ShowWindow` | `WM_SHOWWINDOW`, `WM_SIZE`, the activation and focus messages |
//! | `DestroyWindow` | `WM_DESTROY`, `WM_NCDESTROY`, the focus messages, `WM_RENDERALLFORMATS` |
//! | `EmptyClipboard` | `WM_DESTROYCLIPBOARD`, when the clip was ours |
//! | `GetClipboardData` | `WM_RENDERFORMAT`, when the clip is ours and not rendered |
//! | `DispatchMessageW`, `PeekMessageW` | whatever waits, also messages from other threads |
//! | `DefWindowProcW` | depends on the message. A drag of the frame runs a loop of its own |
//! | `MessageBoxW` | runs a loop of its own, after the window is gone |
//!
//! If a message still comes while the client runs, for example from a graphics driver, it is held
//! and delivered right after ([`state::Held`]).
//!
//! **The close** ([`state::WindowState::close`]) hides the window, closes the client, which drops
//! its backends and stops the render thread, ends the vsync thread, and then destroys the window.

use framebind_core::Cursor;
use framebind_host::host::HostCore;
use framebind_host::host::viewport::Viewport;
use framebind_host::vsync_arm::NextWake;
use framebind_render::color::Rgba;

use crate::accessibility::AccessibilityWork;
use crate::background::AppMove;
use crate::clipboard::requests::{ClipAnswers, ClipRequests};
use crate::tsf::store::TextStore;
use crate::tsf::{TextWork, TsfFocus};

pub(crate) mod adapter;
mod cursor;
pub(crate) mod input;
#[cfg(test)]
pub(crate) mod one_at_a_time;
#[cfg(test)]
pub(crate) mod seen;
pub(crate) mod sizing;
pub(crate) mod state;
pub(crate) mod table;
#[cfg(target_os = "windows")]
#[expect(unsafe_code, reason = "the Win32 calls of a window and its procedure")]
pub(crate) mod win32;

#[cfg(test)]
mod tests;

/// The close button, Alt+F4, or another process that asks.
pub(crate) const WM_CLOSE: u32 = 0x0010;
/// The window is being destroyed and still exists.
pub(crate) const WM_DESTROY: u32 = 0x0002;
/// `WM_APP`: the vsync thread has news. It carries nothing, since any process of the session can
/// post it.
pub(crate) const WM_VSYNC: u32 = 0x8000;
/// `wparam` is the drawing context.
pub(crate) const WM_ERASEBKGND: u32 = 0x0014;
/// `wparam` is the timer's id.
pub(crate) const WM_TIMER: u32 = 0x0113;
/// The `SetTimer` id of the check run. Any process can post a `WM_TIMER` with it, which only makes
/// a running check take its next step early.
pub(crate) const CHECK_TIMER_ID: usize = 1;

/// Windows refused the window, its timer or its wait, or the ticks ended. The Linux host uses the same code.
pub(crate) const LOOP_FAILED_EXIT_CODE: i32 = 4;

/// Logged when the event, the timer or the wait fails.
pub(crate) const LOOP_FAILED_LINE: &str = "start_error=EventLoop";

/// What happened to the window or to its loop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum WindowEvent {
    /// The drawing area's new size and scale. They come together, so the app lays out once. The
    /// same values are not sent twice.
    Sized(Viewport),
    /// The app went to the background or came back.
    Moved(AppMove),
    /// The tick asked for with [`NextWake::Vsync`].
    Tick,
    /// The deadline timer fired.
    Deadline,
    /// The app's wake hook was called.
    Wake,
    /// The user wants to close the window. It stays open until the client answers
    /// [`WindowAsk::Close`].
    CloseAsked,
    /// Every press and hover ends, see `messages::window::input_lost`.
    InputLost,
    /// The check run's timer fired.
    Check,
    /// The user's session ends. Windows can end the process once this is answered, so the client
    /// closes what outlives the process right away. It leaves the rest of the close to its next
    /// wake, in case the process goes on.
    SessionEnded,
    /// The client reads the system's settings again.
    SettingsChanged,
    /// The client drops its caches.
    LowMemory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShowAs {
    /// In front, at the size it had. A maximised window stays maximised.
    Shown,
    /// Neither on the screen nor in the taskbar.
    Hidden,
    /// In the taskbar only.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "nothing asks for a minimised window")
    )]
    Minimised,
}

/// `ShowWindow`'s commands, from `winuser.h`.
const SW_HIDE: i32 = 0;
const SW_MINIMIZE: i32 = 6;
const SW_SHOW: i32 = 5;
const SW_RESTORE: i32 = 9;

/// `SW_SHOW` keeps a maximised window maximised, which `SW_SHOWNORMAL` does not. A minimised window
/// needs `SW_RESTORE`.
pub(crate) const fn show_command(how: ShowAs, minimised: bool) -> i32 {
    match how {
        ShowAs::Shown if minimised => SW_RESTORE,
        ShowAs::Shown => SW_SHOW,
        ShowAs::Hidden => SW_HIDE,
        ShowAs::Minimised => SW_MINIMIZE,
    }
}

/// Converts to a `COLORREF`, with red in the low byte. The alpha is dropped, since the window's
/// background is opaque.
pub(crate) const fn colorref(color: Rgba) -> u32 {
    let Rgba(red, green, blue, _) = color;
    (blue as u32) << 16 | (green as u32) << 8 | red as u32
}

/// What the client wants done to the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowAsk {
    Nothing,
    /// A new window is hidden until the first of these.
    Show(ShowAs),
    Close,
    /// Sets the check run's timer, which fires once.
    CheckIn {
        delay_ms: u32,
    },
}

/// A client's answer to an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "the window carries it out"]
pub(crate) struct Answer {
    /// What wakes the client next.
    pub(crate) next: NextWake,
    /// Carried out after `next` is arranged.
    pub(crate) ask: WindowAsk,
}

impl Answer {
    pub(crate) const fn new(next: NextWake, ask: WindowAsk) -> Answer {
        Answer { next, ask }
    }
}

/// The app behind a window. Every call comes on the window's thread, and none while another one
/// runs. An implementation must not call anything that can send the window a message.
pub(crate) trait WindowClient {
    /// `event` happened at `now_ns` on the frame clock.
    fn event(&mut self, event: WindowEvent, now_ns: i64) -> Answer;

    /// Told before [`close`](Self::close) after a panic, when the app's state cannot be trusted.
    fn panicked(&mut self) {}

    /// The colour to paint before a frame covers the window. `None` paints nothing.
    fn background(&self) -> Option<Rgba> {
        None
    }

    /// Handles an input message. A client without an app leaves them all to Windows.
    fn input(&mut self, message: input::InputMessage, now_ns: i64) -> input::InputAnswer {
        let _ = (message, now_ns);
        input::InputAnswer {
            taken: false,
            answer: Answer::new(NextWake::Unchanged, WindowAsk::Nothing),
        }
    }

    /// Whether the title bar is dark. `None` leaves it as it is.
    fn title_dark(&self) -> Option<bool> {
        None
    }

    /// The cursor for the client area.
    fn cursor(&self) -> Cursor {
        Cursor::Default
    }

    /// Takes the app's clipboard requests, which the window then carries out.
    fn take_clipboard(&mut self) -> ClipRequests {
        ClipRequests::default()
    }

    /// What came of the clipboard requests.
    fn clipboard_answers(&mut self, answers: ClipAnswers, now_ns: i64) -> Answer {
        drop((answers, now_ns));
        Answer::new(NextWake::Unchanged, WindowAsk::Nothing)
    }

    /// Runs a method of the text store. `body` returns whether a frame is wanted. `None` without an
    /// app, and then `body` does not run.
    fn text_store(
        &mut self,
        body: &mut dyn FnMut(&mut HostCore, &mut TextStore) -> bool,
        now_ns: i64,
    ) -> Option<Answer> {
        let _ = (body, now_ns);
        None
    }

    /// Where the app wants the text services now. The window compares it with what it told them
    /// before it offers them a key.
    fn text_focus(&self) -> TsfFocus {
        TsfFocus::Nothing
    }

    /// Whether a new field has the focus, so the old field's context has to go first.
    fn leaves_text_field(&self) -> bool {
        false
    }

    /// Takes the work for the text services. `moved` says that the window has moved since the last
    /// call.
    fn take_text_work(&mut self, moved: bool) -> TextWork {
        let _ = moved;
        TextWork::default()
    }

    /// The first tree, for the first request of UI Automation. The adapter is active from then on.
    fn accessibility_activate(&mut self) -> Option<accesskit::TreeUpdate> {
        None
    }

    /// Takes the work for the accessibility adapter.
    fn take_accessibility(&mut self) -> AccessibilityWork {
        AccessibilityWork::default()
    }

    /// Carries out a screen reader's action on the app.
    fn accessibility_action(&mut self, request: accesskit::ActionRequest, now_ns: i64) -> Answer {
        drop((request, now_ns));
        Answer::new(NextWake::Unchanged, WindowAsk::Nothing)
    }

    /// Stops the render thread, drops every backend and returns the process's exit code. The window
    /// is destroyed right after, so this upholds the contract of `Win32Surface::new`.
    ///
    /// A graphics driver may send the window a message from the render thread meanwhile. The client
    /// has to answer such messages while it waits, and may join the thread only once the backends
    /// are gone.
    fn close(self: Box<Self>) -> i32;
}
