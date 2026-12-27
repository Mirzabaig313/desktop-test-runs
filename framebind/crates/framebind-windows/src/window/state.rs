//! One window's state: its client, its size, and what its messages do. One for each `HWND`; the
//! loop's own state (the event, the timer, the wake latch) is not in it.
//!
//! Windows is behind [`WindowCalls`], so the order of the calls, what a message sent back from
//! inside one does, and the close path are tested on any machine.
//!
//! Everything is behind a `&self`, because a window procedure can run again inside a call it
//! made. The client is the one thing borrowed, and only while it runs ([`WindowState::deliver`]).

use std::cell::{Cell, RefCell};

use framebind_host::boundary::guard_callback;
use framebind_host::driver::DISPATCH_PANIC_EXIT_CODE;
use framebind_host::host::viewport::Viewport;
use framebind_host::host::{HostCore, Log};
use framebind_host::vsync_arm::NextWake;
use framebind_render::color::Rgba;

use super::cursor::CursorPlace;
use super::input::{InputMessage, InputReads, decode};
use super::sizing::Sizing;
use super::{
    Answer, CHECK_TIMER_ID, LOOP_FAILED_EXIT_CODE, LOOP_FAILED_LINE, ShowAs, WM_CLOSE, WM_DESTROY,
    WM_ERASEBKGND, WM_TIMER, WM_VSYNC, WindowAsk, WindowClient, WindowEvent,
};
use crate::accessibility::{
    AccessibilityPort, NoAccessibilityPort, WM_ACCESSIBILITY_ACTION, WM_GETOBJECT, WM_SETFOCUS,
    asks_for_root,
};
use crate::background::{AppMove, Background, WM_WTSSESSION_CHANGE};
use crate::clipboard::service::ClipboardService;
use crate::clipboard::{
    CLIP_TIMER_ID, ClipboardPort, NoClipboard, PBT_APMRESUMEAUTOMATIC, WM_POWERBROADCAST,
};
use crate::event_loop::TimerSetting;
use crate::manipulation::{
    DM_POINTERHITTEST, Manipulation, ManipulationPort, NoManipulation, touchpad_contact,
};
use crate::messages::cursor::{over_client, system_cursor};
use crate::messages::pointer::{PointerStep, is_pointer_message};
use crate::messages::window::{
    SessionEnd, SizeChange, WM_ACTIVATE, WM_DPICHANGED, WM_ENDSESSION, WM_KILLFOCUS,
    WM_QUERYENDSESSION, WM_SIZE, WindowRect, dpi_change, input_lost, session_end, size,
};
use crate::settings::{
    EnergySaver, PBT_POWERSETTINGCHANGE, POWER_SETTING_BYTES, WM_SETTINGCHANGE, WM_TEXT_SCALE,
    energy_saver_of,
};
use crate::tsf::store::TextStore;
use crate::tsf::{E_FAIL, NoTextServices, STORE_ENTRY, TextServicesPort, TsfFocus, WM_MOVE, keys};
use crate::vsync::VsyncNews;

/// The entry name of a panic in the client's close: `panic=window_close`.
const CLOSE_ENTRY: &str = "window_close";

/// What the state asks of Windows, for its one window, beside what it reads of the input. Those
/// marked so can send the window a message before they return.
pub(crate) trait WindowCalls: InputReads {
    /// The frame clock.
    fn now_ns(&self) -> i64;
    /// Sets, cancels or keeps the deadline timer; false when Windows refuses.
    fn set_timer(&self, setting: TimerSetting) -> bool;
    /// Sets the check run's timer (`SetTimer`, [`CHECK_TIMER_ID`]) to fire in `delay_ms`; false
    /// when Windows refuses. It posts, so it sends nothing.
    fn set_check_timer(&self, delay_ms: u32) -> bool;
    /// Paints the drawing area through the drawing context `wparam` names with `color`. A context
    /// that is not one is refused by Windows, and nothing is painted.
    fn erase(&self, context: usize, color: Rgba);
    /// Asks the vsync thread for one tick.
    fn ask_tick(&self);
    /// What the vsync thread has to say, taken.
    fn vsync_news(&self) -> VsyncNews;
    /// Ends the vsync thread.
    fn end_vsync(&self);
    /// The left, top, right and bottom at the address a DPI message carries, or four zeros, which
    /// are no rectangle, for an address that cannot be read.
    fn suggested_rect(&self, lparam: isize) -> [i32; 4];
    /// The `POWERBROADCAST_SETTING` at the address a `PBT_POWERSETTINGCHANGE` carries, copied
    /// by Windows, or `None` for an address that cannot be read. None by default.
    fn power_setting(&self, lparam: isize) -> Option<[u8; POWER_SETTING_BYTES]> {
        let _ = lparam;
        None
    }
    /// Puts the window there. **Sends messages.**
    fn place(&self, rect: WindowRect);
    /// Shows or hides the window. **Sends messages.**
    fn show(&self, how: ShowAs);
    /// Destroys the window. **Sends messages.**
    fn destroy(&self);
    /// Shows the system cursor of that number (`messages::cursor::system_cursor`). It sends
    /// nothing.
    fn set_cursor(&self, system_cursor: u16);

