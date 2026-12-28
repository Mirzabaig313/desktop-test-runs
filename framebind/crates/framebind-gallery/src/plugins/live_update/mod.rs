//! The live update card of the Plugins page: the Live Updates plugin
//! (`framebind-plugin-live-update`, channel `framebind.live_update`) driven from buttons, so that
//! a person can try one on a phone.
//!
//! The text of every live update here is a fixed string of this file (a number only in the chip),
//! so nothing a user typed leaves the app. Android's lock screen shows nothing unless the lock
//! picker says otherwise (`LockScreen::Hidden` is the default); a platform that cannot hide a live
//! update there shows its title and progress. The card makes no plugin call until a button is
//! tapped, and it asks for no frame at rest.
//!
//! A Start button asks for the notification permission first and starts in the reply, so a phone
//! that refuses starts nothing. "Advance every second" steps the bar from a thread of its own
//! (`stepper`) that sends the UI thread a step each second through a `UiSender`, so it goes on
//! while the app is in the background, where no frame is drawn and a frame ticker never wakes.
//! The card asks for no frame between steps. It stops at the end of the bar, on End and End all,
//! when the live update is removed or refused, when the thread ends by a panic in the host's wake
//! hook, and when the page is popped.
//!
//! The live update belongs to the page: the handle sits in the closures of the card's buttons, so
//! popping the page drops it, and a dropped handle ends its live update.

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

/// The end of the progress bar and of the journey's bar.
const BAR_END: u32 = 100;
/// How far Advance moves the bar.
const STEP: u32 = 10;
/// How far "Advance every second" moves the bar each second: 1%, so the bar takes 100 s to
/// fill and its movement shows in the chip, the island and the shade.
const AUTO_STEP: u32 = 1;
/// The journey's four equal segments, and the two points between them.
const SEGMENT_LENGTH: u32 = BAR_END / 4;
const JOURNEY_POINTS: [u32; 2] = [SEGMENT_LENGTH, 3 * SEGMENT_LENGTH];
const JOURNEY_COLORS: [Rgba; 4] = [
    Rgba(0x1E, 0x88, 0xE5, 0xFF),
    Rgba(0x43, 0xA0, 0x47, 0xFF),
    Rgba(0xFB, 0x8C, 0x00, 0xFF),
    Rgba(0x8E, 0x24, 0xAA, 0xFF),
];
/// The countdown's length: ten minutes, in ms.
const COUNTDOWN_MS: u32 = 600_000;
/// The public title of the lock picker's middle mode: the one text that reaches a locked screen
/// when the user hides sensitive content.
const PUBLIC_TITLE: &str = "Sample public title";

/// Which sample the card starts.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sample {
    Progress,
    Journey,
    Countdown,
}

/// What the lock picker chose, here and on the Notifications card.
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

    /// The mode in words, for the card's "Lock screen" line.
    fn words(self) -> &'static str {
        match self {
            LockChoice::Hidden => "hidden",
            LockChoice::PublicTitle => "public title",
            LockChoice::Shown => "shown",
        }
    }
}

/// The live update the card started, and how far its bar has come.
struct Running {
    handle: LiveUpdate,
    sample: Sample,
    value: Cell<u32>,
}

/// What the card's buttons share. The live update is in `slot`; the state line reads it again
/// when `epoch` changes, and says `idle` while the slot is empty.
#[derive(Clone)]
struct LiveCard {
    slot: Rc<RefCell<Option<Running>>>,
    epoch: Signal<u32>,
    idle: Signal<&'static str>,
    /// The mode of the next show.
    lock: Signal<LockChoice>,
    /// Whether "Advance every second" is on.
    auto: Signal<bool>,
    /// Where the step thread sends its steps, set once when the card is built: the receiver is
    /// the page's, and runs on the UI thread at the next delivery, frame or no frame.
    steps: Rc<RefCell<Option<UiSender<StepEvent>>>>,
    /// The step thread of "Advance every second": at most one, running while the switch is on.
    thread: Rc<RefCell<Option<StepThread>>>,
    /// Which switch-on the running thread belongs to: each event carries it, and an event of an
    /// earlier one that arrives late is dropped.
    run: Rc<Cell<u32>>,
    /// The pending notification request of a Start button: the next tap cancels it.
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

    /// The slot changed: the state line reads it again.
    fn changed(&self) {
        self.epoch.update(|n| *n += 1);
    }

