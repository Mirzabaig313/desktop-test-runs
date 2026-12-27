//! The app's window, and the seam that joins it to the app.
//!
//! **The seam is [`WindowClient`].** The window tells its client what happened, one
//! [`WindowEvent`] at a time, and the client answers what Windows does next ([`Answer`]: the next
//! wake, and at most one thing to do to the window). The app's client is [`adapter::DriverClient`],
//! over the desktop driver (`framebind_host::driver::Driver`) with the Windows input
//! (`crate::input::WindowsInput`). It does this:
//!
//! | Event | The adapter |
//! | --- | --- |
//! | [`Sized`](WindowEvent::Sized) | the driver's `configure` with the size and the scale; the first one makes the backend in the start order (`crate::backend_choice`) from the window it was made with, draws, and asks for the window to be shown |
//! | [`Moved`](WindowEvent::Moved) | `HostCore::foreground(false)` for the background, which masks the app and wipes its text, and `foreground(true)` back, beside the driver's suspended flag, which stops the frames |
//! | [`Tick`](WindowEvent::Tick), [`Deadline`](WindowEvent::Deadline), [`Wake`](WindowEvent::Wake) | `tick`, `deadline_reached`, `wake` |
//! | [`InputLost`](WindowEvent::InputLost) | the driver's `end_input`: what is open of the input ends |
//! | [`Check`](WindowEvent::Check) | a step of the check run, with `--check` |
//! | [`SettingsChanged`](WindowEvent::SettingsChanged) | the system's settings read again and written into the app (`crate::settings`) |
//! | [`LowMemory`](WindowEvent::LowMemory) | `HostCore::clear_text_caches`: the text caches and the recycled scenes go, with no purge |
//! | [`CloseAsked`](WindowEvent::CloseAsked) | answers [`Close`](WindowAsk::Close), and nothing else; the answer to any event asks for it too once the app has an exit code |
//! | [`SessionEnded`](WindowEvent::SessionEnded) | `HostCore::close_plugins`, which waits at most 500 ms for the plugins' platform halves, then a deadline at once: the answer to that, as to every event from then on, asks for the close. Windows shows its page of the apps that hold the shutdown up after five seconds (Microsoft, `WM_QUERYENDSESSION`) |
//! | [`WindowClient::close`] | the backend dropped on the render thread while this thread lets the messages sent to it run, then the driver's `finish` with the closed code (an earlier code wins), which stops the render thread, then returns its exit code |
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
//! | `ShowWindow` | `WM_SHOWWINDOW`, `WM_SIZE`, the activation and focus messages | after the client's answer, and first in the close, with the client taken out |
//! | `DestroyWindow` | `WM_DESTROY`, `WM_NCDESTROY`, the focus messages, `WM_RENDERALLFORMATS` | after [`WindowClient::close`] returned and the client is gone |
//! | `EmptyClipboard` | `WM_DESTROYCLIPBOARD`, when the clip was ours | after the client returned, with nothing borrowed |
//! | `GetClipboardData` | `WM_RENDERFORMAT`, when the clip is ours and not rendered | after the client returned, with nothing borrowed |
//! | `DispatchMessageW`, `PeekMessageW` | whatever waits, a message another thread sent too | from the loop, with nothing borrowed, and in the close's wait for the render thread, with the client taken out |
//! | `DefWindowProcW` | depends on the message; for a drag of the frame it runs a loop of its own | last in the procedure, with nothing borrowed |
//! | `MessageBoxW` | runs a loop of its own | after the window is gone |
//!
//! Every other call sends nothing: `SetEvent`, the timers' and the vsync thread's calls,
//! `PostMessageW` (it queues), `GetClientRect`, `GetDpiForWindow`, `IsIconic` and the painting
//! of the background (`FillRect`).
//! A message that comes while the client runs all the same, because a graphics driver or an input
//! method sent it, is held and told right after ([`state::Held`]).
//!
//! **The close path** is one function ([`state::WindowState::close`]): the window is hidden; the
//! client closes, which waits a bounded time for the plugins' platform halves,
//! drops every backend and stops the render thread; the vsync thread ends; then the window is
//! destroyed. [`WindowClient::close`] takes the client itself, so nothing of it outlives the call.
//! A close that comes while the client runs (the vsync thread ended, or something destroyed the
//! window) is held, and carried out as soon as the client returns.
//!
//! **The clipboard** is the window's ([`state`] holds `crate::clipboard::service`): the client
//! keeps the app's clipboard requests until the window takes them ([`WindowClient::take_clipboard`])
//! after the client returned, carries them out, and tells the client what came of them
//! ([`WindowClient::clipboard_answers`]). Its messages (`WM_RENDERFORMAT`,
//! `WM_RENDERALLFORMATS`, `WM_DESTROYCLIPBOARD`) and its timer never reach the client.
//!
//! **The text services** (`crate::tsf`) reach the app through the client's
//! [`WindowClient::text_store`], which the state runs with the client free; their own calls,
//! which call the store back, are made once the client returned
//! ([`WindowClient::take_text_work`]), and a key is offered to them before the client hears of
//! it.
//!
//! **The background** before the first frame is the app's page colour ([`WindowClient::background`]),
//! painted in `WM_ERASEBKGND`; once a frame was presented the window paints nothing of its own.
//!
//! **Input messages** (the pointer's, the wheel's, the keys' and the characters') are told one at a
//! time as an [`input::InputMessage`] ([`WindowClient::input`]), never held: the client's answer
//! says whether the window answers the message itself or hands it to Windows. The adapter hands
//! them to the driver through `crate::input::pointer::PointerEvents` and
//! `crate::input::keyboard::KeyboardEvents`. The cursor the app asks for
//! ([`WindowClient::cursor`]) is set in `WM_SETCURSOR` over the client area, and at once when it
//! changes while the pointer is there.
//!
//! **The title bar** follows the app's theme ([`WindowClient::title_dark`]) from Windows 11 on,
//! set once the client returned. **The background** (`crate::background`) is a minimised window, a locked
//! session and, for an app that asks, a deactivated window.
//!
//! Not here: the window's icon.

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
/// The window is being destroyed and is still there.
pub(crate) const WM_DESTROY: u32 = 0x0002;
/// The window's own message (`WM_APP`): the vsync thread has news. It carries nothing, since any
/// process of the session can post it: the window asks the thread's own record.
pub(crate) const WM_VSYNC: u32 = 0x8000;
/// Windows asks the window to paint its background; `wparam` is the drawing context.
pub(crate) const WM_ERASEBKGND: u32 = 0x0014;
/// A timer of the window's fired; `wparam` is the timer's id.
pub(crate) const WM_TIMER: u32 = 0x0113;
/// The id of the check run's timer (`SetTimer`). Any process can post a `WM_TIMER` with it, which
/// makes one step of a check that runs, early; without `--check` it does nothing.
pub(crate) const CHECK_TIMER_ID: usize = 1;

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
    /// What is open of the input ends: the window lost the focus or was deactivated, or a modal
    /// loop of Windows' own begins (`WM_CANCELMODE`) (`messages::window::input_lost`).
    InputLost,
    /// The check run's timer fired.
    Check,
    /// The user's session ends (`messages::window::SessionEnd::Ends`), and the process with it, at
    /// any time once this is answered. The client closes what outlives the process, and asks for
    /// its next wake at once, whose answer is the close: the rest of the close path is the loop's,
    /// for a process that goes on (the Restart Manager's).
    SessionEnded,
    /// A system setting changed (`WM_SETTINGCHANGE`): the client reads them again.
    SettingsChanged,
    /// The system runs low on memory: the client drops what it can rebuild, with no purge.
    LowMemory,
}