    /// The window's clipboard; with none, nothing is copied, cleared or read.
    fn clipboard(&self) -> &dyn ClipboardPort {
        &NoClipboard
    }

    /// The window's text services; with none, no key is offered and nothing is told.
    fn text_services(&self) -> &dyn TextServicesPort {
        &NoTextServices
    }

    /// Puts `WM_CLOSE` in the window's queue, which sends nothing: the message that carries out
    /// a close held inside a call of the text services.
    fn post_close(&self) {}

    /// The window's accessibility adapter (`crate::accessibility`); with none, every
    /// `WM_GETOBJECT` goes to Windows.
    fn accessibility(&self) -> &dyn AccessibilityPort {
        &NoAccessibilityPort
    }

    /// The window's DirectManipulation viewport; with none, a touchpad scrolls as wheel steps.
    fn manipulation(&self) -> &dyn ManipulationPort {
        &NoManipulation
    }

    /// Makes the title bar dark or light, where this Windows can. It sends the window nothing
    /// that reaches the client (unchecked). Nothing by default.
    fn set_title_dark(&self, dark: bool) {
        let _ = dark;
    }
}

/// Events that came while the client ran: the newest of each kind, so their number is bounded.
/// And a close that came then, which waits for the client to return.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Held {
    moved: Option<AppMove>,
    sized: Option<Viewport>,
    wake: bool,
    deadline: bool,
    tick: bool,
    close_asked: bool,
    input_lost: bool,
    check: bool,
    session_ended: bool,
    settings_changed: bool,
    low_memory: bool,
    close: Option<HeldClose>,
}

/// A close the window could not carry out while its client ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HeldClose {
    /// The exit code in place of the client's.
    code: Option<i32>,
    /// Whether the window is destroyed after: not when Windows destroys it already.
    destroy: bool,
}

impl Held {
    /// Keeps `event`, in place of an older one of its kind.
    pub(crate) fn hold(&mut self, event: WindowEvent) {
        match event {
            WindowEvent::Moved(to) => self.moved = Some(to),
            WindowEvent::Sized(viewport) => self.sized = Some(viewport),
            WindowEvent::Wake => self.wake = true,
            WindowEvent::Deadline => self.deadline = true,
            WindowEvent::Tick => self.tick = true,
            WindowEvent::CloseAsked => self.close_asked = true,
            WindowEvent::InputLost => self.input_lost = true,
            WindowEvent::Check => self.check = true,
            WindowEvent::SessionEnded => self.session_ended = true,
            WindowEvent::SettingsChanged => self.settings_changed = true,
            WindowEvent::LowMemory => self.low_memory = true,
        }
    }

    /// The next event, the order being: the move and the size, so what follows sees them, then
    /// the end of the input, then what can change the app (the settings first), then the tick
    /// that draws it, then the check, then the close, then the session's end, whose answer is
    /// left for the loop.
    pub(crate) fn take(&mut self) -> Option<WindowEvent> {
        let flag = |flag: &mut bool, event| std::mem::take(flag).then_some(event);
        self.moved
            .take()
            .map(WindowEvent::Moved)
            .or_else(|| self.sized.take().map(WindowEvent::Sized))
            .or_else(|| flag(&mut self.input_lost, WindowEvent::InputLost))
            .or_else(|| flag(&mut self.settings_changed, WindowEvent::SettingsChanged))
            .or_else(|| flag(&mut self.low_memory, WindowEvent::LowMemory))
            .or_else(|| flag(&mut self.wake, WindowEvent::Wake))
            .or_else(|| flag(&mut self.deadline, WindowEvent::Deadline))
            .or_else(|| flag(&mut self.tick, WindowEvent::Tick))
            .or_else(|| flag(&mut self.check, WindowEvent::Check))
            .or_else(|| flag(&mut self.close_asked, WindowEvent::CloseAsked))
            .or_else(|| flag(&mut self.session_ended, WindowEvent::SessionEnded))
    }

    /// Keeps a close: the first code given wins, and the window is destroyed when either asked.
    fn hold_close(&mut self, close: HeldClose) {
        self.close = Some(match self.close {
            Some(held) => HeldClose {
                code: held.code.or(close.code),
                destroy: held.destroy || close.destroy,
            },
            None => close,
        });
    }
}

