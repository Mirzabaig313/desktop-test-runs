//! The live update card: starts, steps and ends a live update of the Live Updates plugin.
//!
//! Every text in it is a fixed sample, so nothing a user typed leaves the app. A Start button asks
//! for the notification permission and starts in the reply. The handle lives in the closures of the
//! card's buttons, so popping the page ends the live update.
//!
//! "Advance every second" uses a thread of its own ([`stepper`]), because a frame ticker does not
//! run while the app is in the background.

pub(crate) mod stepper;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_core::plugin::PluginError;
use framebind_core::{LiveRegion, Rgba, Signal, UiSender, View, effect, signal, ui_channel};
use framebind_plugin_live_update::{
    self as live, Access, LiveContent, LiveState, LiveUpdate, LiveUpdateError, LockScreen, Point,
    Progress, Promotion, PromotionAccess, Refusal, Segment,
};
use framebind_widgets::{ButtonVariant, SPACE, button, card, row, text};

use super::{Pending, cancel};
use crate::card_header;
use stepper::{StepEvent, StepThread};

const PROGRESS_TITLE: &str = "Sample progress";
const JOURNEY_TITLE: &str = "Sample journey";
const COUNTDOWN_TITLE: &str = "Sample countdown";
const SAMPLE_TEXT: &str = "Fixed sample text from the gallery";

const BAR_END: u32 = 100;
/// How far "Advance" moves the bar.
const STEP: u32 = 10;
/// How far "Advance every second" moves the bar each second.
const AUTO_STEP: u32 = 1;
const SEGMENT_LENGTH: u32 = BAR_END / 4;
const JOURNEY_POINTS: [u32; 2] = [SEGMENT_LENGTH, 3 * SEGMENT_LENGTH];
const JOURNEY_COLORS: [Rgba; 4] = [
    Rgba(0x1E, 0x88, 0xE5, 0xFF),
    Rgba(0x43, 0xA0, 0x47, 0xFF),
    Rgba(0xFB, 0x8C, 0x00, 0xFF),
    Rgba(0x8E, 0x24, 0xAA, 0xFF),
];
/// Ten minutes, in ms.
const COUNTDOWN_MS: u32 = 600_000;
/// The only text on a locked screen when the user hides sensitive content.
const PUBLIC_TITLE: &str = "Sample public title";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sample {
    Progress,
    Journey,
    Countdown,
}

/// The choice of a lock picker, here and on the Notifications card.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LockChoice {
    Hidden,
    PublicTitle,
    Shown,
}

impl LockChoice {
    pub(super) fn lock_screen(self) -> LockScreen {
        match self {
            LockChoice::Hidden => LockScreen::Hidden,
            LockChoice::PublicTitle => LockScreen::ShownUnlessUserHidesContent {
                public_title: Some(PUBLIC_TITLE),
            },
            LockChoice::Shown => LockScreen::Shown,
        }
    }

    fn words(self) -> &'static str {
        match self {
            LockChoice::Hidden => "hidden",
            LockChoice::PublicTitle => "public title",
            LockChoice::Shown => "shown",
        }
    }
}

struct Running {
    handle: LiveUpdate,
    sample: Sample,
    value: Cell<u32>,
}

/// What the card's buttons share. The state line reads `slot` again when `epoch` changes, and shows
/// `idle` while the slot is empty.
#[derive(Clone)]
struct LiveCard {
    slot: Rc<RefCell<Option<Running>>>,
    epoch: Signal<u32>,
    idle: Signal<&'static str>,
    /// The lock screen mode of the next start or update.
    lock: Signal<LockChoice>,
    /// Whether "Advance every second" is on.
    auto: Signal<bool>,
    /// Where the step thread sends its events. Set once, when the card is built.
    steps: Rc<RefCell<Option<UiSender<StepEvent>>>>,
    /// At most one thread, which runs while `auto` is on.
    thread: Rc<RefCell<Option<StepThread>>>,
    /// The number of the running thread. An event with an older number arrived late and is dropped.
    run: Rc<Cell<u32>>,
    /// The pending permission request, which the next tap cancels.
    request: Pending,
}

impl LiveCard {
    fn new() -> LiveCard {
        LiveCard {
            slot: Rc::default(),
            epoch: signal(0),
            idle: signal("not started"),
            lock: signal(LockChoice::Hidden),
            auto: signal(false),
            steps: Rc::default(),
            thread: Rc::default(),
            run: Rc::default(),
            request: Pending::default(),
        }
    }

