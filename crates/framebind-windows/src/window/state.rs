//! The state of one window: its client and what its messages do.
//!
//! Windows is behind [`WindowCalls`], so the order of the calls and the close are tested on any
//! machine. Everything takes `&self`, because the window procedure can run again inside a call it
//! made. The client is borrowed only while it runs.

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

const CLOSE_ENTRY: &str = "window_close";

/// What the state needs from Windows for its window. The methods marked so can send the window a
/// message before they return.
pub(crate) trait WindowCalls: InputReads {
    /// The frame clock.
    fn now_ns(&self) -> i64;
    /// False when Windows refuses.
    fn set_timer(&self, setting: TimerSetting) -> bool;
    /// Sets the check run's timer. False when Windows refuses.
    fn set_check_timer(&self, delay_ms: u32) -> bool;
    /// Paints the drawing area with `color`. `context` comes from a message, and Windows refuses
    /// one that is not a drawing context.
    fn erase(&self, context: usize, color: Rgba);
    /// Asks the vsync thread for a tick.
    fn ask_tick(&self);
    /// Takes the vsync thread's news.
    fn vsync_news(&self) -> VsyncNews;
    fn end_vsync(&self);
    /// The rectangle a DPI message points to, as left, top, right and bottom. Four zeros, which are
    /// no valid rectangle, when the address cannot be read.
    fn suggested_rect(&self, lparam: isize) -> [i32; 4];
    /// Copies the `POWERBROADCAST_SETTING` a `PBT_POWERSETTINGCHANGE` points to. `None` when the
    /// address cannot be read.
    fn power_setting(&self, lparam: isize) -> Option<[u8; POWER_SETTING_BYTES]> {
        let _ = lparam;
        None
    }
    /// Moves the window. **Sends messages.**
    fn place(&self, rect: WindowRect);
    /// Shows or hides the window. **Sends messages.**
    fn show(&self, how: ShowAs);
    /// Destroys the window. **Sends messages.**
    fn destroy(&self);
    /// `system_cursor` is one of `messages::cursor::system_cursor`'s numbers.
    fn set_cursor(&self, system_cursor: u16);

    fn clipboard(&self) -> &dyn ClipboardPort {
        &NoClipboard
    }

    fn text_services(&self) -> &dyn TextServicesPort {
        &NoTextServices
    }

    /// Takes the input method from the window, or gives it back. False when Windows refuses.
    /// **Sends messages.**
    fn attach_input_method(&self, attach: bool) -> bool {
        let _ = attach;
        true
    }

    /// Posts `WM_CLOSE`, whose turn carries out a held close.
    fn post_close(&self) {}

    /// Without one every `WM_GETOBJECT` goes to Windows.
    fn accessibility(&self) -> &dyn AccessibilityPort {
        &NoAccessibilityPort
    }

    /// Without one a touchpad scrolls with wheel messages.
    fn manipulation(&self) -> &dyn ManipulationPort {
        &NoManipulation
    }

    /// Does nothing where Windows cannot change the title bar.
    fn set_title_dark(&self, dark: bool) {
        let _ = dark;
    }
}

/// Events that came while the client ran, the newest of each kind.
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

/// A close that has to wait until the client returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HeldClose {
    /// Replaces the client's exit code.
    code: Option<i32>,
    /// False when Windows is destroying the window already.
    destroy: bool,
}

impl Held {
    /// Replaces an older event of the same kind.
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

    /// The next event. The move and the size come first, so the others see them. What changes the
    /// app comes before the tick that draws it, and the closes come last.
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