/// One window's state (module docs).
pub(crate) struct WindowState<C> {
    /// Borrowed while the client runs, and only then. `None` once it closed.
    client: RefCell<Option<Box<dyn WindowClient>>>,
    held: Cell<Held>,
    sizing: Cell<Sizing>,
    background: RefCell<Background>,
    /// What the client last said to paint the background with ([`WindowClient::background`]).
    page: Cell<Option<Rgba>>,
    /// The process's exit code, once the window is closed.
    exit: Cell<Option<i32>>,
    /// The mouse's place and the cursor set last (`super::cursor`).
    cursor: Cell<CursorPlace>,
    /// The title bar the client asks for, and the one set last.
    title: Cell<(Option<bool>, Option<bool>)>,
    /// The energy saver's last notice (`crate::settings::EnergySaver`).
    energy_saver: Cell<EnergySaver>,
    clipboard: ClipboardService,
    /// Where the text services were last told the focus is (`crate::tsf`).
    told: Cell<TsfFocus>,
    /// The window moved on the screen since the text services' work was last taken.
    moved: Cell<bool>,
    /// The touchpad's manipulation, and whether its pump runs (`crate::manipulation`).
    manipulation: Cell<Manipulation>,
    /// A client asked for the tree while the client ran: it is handed over once it returned.
    a11y_owed: Cell<bool>,
    /// Actions came while the client ran: they run once it returned.
    a11y_actions_owed: Cell<bool>,
    pub(super) calls: C,
    errors: Log,
}

impl<C: WindowCalls> WindowState<C> {
    /// The state of a window of `client`'s on a display of `dpi`, with no size told so far.
    pub(crate) fn new(
        client: Box<dyn WindowClient>,
        calls: C,
        errors: Log,
        dpi: u32,
    ) -> WindowState<C> {
        WindowState {
            client: RefCell::new(Some(client)),
            held: Cell::default(),
            sizing: Cell::new(Sizing::new(dpi)),
            background: RefCell::new(Background::new()),
            page: Cell::new(None),
            exit: Cell::new(None),
            cursor: Cell::new(CursorPlace::new()),
            title: Cell::new((None, None)),
            energy_saver: Cell::new(EnergySaver::default()),
            clipboard: ClipboardService::new(calls.clipboard().window()),
            told: Cell::new(TsfFocus::Nothing),
            moved: Cell::new(false),
            manipulation: Cell::new(Manipulation::new()),
            a11y_owed: Cell::new(false),
            a11y_actions_owed: Cell::new(false),
            calls,
            errors,
        }
    }

    /// One message of the window's: the procedure's answer, or `None` when it is Windows' to
    /// handle (`DefWindowProcW`). A message that ends the input is told and still goes to
    /// Windows, which has its own steps for it (the focus, a modal loop's end).
    pub(crate) fn message(&self, msg: u32, wparam: usize, lparam: isize) -> Option<isize> {
        #[cfg(test)]
        super::seen::note(msg, lparam);
        if let Some(answer) = self.system_message(msg, wparam, lparam) {
            return answer;
        }
        if let Some(answer) = self.accessibility_message(msg, wparam, lparam) {
            return answer;
        }
        if input_lost(msg, wparam) {
            self.deliver(WindowEvent::InputLost);
            return None;
        }
        if let Some(answer) = self.clipboard_message(msg, wparam) {
            return answer;
        }
        if let Some(inside) = over_client(msg, lparam) {
            return self.cursor_message(inside);
        }
        if msg == DM_POINTERHITTEST {
            return self.hit_test(wparam);
        }
        let told = self.sizing.get().told();
        let now_ns = self.calls.now_ns();
        let decoded = decode((msg, wparam, lparam), &self.calls, told, now_ns)
            .map(|input| self.offer_key((msg, wparam, lparam), input));
        let answer = decoded.and_then(|input| self.input(input));
        // Windows leaves an app that takes only some pointer messages undefined: all are answered.
        if is_pointer_message(msg) {
            return Some(0);
        }
        if decoded.is_some() {
            return answer;
        }
        match msg {
            WM_SIZE => return self.size_message(wparam, lparam),
            WM_DPICHANGED => self.dpi_message(wparam, lparam),
            WM_VSYNC => self.vsync_message(),
            WM_ERASEBKGND => return self.erase_message(wparam),
            WM_TIMER if wparam == CHECK_TIMER_ID => self.deliver(WindowEvent::Check),
            WM_TIMER => return None,
            // Not passed on: Windows would destroy the window, and the client has its say first.
            WM_CLOSE => self.deliver(WindowEvent::CloseAsked),
            WM_QUERYENDSESSION | WM_ENDSESSION => return self.session_message(msg, wparam),
            // Somebody else destroys the window, or the close path below does.
            WM_DESTROY => self.close_path(None, false),
            // Windows has its own steps for a move: the text services hear of it.
            WM_MOVE => {
                self.moved.set(true);
                self.serve_text();
                return None;
            }
            _ => return None,
        }
        Some(0)
    }

    /// The process's exit code, once the window is closed.
    pub(crate) fn exit_code(&self) -> Option<i32> {
        self.exit.get()
    }

    /// Makes the window's deactivation a move to the background too, for an app that asked
    /// (`AppConfig::mask_on_focus_loss`). Set before the window is shown.
    pub(crate) fn mask_on_focus_loss(&self, on: bool) {
        self.background.borrow_mut().set_focus_rule(on);
    }

    /// Starts the check run's timer, `delay_ms` from now; a refusal closes the window as a
    /// refused deadline timer does.
    pub(crate) fn check_in(&self, delay_ms: u32) {
        if !self.calls.set_check_timer(delay_ms) {
            self.fail();
        }
    }

