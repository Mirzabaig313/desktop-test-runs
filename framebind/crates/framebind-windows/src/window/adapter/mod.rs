//! The app's window client: the desktop driver over the Windows input, with the backends of the
//! start order and the close that drops them on the render thread (`window` module docs have the
//! table of what each event does).
//!
//! What only Windows can do is behind [`ClientCalls`], so the adapter runs in the tests of any
//! machine with the host's fake backend.

use std::sync::Arc;

use framebind_host::app_config::CLOSED_EXIT_CODE;
use framebind_host::driver::BackendChoice;
use framebind_host::driver::check::{CheckRun, CheckStep};
use framebind_host::driver::{Configure, Driver, Guarded};
use framebind_host::host::viewport::Viewport;
use framebind_host::host::{AccessibilitySync, HostCore};
use framebind_host::surface::SurfaceWindow;
use framebind_host::vsync_arm::NextWake;
use framebind_render::backend::RenderBackend;
use framebind_render::color::Rgba;
use framebind_render::geometry::Size;
use framebind_render::renderer_config::RendererConfig;

use super::input::{InputAnswer, InputMessage};
use super::{Answer, ShowAs, WindowAsk, WindowClient, WindowEvent};
use crate::accessibility::{AccessibilityWork, WindowsSync};
use crate::backend_choice::{Refusal, StartOrder};
use crate::background::AppMove;
use crate::clipboard::requests::{ClipAnswers, ClipRequests, tell_app};
use crate::tsf::store::{StoreCalls, TextStore};
use crate::tsf::{TextWork, TsfFocus};

use crate::held_backend::{Release, hold};
use crate::input::WindowsInput;
use crate::input::keyboard::KeyboardEvents;
use crate::input::pointer::PointerEvents;
use crate::settings::{Readings, WindowsSettings};
use framebind_core::Cursor;

#[cfg(test)]
mod tests;

/// The exit code when no backend draws into the window: every one of the start order was refused
/// (the Linux host's is the same).
pub(crate) const NO_DEVICE_EXIT_CODE: i32 = 3;

/// What the client asks of Windows, apart from the window's own calls.
pub(crate) trait ClientCalls<W> {
    /// The backend `choice` for `window`, at `size`, with what the app asked of the renderer.
    fn make_backend(
        &self,
        choice: BackendChoice,
        window: &W,
        size: Size,
        config: &RendererConfig,
    ) -> Result<Box<dyn RenderBackend>, Refusal>;
    /// No backend of the start order started: the window closes with [`NO_DEVICE_EXIT_CODE`].
    fn no_backend(&self);
    /// The signal a [`Release`] calls, from any thread, once its backend is gone.
    fn release_signal(&self) -> Box<dyn Fn() + Send + Sync>;
    /// Waits until `release` says its backend is gone, letting every message sent to this thread
    /// run meanwhile.
    fn wait_released(&self, release: &Release);
    /// The process's CPU time in ticks of 10 ms, `None` when it cannot be read.
    fn cpu_ticks(&self) -> Option<u64>;
    /// The system's settings as read now (`crate::settings`); nothing read by default.
    fn read_settings(&self) -> Readings {
        Readings::default()
    }
}

/// The app's client of one window (module docs).
pub(crate) struct DriverClient<W: SurfaceWindow, C> {
    driver: Driver<W, WindowsInput, WindowsSync>,
    /// The window until the first size hands it to the driver.
    window: Option<W>,
    calls: C,
    order: StartOrder,
    /// The release of the backend that draws, from the first size on.
    release: Option<Arc<Release>>,
    /// The check run, with `--check`.
    check: Option<CheckRun>,
    /// Whether the window was asked to show.
    shown: bool,
    /// The exit code the close gives the driver, once the app is to end: a start that failed, or
    /// the end of the session.
    ends_with: Option<i32>,
}

impl<W: SurfaceWindow, C: ClientCalls<W>> DriverClient<W, C> {
    /// The client of `window`, whose backends `calls` makes in `order`.
    /// The system's settings are written into the app before its first size.
    pub(crate) fn new(
        mut driver: Driver<W, WindowsInput, WindowsSync>,
        window: W,
        calls: C,
        order: StartOrder,
        check: Option<CheckRun>,
    ) -> DriverClient<W, C> {
        WindowsSettings::of(calls.read_settings()).apply(&mut driver);
        DriverClient {
            driver,
            window: Some(window),
            calls,
            order,
            release: None,
            check,
            shown: false,
            ends_with: None,
        }
    }