/// How a window is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShowAs {
    /// On the screen, in front, at the size it had: maximised stays maximised, and the way back
    /// from minimised is to what it was before.
    Shown,
    /// Not on the screen and not in the taskbar: the close's first step.
    Hidden,
    /// In the taskbar only.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "nothing asks for a minimised window")
    )]
    Minimised,
}

/// `ShowWindow`'s commands (`winuser.h`).
const SW_HIDE: i32 = 0;
const SW_MINIMIZE: i32 = 6;
const SW_SHOW: i32 = 5;
const SW_RESTORE: i32 = 9;

/// The `ShowWindow` command for `how`, for a window that is `minimised` now or not. `SW_SHOW` keeps a
/// maximised window maximised, where `SW_SHOWNORMAL` would make it its normal size; a minimised
/// window needs `SW_RESTORE`, which takes it back to what it was before.
pub(crate) const fn show_command(how: ShowAs, minimised: bool) -> i32 {
    match how {
        ShowAs::Shown if minimised => SW_RESTORE,
        ShowAs::Shown => SW_SHOW,
        ShowAs::Hidden => SW_HIDE,
        ShowAs::Minimised => SW_MINIMIZE,
    }
}

/// `color` as a GDI colour (`COLORREF`: red in the low byte, then green, then blue); the
/// window's background is opaque, so the alpha is left out.
pub(crate) const fn colorref(color: Rgba) -> u32 {
    let Rgba(red, green, blue, _) = color;
    (blue as u32) << 16 | (green as u32) << 8 | red as u32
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
    /// The check run's timer, once, in this many ms.
    CheckIn {
        /// The wait.
        delay_ms: u32,
    },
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

    /// The colour the window paints its background with before a frame covers it, or `None` to
    /// paint nothing. Read after each event, so it is never read while the client runs.
    fn background(&self) -> Option<Rgba> {
        None
    }

    /// One input message at `now_ns` on the frame clock. It makes no call that can send the window
    /// a message. A client with no app hands each one to Windows.
    fn input(&mut self, message: input::InputMessage, now_ns: i64) -> input::InputAnswer {
        let _ = (message, now_ns);
        input::InputAnswer {
            taken: false,
            answer: Answer::new(NextWake::Unchanged, WindowAsk::Nothing),
        }
    }

    /// Whether the title bar is dark, the app's theme; `None` to leave it as Windows has it. Read
    /// after each event, and set once the client returned.
    fn title_dark(&self) -> Option<bool> {
        None
    }

    /// The cursor the app asks for over the client area. Read after each event and input
    /// message, so it is never read while the client runs.
    fn cursor(&self) -> Cursor {
        Cursor::Default
    }

    /// The clipboard's requests the app made since the last take, taken. The window carries them
    /// out once the client returned (module docs). None by default.
    fn take_clipboard(&mut self) -> ClipRequests {
        ClipRequests::default()
    }

    /// What came of the clipboard's requests, at `now_ns`: the copy the clipboard took, the text
    /// read for a paste. It makes no call that can send the window a message.
    fn clipboard_answers(&mut self, answers: ClipAnswers, now_ns: i64) -> Answer {
        drop((answers, now_ns));
        Answer::new(NextWake::Unchanged, WindowAsk::Nothing)
    }

    /// One method of the text store at `now_ns` (`crate::tsf::methods`): `body` gets the app's
    /// core and the store's bookkeeping and says whether a frame is wanted; the answer is what
    /// wakes the app next. It makes no call that can send the window a message. `None` with no
    /// app, and `body` is not run.
    fn text_store(
        &mut self,
        body: &mut dyn FnMut(&mut HostCore, &mut TextStore) -> bool,
        now_ns: i64,
    ) -> Option<Answer> {
        let _ = (body, now_ns);
        None
    }

    /// Where the app's requests point the text services for a key now
    /// (`crate::tsf::store::TextStore::key_focus`), which the window compares with what it told them before it offers a key. Nothing by
    /// default.
    fn text_focus(&self) -> TsfFocus {
        TsfFocus::Nothing
    }

    /// Whether the text services' work holds a new field, whose old field's context goes first
    /// (`crate::tsf::store::TextStore::leaves_field`). No by default.
    fn leaves_text_field(&self) -> bool {
        false
    }

    /// The text services' work the app's calls left, taken (`crate::tsf::TextWork`); `moved`
    /// says the window moved on the screen since the last take. None by default.
    fn take_text_work(&mut self, moved: bool) -> TextWork {
        let _ = moved;
        TextWork::default()
    }

    /// The first tree for the accessibility adapter, on UI Automation's first ask: the adapter is
    /// active from then on (`crate::accessibility::WindowsSync::activate`). It makes no call that
    /// can send the window a message. `None` with no app.
    fn accessibility_activate(&mut self) -> Option<accesskit::TreeUpdate> {
        None
    }

    /// What the app's calls left for the accessibility adapter, taken. None by default.
    fn take_accessibility(&mut self) -> AccessibilityWork {
        AccessibilityWork::default()
    }

    /// A screen reader's action at `now_ns`, carried out on the app; the tree it changed goes at
    /// once. It makes no call that can send the window a message.
    fn accessibility_action(&mut self, request: accesskit::ActionRequest, now_ns: i64) -> Answer {
        drop((request, now_ns));
        Answer::new(NextWake::Unchanged, WindowAsk::Nothing)
    }

    /// The window goes: stops the render thread, drops every backend that draws into the window,
    /// and returns the process's exit code. The window is still there while it runs, and is
    /// destroyed right after, so this is where the duty of `Win32Surface::new` is kept.
    ///
    /// The render thread may send the window a message meanwhile, from a graphics driver's call:
    /// the client waits for it in a way that lets such messages run, and only joins it once the
    /// backends are gone.
    fn close(self: Box<Self>) -> i32;
}