    /// The drawing area's size as Windows gives it, for a window whose messages had no state to
    /// go to; the client is told when it is new.
    pub(crate) fn resized(&self, width_px: i32, height_px: i32) {
        self.resize(|sizing| sizing.resized(width_px, height_px));
    }

    /// Tells the client `event`, then does what it answers. When the client is running already,
    /// the event is held, and the call that runs it tells it next. A close held meanwhile is
    /// carried out before the next event. Nothing after the close.
    ///
    /// No heap operation of its own.
    pub(crate) fn deliver(&self, event: WindowEvent) {
        let mut held = self.held.get();
        held.hold(event);
        self.held.set(held);
        self.run_held();
    }

    /// Tells the client one input message, and answers it: `Some(0)` when the client took it,
    /// `None` when it is Windows' to handle (a pointer message is answered by [`Self::message`]
    /// all the same). One that comes while the client runs is not told: it cannot wait, and the
    /// client cannot be asked. A pointer's lift or cancel among them holds the end of the input
    /// (`WindowEvent::InputLost`), so no press stays open. The events held meanwhile run after it.
    /// A mouse's pointer message first tells the cursor where the mouse is.
    ///
    /// No heap operation of its own.
    pub(crate) fn input(&self, message: InputMessage) -> Option<isize> {
        if let InputMessage::Pointer { message, samples } = &message {
            self.update_cursor(|place| place.pointer(message, samples.as_slice().last()));
        }
        let answer = {
            let Ok(mut client) = self.client.try_borrow_mut() else {
                self.hold_lost_lift(&message);
                return None;
            };
            let client = client.as_mut()?;
            let answer = client.input(message, self.calls.now_ns());
            self.after_client(&**client);
            answer
        };
        self.carry_out(answer.answer);
        // A shortcut (Ctrl+C, Ctrl+V) is served in the same message turn.
        self.serve_clipboard();
        self.serve_text();
        self.serve_accessibility();
        self.run_held();
        answer.taken.then_some(0)
    }

    /// The events held, each told and its answer carried out, and a held close.
    fn run_held(&self) {
        loop {
            // The client is free from here on in each turn: a call that sends a message back
            // finds it so.
            if let Some(close) = self.take_held_close() {
                self.close_path(close.code, close.destroy);
                return;
            }
            let Some(answer) = self.ask_client() else {
                return;
            };
            self.carry_out(answer);
            self.serve_clipboard();
            self.serve_text();
            self.serve_accessibility();
        }
    }

    /// Runs `body`, the work of one message or one wait, inside the boundary guard: a panic logs
    /// `panic=<entry>`, closes the window with [`DISPATCH_PANIC_EXIT_CODE`], since the client's
    /// state is not trusted after it, and gives `None`.
    pub(crate) fn guarded<T>(
        &self,
        entry: &'static str,
        body: impl FnOnce(&WindowState<C>) -> T,
    ) -> Option<T> {
        let done = guard_callback(&*self.errors, entry, None, || Some(body(self)));
        if done.is_none() {
            guard_callback(&*self.errors, entry, (), || {
                self.close_with(Some(DISPATCH_PANIC_EXIT_CODE));
            });
        }
        done
    }

    /// The close path (module docs of `window`), once.
    pub(crate) fn close(&self) {
        self.close_with(None);
    }

    /// Closes the window because Windows refused its timer or its wait.
    pub(crate) fn fail(&self) {
        (self.errors)(LOOP_FAILED_LINE);
        self.close_with(Some(LOOP_FAILED_EXIT_CODE));
    }

    /// Whether the client can be told something now: what every call that sends a message needs.
    #[cfg(test)]
    pub(super) fn is_client_free(&self) -> bool {
        self.client.try_borrow_mut().is_ok()
    }

    /// The close held while the client ran, taken; `None` while it still runs.
    fn take_held_close(&self) -> Option<HeldClose> {
        if self.client.try_borrow_mut().is_err() {
            return None;
        }
        let mut held = self.held.get();
        let close = held.close.take();
        self.held.set(held);
        close
    }

    /// The client's answer to the next event held, or `None` with none left, with the client
    /// running already, or with no client. The background it asks for is kept after each event.
    fn ask_client(&self) -> Option<Answer> {
        let mut client = self.client.try_borrow_mut().ok()?;
        let client = client.as_mut()?;
        let mut held = self.held.get();
        let event = held.take();
        self.held.set(held);
        let answer = client.event(event?, self.calls.now_ns());
        self.after_client(&**client);
        Some(answer)
    }

    /// What is read of the client after each call: the background and the cursor. A new cursor
    /// shows at once while the pointer is over the client area.
    fn after_client(&self, client: &dyn WindowClient) {
        self.page.set(client.background());
        let (_, set) = self.title.get();
        self.title.set((client.title_dark(), set));
        let cursor = client.cursor();
        if let Some(set) = self.update_cursor(|place| place.asked(cursor)) {
            self.calls.set_cursor(system_cursor(set));
        }
    }

    fn update_cursor<T>(&self, change: impl FnOnce(&mut CursorPlace) -> T) -> T {
        let mut place = self.cursor.get();
        let done = change(&mut place);
        self.cursor.set(place);
        done
    }