    /// The first size makes the backend, draws and asks for the window to be shown; a later
    /// one resizes, or rescales, the app.
    fn sized(&mut self, viewport: Viewport, now_ns: i64) -> (NextWake, WindowAsk) {
        let asked = configure_of(viewport, self.driver.is_suspended());
        let errors = self.driver.errors();
        let (calls, order, release) = (&self.calls, &mut self.order, &mut self.release);
        let made =
            self.driver
                .configure(asked, now_ns, &mut self.window, |window, size, config| {
                    let make = |choice| calls.make_backend(choice, window, size, config);
                    let started = order.start(make, &*errors)?;
                    let (backend, kept) = hold(started.backend, calls.release_signal());
                    *release = Some(kept);
                    Ok::<_, Refusal>(Box::new(backend) as Box<dyn RenderBackend>)
                });
        match made {
            Ok(next) if !self.shown && self.release.is_some() => {
                self.shown = true;
                (next, WindowAsk::Show(ShowAs::Shown))
            }
            Ok(next) => (next, WindowAsk::Nothing),
            Err(refusal) => {
                // A fixed word, never the error's text.
                errors(&format!("render_error={}", refusal.kind()));
                self.ends_with.get_or_insert(NO_DEVICE_EXIT_CODE);
                self.calls.no_backend();
                (NextWake::Unchanged, WindowAsk::Close)
            }
        }
    }

    /// The app goes to the background, masked and suspended, or comes back.
    fn moved(&mut self, to: AppMove, now_ns: i64) -> NextWake {
        let background = to == AppMove::ToBackground;
        if !background {
            self.driver.foreground(true);
        }
        let next = match self.driver.viewport() {
            Some(viewport) => {
                let asked = configure_of(viewport, background);
                let no_backend = |_: &W, _, _: &RendererConfig| Err(Refusal::NoneLeft);
                self.driver
                    .configure(asked, now_ns, &mut None, no_backend)
                    .unwrap_or(NextWake::Unchanged)
            }
            None => NextWake::Unchanged,
        };
        if background {
            self.driver.foreground(false);
        }
        next
    }

    /// The plugins are closed, with their bounded wait, before Windows ends the process. The rest
    /// of the close waits for the render thread with no bound, so it is not done here: the deadline
    /// asked for comes to the loop at once, and its answer asks for the close.
    fn session_ended(&mut self) -> Answer {
        // Windows can end the process as soon as `WM_ENDSESSION` is answered: the mask, the wipe
        // and the purge come now, not at the next wake.
        if !self.driver.is_suspended() {
            self.driver.foreground(false);
        }
        self.driver.core.close_plugins();
        self.ends_with.get_or_insert(CLOSED_EXIT_CODE);
        Answer::new(NextWake::Deadline { delay_ms: 0 }, WindowAsk::Nothing)
    }

    /// One step of the check run: its lines, and its timer again or the close.
    fn check_step(&mut self) -> WindowAsk {
        let Some(check) = self.check.as_mut() else {
            return WindowAsk::Nothing;
        };
        let counts = self.driver.check_counts();
        let errors = self.driver.errors();
        let calls = &self.calls;
        match check.timer_fired(counts, || calls.cpu_ticks(), &*errors) {
            CheckStep::Again { delay_ms } => WindowAsk::CheckIn { delay_ms },
            CheckStep::Finish => WindowAsk::Close,
        }
    }
}

impl<W: SurfaceWindow, C: ClientCalls<W>> WindowClient for DriverClient<W, C> {
    fn event(&mut self, event: WindowEvent, now_ns: i64) -> Answer {
        let (next, ask) = match event {
            WindowEvent::Sized(viewport) => self.sized(viewport, now_ns),
            WindowEvent::Moved(to) => (self.moved(to, now_ns), WindowAsk::Nothing),
            WindowEvent::Tick => (self.driver.tick(now_ns), WindowAsk::Nothing),
            WindowEvent::Deadline => (self.driver.deadline_reached(), WindowAsk::Nothing),
            WindowEvent::Wake => (self.driver.wake(now_ns), WindowAsk::Nothing),
            WindowEvent::InputLost => {
                let wanted = self.driver.end_input();
                (self.driver.input(wanted, now_ns), WindowAsk::Nothing)
            }
            WindowEvent::Check => (NextWake::Unchanged, self.check_step()),
            WindowEvent::SettingsChanged => {
                let settings = WindowsSettings::of(self.calls.read_settings());
                let changed = settings.apply(&mut self.driver);
                (self.driver.input(changed, now_ns), WindowAsk::Nothing)
            }
            WindowEvent::LowMemory => {
                let wanted = self.driver.core.clear_text_caches();
                (self.driver.input(wanted, now_ns), WindowAsk::Nothing)
            }
            WindowEvent::CloseAsked => (NextWake::Unchanged, WindowAsk::Close),
            WindowEvent::SessionEnded => return self.session_ended(),
        };
        self.answer(next, ask)
    }