    /// Call it after a change to the slot.
    fn changed(&self) {
        self.epoch.update(|n| *n += 1);
    }

    fn state_line(&self) -> String {
        self.epoch.get();
        match self.slot.borrow().as_ref() {
            Some(running) => state_text(running.handle.state()).to_owned(),
            None => self.idle.get().to_owned(),
        }
    }

    fn end(&self) {
        let old = self.slot.borrow_mut().take();
        if let Some(running) = old {
            running.handle.end();
            self.idle.set("ended");
            self.changed();
        }
    }

    /// Asks for the notification permission and starts in the reply.
    fn ask_to_start(&self, sample: Sample) {
        cancel(&self.request);
        let card = self.clone();
        let handle = live::request_notifications(move |reply| card.start_after(sample, reply));
        *self.request.borrow_mut() = Some(handle);
    }

    fn start_after(&self, sample: Sample, reply: Result<Access, PluginError>) {
        match reply {
            Ok(access) if access.notifications => self.start(sample),
            Ok(_) => self.refuse("refused: notifications off"),
            Err(PluginError::Missing | PluginError::HostGone) => {
                self.refuse("refused: unavailable");
            }
            Err(_) => self.refuse("refused: failed"),
        }
    }

    /// Ends the running live update as well, so that the line shows why nothing started.
    fn refuse(&self, why: &'static str) {
        self.end();
        self.idle.set(why);
        self.changed();
    }

    fn start(&self, sample: Sample) {
        self.end();
        match live::start(content(sample, 0, self.lock.get_untracked())) {
            Ok(handle) => {
                *self.slot.borrow_mut() = Some(Running {
                    handle,
                    sample,
                    value: Cell::new(0),
                });
            }
            Err(error) => self.idle.set(start_failure(&error)),
        }
        self.changed();
    }

    /// Moves the bar by `step`, up to its end. A countdown has no bar. When the plugin refuses the
    /// update, the state line shows why.
    fn advance_by(&self, step: u32) {
        let slot = self.slot.borrow();
        let Some(running) = slot.as_ref() else {
            return;
        };
        if running.sample == Sample::Countdown {
            return;
        }
        let value = (running.value.get() + step).min(BAR_END);
        running.value.set(value);
        let lock = self.lock.get_untracked();
        let _ = running.handle.update(content(running.sample, value, lock));
    }

    /// Whether there is nothing left to step. Tracks the state.
    fn is_over(&self) -> bool {
        self.epoch.get();
        self.has_nothing_to_step()
    }

    /// [`Self::is_over`] without tracking.
    fn has_nothing_to_step(&self) -> bool {
        match self.slot.borrow().as_ref() {
            Some(running) => {
                running.sample == Sample::Countdown
                    || !matches!(
                        running.handle.state(),
                        LiveState::Starting | LiveState::Shown { .. }
                    )
            }
            None => true,
        }
    }

    fn at_end_of_bar(&self) -> bool {
        let slot = self.slot.borrow();
        slot.as_ref().is_some_and(|r| r.value.get() >= BAR_END)
    }

    fn toggle_auto(&self) {
        if self.auto.get_untracked() {
            self.stop_auto();
        } else {
            self.start_auto();
        }
    }

    /// Starts the step thread. The switch stays off when there is nothing to step or the system
    /// starts no thread.
    fn start_auto(&self) {
        if self.has_nothing_to_step() {
            return;
        }
        let Some(steps) = self.steps.borrow().clone() else {
            return;
        };
        let run = self.run.get().wrapping_add(1);
        let Some(thread) = StepThread::start(steps, run) else {
            return;
        };
        self.run.set(run);
        *self.thread.borrow_mut() = Some(thread);
        self.auto.set(true);
    }

    fn stop_auto(&self) {
        self.end_thread();
        if self.auto.get_untracked() {
            self.auto.set(false);
        }
    }

    fn end_thread(&self) {
        let thread = self.thread.borrow_mut().take();
        drop(thread);
    }

    /// An event of the step thread. One from an earlier run, or from before the switch went off, is
    /// dropped.
    fn on_event(&self, event: StepEvent) {
        match event {
            StepEvent::Step(run) if self.is_current(run) => {
                self.advance_by(AUTO_STEP);
                if self.is_over() || self.at_end_of_bar() {
                    self.stop_auto();
                }
            }
            StepEvent::Ended(run) if self.is_current(run) => self.stop_auto(),
            StepEvent::Step(_) | StepEvent::Ended(_) => {}
        }
    }