    /// A pointer's lift or cancel that came while the client ran, which it cannot be told: the
    /// input ends once it returns, so no press stays open.
    fn hold_lost_lift(&self, message: &InputMessage) {
        let InputMessage::Pointer { message, .. } = message else {
            return;
        };
        if matches!(message.step, PointerStep::Up | PointerStep::Cancel) {
            let mut held = self.held.get();
            held.hold(WindowEvent::InputLost);
            self.held.set(held);
        }
    }

    /// Windows asks which cursor shows: the app's over the client area; its own elsewhere.
    fn cursor_message(&self, inside: bool) -> Option<isize> {
        let set = self.update_cursor(|place| place.set_cursor_message(inside))?;
        self.calls.set_cursor(system_cursor(set));
        Some(1)
    }

    fn carry_out(&self, answer: Answer) {
        self.update_title();
        if !self.arrange(answer.next) {
            self.fail();
            return;
        }
        match answer.ask {
            WindowAsk::Nothing => {}
            WindowAsk::Show(how) => self.calls.show(how),
            WindowAsk::Close => self.close(),
            WindowAsk::CheckIn { delay_ms } => self.check_in(delay_ms),
        }
    }

    /// Arranges what wakes the client next: a tick asked for, the deadline timer set. False when
    /// Windows refused the timer.
    fn arrange(&self, next: NextWake) -> bool {
        if next == NextWake::Vsync {
            self.calls.ask_tick();
        }
        let timer = TimerSetting::of(next);
        timer == TimerSetting::Keep || self.calls.set_timer(timer)
    }

    /// Paints the background the client asks for, and answers that it is painted; with none,
    /// Windows paints what its class has, which is nothing. A client that runs is not asked: what
    /// it said after its last event is painted.
    fn erase_message(&self, context: usize) -> Option<isize> {
        let color = match self.client.try_borrow() {
            Ok(client) => client.as_ref()?.background(),
            Err(_) => self.page.get(),
        }?;
        self.calls.erase(context, color);
        Some(1)
    }

    /// The session's end. The question is answered yes at once, as Microsoft's page asks, and
    /// nothing is closed for it, since another app can refuse. When the session does end, the
    /// client has closed what outlives the process before this answers: Windows can end the process
    /// right after. A client that is running (a message sent from inside its work) is told as soon
    /// as it returns, which can be too late.
    fn session_message(&self, msg: u32, wparam: usize) -> Option<isize> {
        match session_end(msg, wparam)? {
            SessionEnd::Asked => Some(1),
            SessionEnd::Ends => {
                self.deliver(WindowEvent::SessionEnded);
                Some(0)
            }
            SessionEnd::GoesOn => Some(0),
        }
    }

    /// The session's and the system's messages: a lock, the window's activation, a setting
    /// changed, the text size's own message and the energy saver's broadcast. The procedure's answer, or `None` for another message.
    /// The activation still goes on to end the input.
    fn system_message(&self, msg: u32, wparam: usize, lparam: isize) -> Option<Option<isize>> {
        match msg {
            WM_WTSSESSION_CHANGE => {
                self.move_message(msg, wparam, lparam);
                Some(Some(0))
            }
            WM_ACTIVATE => {
                self.move_message(msg, wparam, lparam);
                None
            }
            WM_SETTINGCHANGE => {
                self.deliver(WindowEvent::SettingsChanged);
                Some(None)
            }
            WM_TEXT_SCALE => {
                self.deliver(WindowEvent::SettingsChanged);
                Some(Some(0))
            }
            // The energy saver; the clipboard keeps the other power broadcasts (the resume).
            WM_POWERBROADCAST if wparam == PBT_POWERSETTINGCHANGE => {
                self.energy_saver_notice(lparam);
                Some(Some(1))
            }
            _ => None,
        }
    }

    /// A power setting's notice: the settings are read again only when the energy saver's
    /// state changed since the notice before. A payload that is not the energy saver's `DWORD`
    /// of 0 or 1 is refused.
    fn energy_saver_notice(&self, lparam: isize) {
        let Some(on) = self
            .calls
            .power_setting(lparam)
            .as_ref()
            .and_then(energy_saver_of)
        else {
            return;
        };
        let mut saver = self.energy_saver.get();
        let changed = saver.notice(on);
        self.energy_saver.set(saver);
        if changed {
            self.deliver(WindowEvent::SettingsChanged);
        }
    }

    /// The title bar the client asked for, set when it is not the one set last. The client is
    /// free here.
    fn update_title(&self) {
        let (asked, set) = self.title.get();
        if let Some(dark) = asked
            && asked != set
        {
            self.title.set((asked, asked));
            self.calls.set_title_dark(dark);
        }
    }

    /// A message that can move the app to the background or back: the move is told, and the
    /// return asks the clip policy too.
    fn move_message(&self, msg: u32, wparam: usize, lparam: isize) {
        let moved = self.background.borrow_mut().message(msg, wparam, lparam);
        if let Some(moved) = moved {
            self.deliver(WindowEvent::Moved(moved));
            if moved == AppMove::ToFront {
                self.clipboard.returned(self.calls.clipboard());
            }
        }
    }