    /// The state line: what the live update in the slot reports, or what the empty slot says.
    fn state_line(&self) -> String {
        self.epoch.get();
        match self.slot.borrow().as_ref() {
            Some(running) => state_text(running.handle.state()).to_owned(),
            None => self.idle.get().to_owned(),
        }
    }

    /// Ends the live update in the slot, if any, by dropping its handle.
    fn end(&self) {
        let old = self.slot.borrow_mut().take();
        if let Some(running) = old {
            running.handle.end();
            self.idle.set("ended");
            self.changed();
        }
    }

    /// A Start button: asks for the notification permission, and starts in the reply.
    fn ask_to_start(&self, sample: Sample) {
        cancel(&self.request);
        let card = self.clone();
        let handle = live::request_notifications(move |reply| card.start_after(sample, reply));
        *self.request.borrow_mut() = Some(handle);
    }

    /// The reply of the permission request: starts when notifications are allowed, and says
    /// why not otherwise.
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

    /// Ends the running live update, so the line shows why nothing started.
    fn refuse(&self, why: &'static str) {
        self.end();
        self.idle.set(why);
        self.changed();
    }

    /// Replaces the live update with a new one of `sample`.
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

    /// Moves the bar one step and sends the update. A countdown has no bar. An update the plugin
    /// refuses because the live update ended, was removed or was refused shows in the state line.
    fn advance(&self) {
        self.advance_by(STEP);
    }

    /// Moves the bar by `step`, held at its end, and sends the update; see [`Self::advance`].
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

    /// Whether there is nothing to step: no live update, a countdown, or a live update that
    /// ended, was removed or was refused. A tracked read.
    fn is_over(&self) -> bool {
        self.epoch.get();
        self.has_nothing_to_step()
    }

    /// The same question as `is_over`, as an untracked read.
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

    /// The tap on "Advance every second". With nothing to step the switch stays off and no
    /// thread starts.
    fn toggle_auto(&self) {
        if self.auto.get_untracked() {
            self.stop_auto();
        } else {
            self.start_auto();
        }
    }

    /// Starts the step thread of a new run. No thread runs now: the switch is on only while one
    /// does, and a switch on needs the switch off first, which ended it. The switch stays off
    /// when there is nothing to step and when the system starts no thread.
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

    /// Ends the step thread, if one runs.
    fn end_thread(&self) {
        let thread = self.thread.borrow_mut().take();
        drop(thread);
    }

    /// An event of the step thread reached the UI thread. A step advances the bar and stops at
    /// the end; the thread's end by a panic switches the card off. An event sent before the
    /// switch went off, or by an earlier run, is dropped.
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

    /// Whether `run` is the running thread's and the switch is on.
    fn is_current(&self, run: u32) -> bool {
        run == self.run.get() && self.auto.get_untracked()
    }
}

/// The content of `sample` with its bar at `value`.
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

/// A phone with no Kotlin half, or with its host gone, is unavailable. An error the Kotlin half
/// raised shows its code and not its message, which is the half's own text. Any other error shows
/// as its name, which holds no text.
fn error_text(error: &PluginError) -> String {
    match error {
        PluginError::Missing | PluginError::HostGone => "unavailable".to_owned(),
        PluginError::Plugin { code, .. } => format!("plugin error {code}"),
        other => format!("{other:?}"),
    }
}

/// One tap on a button that asks the plugin something: cancels the earlier call of that button,
/// asks, and puts the reply's text in `line`.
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

/// The card: the Start buttons, Advance and its timer, the lock picker, End and End all, then what
/// the phone allows, the permission and the promotion settings, each with a result line.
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
        // The picker's buttons show no choice on screen (`selected` reaches accessibility only).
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

/// Makes the receiver of "Advance every second" and an effect that switches it off as soon as
/// there is nothing left to step. Both belong to the page's scope, so popping the page ends
/// them, and with them the last holders of the card's step thread, which ends it.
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
            .on_tap(move || advance.advance()),
        button("Advance every second")
            .variant(ButtonVariant::Tonal)
            .selected(move || on.auto.get())
            .on_tap(move || auto.toggle_auto()),
    ))
    .wrap()
    .gap(SPACE.s)
}

/// The lock picker: the mode of the next start and the next steps.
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
        // The handle stays in the slot: its state line reads `ended` from the plugin.
        button("End all")
            .variant(ButtonVariant::Tonal)
            .on_tap(live::end_all),
    ))
    .wrap()
    .gap(SPACE.s)
}

/// Check access and Allow notifications share the Access line, and one pending call each.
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