    fn is_current(&self, run: u32) -> bool {
        run == self.run.get() && self.auto.get_untracked()
    }
}

fn content(sample: Sample, value: u32, lock: LockChoice) -> LiveContent {
    let shared = LiveContent {
        text: Some(SAMPLE_TEXT.to_owned()),
        lock_screen: lock.lock_screen(),
        ..LiveContent::default()
    };
    match sample {
        Sample::Progress => LiveContent {
            title: PROGRESS_TITLE.to_owned(),
            chip_text: Some(format!("{value}%")),
            progress: Progress::Determinate {
                value,
                max: BAR_END,
            },
            ..shared
        },
        Sample::Journey => LiveContent {
            title: JOURNEY_TITLE.to_owned(),
            chip_text: Some(format!("{value}%")),
            progress: Progress::Journey {
                value,
                segments: JOURNEY_COLORS
                    .map(|color| Segment {
                        length: SEGMENT_LENGTH,
                        color,
                    })
                    .to_vec(),
                points: JOURNEY_POINTS
                    .map(|position| Point {
                        position,
                        color: Rgba(0xFF, 0xFF, 0xFF, 0xFF),
                    })
                    .to_vec(),
            },
            ..shared
        },
        Sample::Countdown => LiveContent {
            title: COUNTDOWN_TITLE.to_owned(),
            countdown_ms: Some(COUNTDOWN_MS),
            ..shared
        },
    }
}

fn start_failure(error: &LiveUpdateError) -> &'static str {
    match error {
        LiveUpdateError::TooManyLiveUpdates => "too many live updates",
        _ => "content refused",
    }
}

fn state_text(state: LiveState) -> &'static str {
    match state {
        LiveState::Starting => "starting",
        LiveState::Shown { promotion } => shown_text(promotion),
        LiveState::Refused(refusal) => refused_text(refusal),
        LiveState::Removed => "removed from the shade",
        LiveState::Ended => "ended",
        _ => "unknown state",
    }
}

fn shown_text(promotion: Promotion) -> &'static str {
    match promotion {
        Promotion::Promoted => "shown, promoted",
        Promotion::Requested => "shown, promotion requested",
        Promotion::NotAllowed => "shown, promotion not allowed",
        Promotion::Unsupported => "shown, promotion unsupported",
        _ => "shown",
    }
}

fn refused_text(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::NotificationsOff => "refused: notifications off",
        Refusal::ChannelOff => "refused: channel off",
        Refusal::Unavailable => "refused: unavailable",
        Refusal::Failed => "refused: failed",
        _ => "refused",
    }
}

fn promotion_access_text(promotion: PromotionAccess) -> &'static str {
    match promotion {
        PromotionAccess::Allowed => "allowed",
        PromotionAccess::NotAllowed => "not allowed",
        PromotionAccess::Unsupported => "unsupported",
        _ => "unknown",
    }
}

fn access_text(reply: Result<Access, PluginError>) -> String {
    match reply {
        Ok(access) => format!(
            "notifications {}, promotion {}, platform level {}",
            if access.notifications { "on" } else { "off" },
            promotion_access_text(access.promotion),
            access.platform_level
        ),
        Err(error) => error_text(&error),
    }
}

fn opened_text(reply: Result<bool, PluginError>) -> String {
    match reply {
        Ok(true) => "opened".to_owned(),
        Ok(false) => "no such page on this phone".to_owned(),
        Err(error) => error_text(&error),
    }
}

/// An error as text. The platform half's own message is left out, and only its code is shown.
fn error_text(error: &PluginError) -> String {
    match error {
        PluginError::Missing | PluginError::HostGone => "unavailable".to_owned(),
        PluginError::Plugin { code, .. } => format!("plugin error {code}"),
        other => format!("{other:?}"),
    }
}

/// Cancels the button's earlier call, asks again, and puts the reply's text in `line`.
fn ask<R: 'static>(
    pending: &Pending,
    line: Signal<String>,
    call: impl FnOnce(Box<dyn FnOnce(R)>) -> framebind_core::plugin::CallHandle,
    text: fn(R) -> String,
) {
    cancel(pending);
    let handle = call(Box::new(move |reply| line.set(text(reply))));
    *pending.borrow_mut() = Some(handle);
}