    fn size_message(&self, wparam: usize, lparam: isize) -> Option<isize> {
        let change = size(WM_SIZE, wparam, lparam)?;
        self.move_message(WM_SIZE, wparam, lparam);
        // A minimised window keeps its size.
        if let SizeChange::Sized {
            width_px,
            height_px,
        } = change
        {
            self.resized(width_px, height_px);
        }
        Some(0)
    }

    /// The window moved to a display of another scale: it takes the scale and goes where Windows
    /// suggests. `place` sends the new size back, which is told with the scale, so the client
    /// lays out once; the last line tells a scale whose window kept its size.
    fn dpi_message(&self, wparam: usize, lparam: isize) {
        let suggested = self.calls.suggested_rect(lparam);
        let Some(change) = dpi_change(WM_DPICHANGED, wparam, suggested) else {
            return;
        };
        let mut sizing = self.sizing.get();
        sizing.rescaled(change.scale);
        self.sizing.set(sizing);
        if let Some(rect) = change.window {
            self.calls.place(rect);
        }
        self.resize(|_| {});
    }

    fn resize(&self, change: impl FnOnce(&mut Sizing)) {
        let mut sizing = self.sizing.get();
        change(&mut sizing);
        let told = sizing.take_change();
        self.sizing.set(sizing);
        if let Some(viewport) = told {
            self.deliver(WindowEvent::Sized(viewport));
        }
    }

    /// The clipboard's messages, its timer and the wake from sleep: the procedure's answer, or
    /// `None` for a message that is not the clipboard's. The client is not told.
    fn clipboard_message(&self, msg: u32, wparam: usize) -> Option<Option<isize>> {
        let port = self.calls.clipboard();
        match msg {
            WM_TIMER if wparam == CLIP_TIMER_ID => self.clipboard.expired(port),
            // Windows' timers may not count the sleep: the deadline is read again on the wake.
            WM_POWERBROADCAST => {
                if wparam == PBT_APMRESUMEAUTOMATIC {
                    self.clipboard.expired(port);
                }
                return Some(None);
            }
            _ if self.clipboard.message(msg, wparam, port) => {}
            _ => return None,
        }
        Some(Some(0))
    }

    /// Carries out the clipboard's requests the client made, with the client free, and tells it
    /// what came of them. Nothing with no request.
    fn serve_clipboard(&self) {
        let requests = match self.client.try_borrow_mut() {
            Ok(mut client) => match client.as_mut() {
                Some(client) => client.take_clipboard(),
                None => return,
            },
            Err(_) => return,
        };
        if requests.is_empty() {
            return;
        }
        let answers = self.clipboard.serve(requests, self.calls.clipboard());
        if answers.copied.is_none() && answers.pasted.is_none() {
            return;
        }
        let answer = {
            let Ok(mut client) = self.client.try_borrow_mut() else {
                return;
            };
            let Some(client) = client.as_mut() else {
                return;
            };
            let answer = client.clipboard_answers(answers, self.calls.now_ns());
            self.after_client(&**client);
            answer
        };
        self.carry_out(answer);
    }

    /// One method of the text store (`crate::tsf::methods`): `body` runs on the app's core and
    /// the store's bookkeeping and answers its result and whether a frame is wanted; then what
    /// wakes the app next is arranged. `None` with no app, and while the client runs: a call of
    /// the text services that reaches the store from inside the client, which the order of
    /// calls of `crate::tsf` rules out. Anything else the client asks waits for its next event:
    /// the method runs inside a call of the text services. A refused timer closes the window
    /// once that call returned.
    pub(crate) fn text_store<R>(
        &self,
        body: impl FnOnce(&mut HostCore, &mut TextStore) -> (R, bool),
    ) -> Option<R> {
        let mut body = Some(body);
        let mut result = None;
        let answer = {
            let mut client = self.client.try_borrow_mut().ok()?;
            let client = client.as_mut()?;
            let mut call = |core: &mut HostCore, store: &mut TextStore| match body.take() {
                Some(body) => {
                    let (value, wanted) = body(core, store);
                    result = Some(value);
                    wanted
                }
                None => false,
            };
            let answer = client.text_store(&mut call, self.calls.now_ns());
            self.after_client(&**client);
            answer
        };
        if let Some(answer) = answer
            && !self.arrange(answer.next)
        {
            (self.errors)(LOOP_FAILED_LINE);
            self.close_later(LOOP_FAILED_EXIT_CODE);
        }
        result
    }

    /// Runs `body`, the work of one method of the text store, inside the boundary guard
    /// (desktop spec §14.9): a panic logs `panic=tsf_store` and answers `E_FAIL`, and the window
    /// closes with [`DISPATCH_PANIC_EXIT_CODE`], since the app's state is not trusted after it,
    /// at its next message: the method runs inside a call of the text services, which the window
    /// does not pull from under them.
    pub(crate) fn store_method(&self, body: impl FnOnce() -> i32) -> i32 {
        guard_callback(&*self.errors, STORE_ENTRY, None, || Some(body())).unwrap_or_else(|| {
            self.close_later(DISPATCH_PANIC_EXIT_CODE);
            E_FAIL
        })
    }