    /// A pointer or wheel message the window took is answered by the window, so Windows makes no
    /// mouse message of it; a key or character goes to Windows when the app left it.
    fn input(&mut self, message: InputMessage, now_ns: i64) -> InputAnswer {
        let driver = &mut self.driver;
        let (taken, next) = match message {
            InputMessage::Pointer { message, samples } => {
                let next = driver.pointer(message, samples.as_slice(), now_ns);
                (next.is_some(), next)
            }
            InputMessage::Wheel {
                wheel,
                settings,
                origin,
            } => {
                let next = driver.wheel(wheel, settings, origin, now_ns);
                (next.is_some(), next)
            }
            InputMessage::Touchpad(scroll) => {
                let next = driver.touchpad(scroll, now_ns);
                (next.is_some(), next)
            }
            InputMessage::Key {
                message,
                mods,
                base,
            } => {
                let answer = driver.key(message, mods, base, now_ns);
                (answer.taken, Some(answer.next))
            }
            InputMessage::Eaten(message) => {
                let answer = driver.eaten(message);
                (answer.taken, Some(answer.next))
            }
            InputMessage::Character {
                msg,
                wparam,
                lparam,
                mods,
            } => {
                let answer = driver.character(msg, wparam, lparam, mods, now_ns);
                (
                    answer.is_some_and(|answer| answer.taken),
                    answer.map(|answer| answer.next),
                )
            }
        };
        let next = next.unwrap_or(NextWake::Unchanged);
        InputAnswer {
            taken,
            answer: self.answer(next, WindowAsk::Nothing),
        }
    }

    fn cursor(&self) -> Cursor {
        self.driver.core.cursor()
    }

    fn text_store(
        &mut self,
        body: &mut dyn FnMut(&mut HostCore, &mut TextStore) -> bool,
        now_ns: i64,
    ) -> Option<Answer> {
        let next = self.driver.store_call(body, now_ns);
        Some(self.answer(next, WindowAsk::Nothing))
    }

    fn accessibility_activate(&mut self) -> Option<accesskit::TreeUpdate> {
        let driver = &mut self.driver;
        Some(driver.accessibility.activate(&mut driver.core.app))
    }

    fn take_accessibility(&mut self) -> AccessibilityWork {
        self.driver.accessibility.take_work()
    }

    /// The tree the action changed goes at once (`now_ns` `None`): the screen reader waits on it.
    fn accessibility_action(&mut self, request: accesskit::ActionRequest, now_ns: i64) -> Answer {
        let driver = &mut self.driver;
        let ran = driver.core.app.accessibility_action(request);
        let density = driver.core.density();
        driver
            .accessibility
            .sync(&mut driver.core.app, density, None);
        let next = driver.input(ran, now_ns);
        self.answer(next, WindowAsk::Nothing)
    }

    fn text_focus(&self) -> TsfFocus {
        self.driver.shell_input.store.focus()
    }

    fn take_text_work(&mut self, moved: bool) -> TextWork {
        self.driver.text_work(moved)
    }

    fn title_dark(&self) -> Option<bool> {
        Some(self.driver.core.page_dark())
    }

    fn take_clipboard(&mut self) -> ClipRequests {
        std::mem::take(&mut self.driver.shell_input.clipboard)
    }

    /// Tells the app (`tell_app`), then does what follows a call into it.
    fn clipboard_answers(&mut self, answers: ClipAnswers, now_ns: i64) -> Answer {
        let wanted = tell_app(&mut self.driver.core, answers);
        let next = self.driver.input(wanted, now_ns);
        self.answer(next, WindowAsk::Nothing)
    }

    /// The app's page colour until a frame was presented: a window shown before its first
    /// present shows the page, never white or what was behind it. Nothing after, so a resize
    /// does not paint over the last frame.
    fn background(&self) -> Option<Rgba> {
        let core = &self.driver.core;
        let presented = core.presented_frames();
        if presented != 0 && presented != u64::MAX {
            return None;
        }
        Some(core.page_color(core.page_dark()))
    }

    /// The backend dropped on the render thread while this thread lets the messages sent to it
    /// run (`crate::held_backend`), then the driver's finish, which closes the plugins (with a
    /// bounded wait for their platform halves) and stops the render thread, now empty.
    fn close(mut self: Box<Self>) -> i32 {
        // The background sequence first: masked, wiped and purged, unless
        // the app is there already.
        if !self.driver.is_suspended() {
            self.driver.foreground(false);
        }
        if let Some(release) = self.release.take()
            && !release.is_released()
        {
            self.driver.core.surface_call(release.drop_call());
            self.calls.wait_released(&release);
        }
        self.driver
            .finish(self.ends_with.unwrap_or(CLOSED_EXIT_CODE));
        self.driver.exit_code().unwrap_or(CLOSED_EXIT_CODE)
    }
}

impl<W: SurfaceWindow, C> DriverClient<W, C> {
    /// `ask`, or the close once the app is to end.
    fn answer(&self, next: NextWake, ask: WindowAsk) -> Answer {
        let ending = self.ends_with.is_some() || self.driver.exit_code().is_some();
        Answer::new(next, if ending { WindowAsk::Close } else { ask })
    }
}

/// The driver's configure of a window of `viewport`'s size and scale.
fn configure_of(viewport: Viewport, suspended: bool) -> Configure {
    // A side past `i32` is refused by the driver's size step.
    let side = |px: u32| i32::try_from(px).unwrap_or(i32::MAX);
    Configure {
        width: side(viewport.width_px),
        height: side(viewport.height_px),
        scale: viewport.scale,
        suspended,
    }
}