pub(crate) fn live_update_card() -> impl View {
    let live_card = LiveCard::new();
    watch_auto(&live_card);
    let (access, settings) = (
        signal("not read yet".to_owned()),
        signal("not opened yet".to_owned()),
    );
    let (state, lock, auto) = (live_card.clone(), live_card.clone(), live_card.clone());
    card((
        card_header("Live update", "a phone notification"),
        start_row(live_card.clone()),
        step_row(live_card.clone()),
        lock_row(live_card.clone()),
        end_row(live_card),
        access_row(access),
        settings_row(settings),
        text(move || state.state_line())
            .name("Live update")
            .live(LiveRegion::Polite),
        // A button shows `selected` to screen readers only, so the choice is written out.
        text(move || lock.lock.get().words().to_owned())
            .name("Lock screen")
            .live(LiveRegion::Polite),
        text(move || if auto.auto.get() { "on" } else { "off" }.to_owned())
            .name("Auto advance")
            .live(LiveRegion::Polite),
        text(move || access.get())
            .name("Access")
            .live(LiveRegion::Polite),
        text(move || settings.get())
            .name("Promotion page")
            .live(LiveRegion::Polite),
    ))
    .gap(SPACE.s)
}

/// Receives the step thread's events and switches it off when there is nothing left to step. Both
/// belong to the page's scope and end with it.
fn watch_auto(live_card: &LiveCard) {
    #[cfg(test)]
    stepper::seam::card_built();
    let stepper = live_card.clone();
    let steps = ui_channel(move |event| stepper.on_event(event));
    *live_card.steps.borrow_mut() = Some(steps);
    let watcher = live_card.clone();
    effect(move || {
        if watcher.auto.get() && watcher.is_over() {
            watcher.stop_auto();
        }
    });
}

fn start_button(label: &'static str, live_card: LiveCard, sample: Sample) -> impl View {
    button(label).on_tap(move || live_card.ask_to_start(sample))
}

fn start_row(live_card: LiveCard) -> impl View {
    row((
        start_button("Start", live_card.clone(), Sample::Progress),
        start_button("Start journey", live_card.clone(), Sample::Journey),
        start_button("Start countdown", live_card, Sample::Countdown),
    ))
    .wrap()
    .gap(SPACE.s)
}

fn step_row(live_card: LiveCard) -> impl View {
    let (advance, auto, on) = (live_card.clone(), live_card.clone(), live_card);
    row((
        button("Advance")
            .variant(ButtonVariant::Tonal)
            .on_tap(move || advance.advance_by(STEP)),
        button("Advance every second")
            .variant(ButtonVariant::Tonal)
            .selected(move || on.auto.get())
            .on_tap(move || auto.toggle_auto()),
    ))
    .wrap()
    .gap(SPACE.s)
}

fn lock_row(live_card: LiveCard) -> impl View {
    row((
        lock_button("Lock: hidden", live_card.clone(), LockChoice::Hidden),
        lock_button(
            "Lock: public title",
            live_card.clone(),
            LockChoice::PublicTitle,
        ),
        lock_button("Lock: shown", live_card, LockChoice::Shown),
    ))
    .wrap()
    .gap(SPACE.s)
}

fn lock_button(label: &'static str, live_card: LiveCard, choice: LockChoice) -> impl View {
    let chosen = live_card.clone();
    button(label)
        .variant(ButtonVariant::Tonal)
        .selected(move || chosen.lock.get() == choice)
        .on_tap(move || live_card.lock.set(choice))
}

fn end_row(live_card: LiveCard) -> impl View {
    row((
        button("End")
            .variant(ButtonVariant::Tonal)
            .on_tap(move || live_card.end()),
        // The handle stays in the slot, so the state line reads `ended` from the plugin.
        button("End all")
            .variant(ButtonVariant::Tonal)
            .on_tap(live::end_all),
    ))
    .wrap()
    .gap(SPACE.s)
}

/// Both buttons write the same line, but each has its own pending call.
fn access_row(line: Signal<String>) -> impl View {
    let (check, request) = (Pending::default(), Pending::default());
    row((
        button("Check access")
            .variant(ButtonVariant::Tonal)
            .on_tap(move || {
                ask(&check, line, live::access, access_text);
            }),
        button("Allow notifications")
            .variant(ButtonVariant::Tonal)
            .on_tap(move || {
                ask(&request, line, live::request_notifications, access_text);
            }),
    ))
    .wrap()
    .gap(SPACE.s)
}

fn settings_row(line: Signal<String>) -> impl View {
    let pending = Pending::default();
    row((button("Promotion settings")
        .variant(ButtonVariant::Tonal)
        .on_tap(move || {
            ask(&pending, line, live::open_promotion_settings, opened_text);
        }),))
    .wrap()
    .gap(SPACE.s)
}