    /// Holds a close with `code` and posts `WM_CLOSE`, whose turn carries it out.
    fn close_later(&self, code: i32) {
        let mut held = self.held.get();
        held.hold_close(HeldClose {
            code: Some(code),
            destroy: true,
        });
        self.held.set(held);
        self.calls.post_close();
    }

    /// A key message the text services may eat first (`crate::tsf::keys`), offered with the
    /// client free; one they ate reaches the client as eaten. A method of the store can have
    /// moved the app's focus since the last turn (into a secret field, say), so the framework
    /// hears of the work owed first, and the key is offered only while both the app's focus and
    /// the one the framework was told are a field the store serves. While a text service holds a
    /// lock the framework cannot hear of a new field, so a key for one is not offered: it goes to
    /// the app and types. A key that comes while the
    /// client runs is not offered: the store could not answer.
    fn offer_key(
        &self,
        (msg, wparam, lparam): (u32, usize, isize),
        input: InputMessage,
    ) -> InputMessage {
        let InputMessage::Key { message, .. } = input else {
            return input;
        };
        self.serve_text();
        let live = match self.client.try_borrow() {
            Ok(client) => client.as_ref().map(|client| client.text_focus()),
            Err(_) => None,
        };
        let focus = live.filter(|live| live.is_field() && self.told.get().is_field());
        let Some(press) = focus.and_then(|focus| keys::offered(msg, wparam, focus)) else {
            return input;
        };
        if self.calls.text_services().key(press, wparam, lparam) {
            InputMessage::Eaten(message)
        } else {
            input
        }
    }

    /// Carries out the text services' work the client's calls left (`crate::tsf::TextWork`),
    /// with the client free: the old field's context goes while the store still serves nothing,
    /// then the focus, then the end of a composition, then the app's changes. Nothing while the
    /// client runs, and nothing with no work. No heap operation of its own.
    fn serve_text(&self) {
        let leaves = match self.client.try_borrow() {
            Ok(client) => client
                .as_ref()
                .is_some_and(|client| client.leaves_text_field()),
            Err(_) => return,
        };
        if leaves {
            self.calls.text_services().leave_field();
        }
        let work = match self.client.try_borrow_mut() {
            Ok(mut client) => match client.as_mut() {
                Some(client) => client.take_text_work(self.moved.take()),
                None => return,
            },
            Err(_) => return,
        };
        if work.is_empty() {
            return;
        }
        let port = self.calls.text_services();
        // Told only once the framework took it: a refused move keeps no key offered to a field
        // the framework does not have.
        if let Some(change) = work.focus
            && port.set_focus(change.focus, change.fresh)
        {
            self.told.set(change.focus);
        }
        if work.end_compositions {
            port.end_compositions();
        }
        if let Some(notices) = work.notices {
            port.notify(notices);
        }
    }

    /// Windows asks whether a pointer's contact is the window's to manipulate: a touchpad's goes
    /// to the viewport, put at the content's centre first unless a manipulation runs, and the pump
    /// starts. Any other, and one the viewport refuses, is Windows' (`None`).
    fn hit_test(&self, wparam: usize) -> Option<isize> {
        let (id, at) = touchpad_contact(wparam, &self.calls)?;
        let port = self.calls.manipulation();
        let mut manipulation = self.manipulation.get();
        let centre = if manipulation.is_running() {
            None
        } else {
            port.reset()
        };
        if !port.contact(id) {
            return None;
        }
        manipulation.contact(at, self.calls.now_ns(), centre);
        self.manipulation.set(manipulation);
        self.calls.ask_tick();
        Some(0)
    }

    /// While a manipulation runs, on each tick: the viewport's `Update`, then the scroll phases of
    /// its news, told to the client with the viewport's call over, and the next tick asked for.
    /// When a run ends, the viewport goes back to the content's centre. Nothing at rest.
    fn pump(&self) {
        let mut manipulation = self.manipulation.get();
        if !manipulation.is_pumping() {
            return;
        }
        let port = self.calls.manipulation();
        let now_ns = self.calls.now_ns();
        let was_running = manipulation.is_running();
        let scrolls = manipulation.step(port.update(), now_ns);
        if was_running && !manipulation.is_running() {
            // Back to the centre; the next contact reads the centre's transform again.
            let _ = port.reset();
        }
        let again = manipulation.tick_done(now_ns);
        self.manipulation.set(manipulation);
        for scroll in scrolls.iter() {
            let _ = self.input(InputMessage::Touchpad(scroll));
        }
        if again {
            self.calls.ask_tick();
        }
    }

    fn vsync_message(&self) {
        match self.calls.vsync_news() {
            VsyncNews::Nothing => {}
            VsyncNews::Tick => {
                self.pump();
                self.deliver(WindowEvent::Tick);
            }
            // No tick would come again: a window that cannot draw is no use.
            VsyncNews::Ended => self.close_with(Some(DISPATCH_PANIC_EXIT_CODE)),
        }
    }