    /// Keeps the first exit code. The window is destroyed if any of the closes asked for it.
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

/// The state of one window.
pub(crate) struct WindowState<C> {
    /// Borrowed only while the client runs. `None` once it is closed.
    client: RefCell<Option<Box<dyn WindowClient>>>,
    held: Cell<Held>,
    sizing: Cell<Sizing>,
    background: RefCell<Background>,
    /// The background the client asked for last.
    page: Cell<Option<Rgba>>,
    /// The process's exit code, once the window is closed.
    exit: Cell<Option<i32>>,
    /// Set by a panic in the client's code. Its state is not trusted from then on.
    has_panicked: Cell<bool>,
    cursor: Cell<CursorPlace>,
    /// The dark title bar the client asks for, and the one set last.
    title: Cell<(Option<bool>, Option<bool>)>,
    energy_saver: Cell<EnergySaver>,
    clipboard: ClipboardService,
    /// What the text services were told last.
    told: Cell<TsfFocus>,
    /// The window has the keyboard's focus.
    focused: Cell<bool>,
    /// The window's input method was taken away for a secret field.
    method_taken: Cell<bool>,
    /// The window has moved since the text services' work was last taken.
    moved: Cell<bool>,
    manipulation: Cell<Manipulation>,
    /// UI Automation asked for the tree while the client ran, so it is still owed.
    a11y_owed: Cell<bool>,
    /// Actions came while the client ran and are still owed.
    a11y_actions_owed: Cell<bool>,
    pub(super) calls: C,
    errors: Log,
}

impl<C: WindowCalls> WindowState<C> {
    /// `dpi` is that of the window's display.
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
            has_panicked: Cell::new(false),
            cursor: Cell::new(CursorPlace::new()),
            title: Cell::new((None, None)),
            energy_saver: Cell::new(EnergySaver::default()),
            clipboard: ClipboardService::new(calls.clipboard().window()),
            told: Cell::new(TsfFocus::Nothing),
            focused: Cell::new(false),
            method_taken: Cell::new(false),
            moved: Cell::new(false),
            manipulation: Cell::new(Manipulation::new()),
            a11y_owed: Cell::new(false),
            a11y_actions_owed: Cell::new(false),
            calls,
            errors,
        }
    }

    /// Handles a message. `None` leaves it to `DefWindowProcW`. A message that ends the input also
    /// goes to Windows, which has work of its own for it.
    pub(crate) fn message(&self, msg: u32, wparam: usize, lparam: isize) -> Option<isize> {
        #[cfg(test)]
        super::seen::note(msg, lparam);
        if matches!(msg, WM_SETFOCUS | WM_KILLFOCUS) {
            self.focused.set(msg == WM_SETFOCUS);
            self.serve_input_method();
        }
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
        // Windows does not define what happens when an app handles only some pointer messages.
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
            // Windows would destroy the window, but the client decides.
            WM_CLOSE => self.deliver(WindowEvent::CloseAsked),
            WM_QUERYENDSESSION | WM_ENDSESSION => return self.session_message(msg, wparam),
            // Sent by our own close too, which has then taken the client already.
            WM_DESTROY => self.close_path(None, false),
            // Windows has work of its own for a move.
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

    /// Makes a lost focus a move to the background. Set before the window is shown.
    pub(crate) fn mask_on_focus_loss(&self, on: bool) {
        self.background.borrow_mut().set_focus_rule(on);
    }

    /// Starts the check run's timer. Closes the window if Windows refuses it.
    pub(crate) fn check_in(&self, delay_ms: u32) {
        if !self.calls.set_check_timer(delay_ms) {
            self.fail();
        }
    }

    /// Sets the drawing area's size.
    pub(crate) fn resized(&self, width_px: i32, height_px: i32) {
        self.resize(|sizing| sizing.resized(width_px, height_px));
    }

    /// Tells the client `event` and does what it answers. While the client runs, the event is held
    /// and delivered by the call that runs it.
    pub(crate) fn deliver(&self, event: WindowEvent) {
        self.update_held(|held| held.hold(event));
        self.run_held();
    }

    /// Tells the client an input message. `None` leaves it to Windows.
    ///
    /// While the client runs it is not told at all. If a pointer's lift or cancel is lost that way,
    /// the end of the input is held, so no press stays open.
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
        // Before this message returns, so a copy or paste shortcut has worked by then.
        self.serve_clipboard();
        self.serve_text();
        self.serve_accessibility();
        self.run_held();
        answer.taken.then_some(0)
    }

    /// Delivers the held events, and carries out a held close.
    fn run_held(&self) {
        loop {
            // The client is free here, so a call that sends a message back finds it so.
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

    /// Runs `body` inside the boundary guard. After a panic the client's state is not trusted, so
    /// the window closes with [`DISPATCH_PANIC_EXIT_CODE`].
    pub(crate) fn guarded<T>(
        &self,
        entry: &'static str,
        body: impl FnOnce(&WindowState<C>) -> T,
    ) -> Option<T> {
        let done = guard_callback(&*self.errors, entry, None, || Some(body(self)));
        if done.is_none() {
            self.has_panicked.set(true);
            guard_callback(&*self.errors, entry, (), || {
                self.close_with(Some(DISPATCH_PANIC_EXIT_CODE));
            });
        }
        done
    }

    /// Closes the window, once.
    pub(crate) fn close(&self) {
        self.close_with(None);
    }

    /// Closes the window because Windows refused its timer or its wait.
    pub(crate) fn fail(&self) {
        (self.errors)(LOOP_FAILED_LINE);
        self.close_with(Some(LOOP_FAILED_EXIT_CODE));
    }

    /// Whether the client can be called now.
    #[cfg(test)]
    pub(super) fn is_client_free(&self) -> bool {
        self.client.try_borrow_mut().is_ok()
    }

    /// Takes the held close, unless the client still runs.
    fn take_held_close(&self) -> Option<HeldClose> {
        if self.client.try_borrow_mut().is_err() {
            return None;
        }
        self.update_held(|held| held.close.take())
    }

    /// Tells the client the next held event. `None` when there is none, or the client runs or is
    /// gone.
    fn ask_client(&self) -> Option<Answer> {
        let mut client = self.client.try_borrow_mut().ok()?;
        let client = client.as_mut()?;
        let event = self.update_held(Held::take);
        let answer = client.event(event?, self.calls.now_ns());
        self.after_client(&**client);
        Some(answer)
    }

    /// Reads the background, the title bar and the cursor after each call of the client.
    fn after_client(&self, client: &dyn WindowClient) {
        self.page.set(client.background());
        let (_, set) = self.title.get();
        self.title.set((client.title_dark(), set));
        let cursor = client.cursor();
        if let Some(set) = self.update_cursor(|place| place.asked(cursor)) {
            self.calls.set_cursor(system_cursor(set));
        }
    }

    fn update_held<T>(&self, change: impl FnOnce(&mut Held) -> T) -> T {
        let mut held = self.held.get();
        let done = change(&mut held);
        self.held.set(held);
        done
    }

    fn update_cursor<T>(&self, change: impl FnOnce(&mut CursorPlace) -> T) -> T {
        let mut place = self.cursor.get();
        let done = change(&mut place);
        self.cursor.set(place);
        done
    }

    /// Holds the end of the input for a lift or cancel the client cannot be told.
    fn hold_lost_lift(&self, message: &InputMessage) {
        let InputMessage::Pointer { message, .. } = message else {
            return;
        };
        if matches!(message.step, PointerStep::Up | PointerStep::Cancel) {
            self.update_held(|held| held.hold(WindowEvent::InputLost));
        }
    }

    /// Sets the app's cursor over the client area. `None` elsewhere, where Windows sets its own.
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

    /// Asks for a tick or sets the deadline timer. False when Windows refused the timer.
    fn arrange(&self, next: NextWake) -> bool {
        if next == NextWake::Vsync {
            self.calls.ask_tick();
        }
        let timer = TimerSetting::of(next);
        timer == TimerSetting::Keep || self.calls.set_timer(timer)
    }

    /// Paints the client's background. While the client runs, the last one it asked for is used.
    fn erase_message(&self, context: usize) -> Option<isize> {
        let color = match self.client.try_borrow() {
            Ok(client) => client.as_ref()?.background(),
            Err(_) => self.page.get(),
        }?;
        self.calls.erase(context, color);
        Some(1)
    }

    /// The end of the user's session. The question is answered with yes at once, as Microsoft asks,
    /// and nothing closes for it, since another app can still refuse. See
    /// <https://learn.microsoft.com/windows/win32/shutdown/wm-queryendsession>.
    ///
    /// If the client runs when the session ends, it is told once it returns, which can be too late.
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

    /// The messages about the session, the settings and the energy saver. The outer `None` passes
    /// the message on to the other handlers.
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
            // The clipboard handles the other power broadcasts.
            WM_POWERBROADCAST if wparam == PBT_POWERSETTINGCHANGE => {
                self.energy_saver_notice(lparam);
                Some(Some(1))
            }
            _ => None,
        }
    }

    /// Has the settings read again when the energy saver's state changed.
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

    /// Sets the title bar when the client asks for another one.
    fn update_title(&self) {
        let (asked, set) = self.title.get();
        if let Some(dark) = asked
            && asked != set
        {
            self.title.set((asked, asked));
            self.calls.set_title_dark(dark);
        }
    }

    /// Tells the client a move to the background or back. After the return, the clipboard checks a
    /// clear that is due.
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

    /// The window is on a display with another scale. `place` sends the new size back, so the size
    /// and the scale reach the client in one event. The last line covers a window that kept its
    /// size.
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

    /// The clipboard's messages, its timer and the wake from sleep. The outer `None` passes the
    /// message on.
    fn clipboard_message(&self, msg: u32, wparam: usize) -> Option<Option<isize>> {
        let port = self.calls.clipboard();
        match msg {
            WM_TIMER if wparam == CLIP_TIMER_ID => self.clipboard.expired(port),
            // Windows' timers may not count the time asleep, so the deadline is checked again.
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

    /// Carries out the client's clipboard requests and tells it the result.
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

    /// Runs a method of the text store on the app. `None` without an app and while the client runs.
    ///
    /// This happens inside a call of the text services. So only the next wake is arranged here, and
    /// if Windows refuses the timer the window closes later.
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

    /// Runs a method of the text store inside the boundary guard. After a panic it answers
    /// `E_FAIL`, and the window closes at its next message, not inside the text services' call.
    pub(crate) fn store_method(&self, body: impl FnOnce() -> i32) -> i32 {
        guard_callback(&*self.errors, STORE_ENTRY, None, || Some(body())).unwrap_or_else(|| {
            self.has_panicked.set(true);
            self.close_later(DISPATCH_PANIC_EXIT_CODE);
            E_FAIL
        })
    }

    /// Holds a close and posts `WM_CLOSE`, whose turn carries it out.
    fn close_later(&self, code: i32) {
        let close = HeldClose {
            code: Some(code),
            destroy: true,
        };
        self.update_held(|held| held.hold_close(close));
        self.calls.post_close();
    }

    /// Offers a key to the text services. If one takes it, the client gets it as
    /// [`InputMessage::Eaten`].
    ///
    /// A method of the store may have moved the app's focus since the last turn, for example into a
    /// secret field. The text services hear of that first, and get the key only if the app's focus
    /// and the one they were told are both a field of the store.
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

    /// Carries out the work for the text services. The old field's context goes first, while the
    /// store serves no field.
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
        // Before the text services' own focus moves, so that theirs is the last word.
        self.serve_input_method();
        if work.is_empty() {
            return;
        }
        let port = self.calls.text_services();
        // If the change was refused, `told` stays, so no key is offered for a field the text
        // services do not have.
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

    /// Takes the window's input method away while a secret field has the keyboard's focus, and gives
    /// it back otherwise. A step that Windows refuses is tried again at the next turn.
    fn serve_input_method(&self) {
        let take = self.focused.get()
            && match self.client.try_borrow() {
                Ok(client) => client
                    .as_ref()
                    .is_some_and(|client| client.text_focus() == TsfFocus::Secret),
                // Asked again once the client has returned.
                Err(_) => return,
            };
        if take != self.method_taken.get() && self.calls.attach_input_method(!take) {
            self.method_taken.set(take);
        }
    }

    /// Hands a touchpad's contact to the viewport, which is first put back at the content's centre
    /// unless a manipulation runs. `None` leaves any other contact to Windows.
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

    /// Updates the viewport on a tick and tells the client the scroll phases that come of it. Does
    /// nothing at rest.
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
            // The next contact reads the centre's transform again.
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
            // No tick would ever come, so the window could not draw. The app is sound and saves.
            VsyncNews::Ended => self.close_with(Some(LOOP_FAILED_EXIT_CODE)),
        }
    }

    /// The accessibility messages. The outer `None` passes the message on, as for the focus
    /// messages.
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

    /// Answers UI Automation's request for the window's root. If the client runs, the adapter uses
    /// a placeholder and gets the tree once the client has returned.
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

    /// Carries out the work for the accessibility adapter. The tree's events can send the window
    /// `WM_GETOBJECT`.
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

    /// Carries out the queued actions. If the client runs, they go back to the front of the queue
    /// and run once it has returned.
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
            // The action can focus a secret field, and the next message can be a key.
            self.serve_text();
            self.serve_accessibility();
        }
        self.run_held();
    }

    fn close_with(&self, code: Option<i32>) {
        self.close_path(code, true);
    }

    /// Closes the client, then everything that needs the window, then the window itself.
    fn close_path(&self, code: Option<i32>, destroy: bool) {
        if self.close_client(HeldClose { code, destroy }) {
            // The client is gone, so this gives a taken input method back.
            self.serve_input_method();
            self.calls.text_services().end();
            // UI Automation's providers hold the adapter's tree and not the window.
            self.calls.accessibility().end();
            self.clipboard.exiting(self.calls.clipboard());
            if destroy {
                self.calls.destroy();
            }
        }
    }

    /// Closes the client. False when that has happened before, or when the client runs and the
    /// close is held.
    ///
    /// The client is taken out first, so a message or a panic from here on finds none. The window
    /// is hidden while the client closes, since it no longer draws.
    fn close_client(&self, close: HeldClose) -> bool {
        // The borrow ends here, before the client's close runs.
        let taken = match self.client.try_borrow_mut() {
            Ok(mut client) => client.take(),
            Err(_) => {
                self.update_held(|held| held.hold_close(close));
                return false;
            }
        };
        let Some(mut client) = taken else {
            return false;
        };
        if close.destroy {
            self.calls.show(ShowAs::Hidden);
        }
        let closed = guard_callback(&*self.errors, CLOSE_ENTRY, DISPATCH_PANIC_EXIT_CODE, || {
            if self.has_panicked.get() {
                client.panicked();
            }
            client.close()
        });
        self.exit.set(Some(close.code.unwrap_or(closed)));
        // The viewport has to go before the window.
        self.calls.manipulation().end();
        self.calls.set_timer(TimerSetting::Cancel);
        self.calls.end_vsync();
        true
    }
}