    /// Accessibility's messages (`crate::accessibility`): the procedure's answer, or `None` for
    /// another message. The focus messages go on to the rest.
    fn accessibility_message(
        &self,
        msg: u32,
        wparam: usize,
        lparam: isize,
    ) -> Option<Option<isize>> {
        match msg {
            WM_GETOBJECT => Some(self.root_object(wparam, lparam)),
            WM_ACCESSIBILITY_ACTION => {
                self.run_actions();
                Some(Some(0))
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                self.calls.accessibility().focus(msg == WM_SETFOCUS);
                None
            }
            _ => None,
        }
    }

    /// `WM_GETOBJECT`: UI Automation's root is the adapter's, made active with the client's tree
    /// on the first ask; any other object id is Windows'. A client that runs cannot be asked: the
    /// adapter stands in a placeholder root, and the tree follows once the client returned.
    fn root_object(&self, wparam: usize, lparam: isize) -> Option<isize> {
        if !asks_for_root(lparam) {
            return None;
        }
        let mut initial = || {
            let tree = match self.client.try_borrow_mut() {
                Ok(mut client) => client.as_mut().and_then(|c| c.accessibility_activate()),
                Err(_) => None,
            };
            self.a11y_owed.set(tree.is_none());
            tree
        };
        self.calls
            .accessibility()
            .root_object(wparam, lparam, &mut initial)
    }

    /// Hands the adapter what the client's calls left (`crate::accessibility::WindowsSync`),
    /// with the client free: a fresh adapter first, then the tree, whose events can send the
    /// window `WM_GETOBJECT`. Nothing while the client runs.
    fn serve_accessibility(&self) {
        let owed = self.a11y_owed.take();
        let work = match self.client.try_borrow_mut() {
            Ok(mut client) => match client.as_mut() {
                Some(client) => {
                    let mut work = client.take_accessibility();
                    if owed {
                        work.tree = client.accessibility_activate().or(work.tree);
                    }
                    work
                }
                None => return,
            },
            Err(_) => {
                self.a11y_owed.set(owed);
                return;
            }
        };
        let port = self.calls.accessibility();
        if work.fresh {
            port.fresh();
        }
        if let Some(tree) = work.tree {
            port.update(tree);
        }
        if self.a11y_actions_owed.take() {
            self.run_actions();
        }
    }

    /// The actions the adapter queued, each told to the client and its answer carried out.
    /// A client that runs cannot be told: the requests not told go back to the front of the
    /// queue, and are run once it returned.
    fn run_actions(&self) {
        let mut waiting = self.calls.accessibility().take_actions().into_iter();
        while let Some(request) = waiting.next() {
            let answer = {
                let Ok(mut client) = self.client.try_borrow_mut() else {
                    let back = std::iter::once(request).chain(waiting).collect();
                    self.calls.accessibility().put_back(back);
                    self.a11y_actions_owed.set(true);
                    return;
                };
                let Some(client) = client.as_mut() else {
                    return;
                };
                let answer = client.accessibility_action(request, self.calls.now_ns());
                self.after_client(&**client);
                answer
            };
            self.carry_out(answer);
            self.serve_accessibility();
        }
        self.run_held();
    }

    /// [`WindowState::close`], with `code` in place of the client's.
    fn close_with(&self, code: Option<i32>) {
        self.close_path(code, true);
    }

    /// The close path, with `code` in place of the client's, and the window destroyed after when
    /// `destroy` says so.
    fn close_path(&self, code: Option<i32>, destroy: bool) {
        if self.close_client(HeldClose { code, destroy }) {
            self.calls.text_services().end();
            // UI Automation's providers hold the adapter's tree, not the window: it goes first.
            self.calls.accessibility().end();
            self.clipboard.exiting(self.calls.clipboard());
            if destroy {
                self.calls.destroy();
            }
        }
    }

    /// The close path up to the window itself: the window is hidden, unless Windows destroys it
    /// already, so none that draws no more stays on the screen while the client closes; the client
    /// closes and is gone, the timer is cancelled and the vsync thread ends. False when it was done
    /// before, and while the client runs: the close is held then, and [`WindowState::deliver`]
    /// carries it out once the client returned. The client is taken out first, so a message or a
    /// panic from here on finds none.
    fn close_client(&self, close: HeldClose) -> bool {
        // The borrow ends here: the client's close runs with the slot free.
        let taken = match self.client.try_borrow_mut() {
            Ok(mut client) => client.take(),
            Err(_) => {
                let mut held = self.held.get();
                held.hold_close(close);
                self.held.set(held);
                return false;
            }
        };
        let Some(client) = taken else {
            return false;
        };
        if close.destroy {
            self.calls.show(ShowAs::Hidden);
        }
        let closed = guard_callback(&*self.errors, CLOSE_ENTRY, DISPATCH_PANIC_EXIT_CODE, || {
            client.close()
        });
        self.exit.set(Some(close.code.unwrap_or(closed)));
        // The viewport goes while the window is still there.
        self.calls.manipulation().end();
        self.calls.set_timer(TimerSetting::Cancel);
        self.calls.end_vsync();
        true
    }
}
