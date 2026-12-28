//! The Notifications card: the notifications plugin (`framebind-plugin-notifications`, channel
//! `framebind.notifications`) driven from buttons.
//!
//! Every text it posts is a fixed string of this file. The card asks what the system can do when it
//! is built, and shows it line by line; the button that schedules and the one that asks for the
//! permission are there only where the system does either. Everything else waits for a tap on a
//! button.
//!
//! The taps are heard by the gallery's root, not by the card: a tap can start the app, and the card
//! is built when its page opens. A tap is two numbers that any program of the user can make up on
//! Linux and Windows, so the gallery shows them and does nothing else with them.

use std::rc::Rc;

use framebind_core::plugin::PermissionState;
use framebind_core::{LiveRegion, Signal, View, memo, signal};
use framebind_plugin_notifications::{
    self as notices, Abilities, Notification, NotificationError, NotificationId, Place, Tap,
};
use framebind_widgets::{
    ButtonVariant, SPACE, button, caption, card, column, row, segment, segmented, text,
};

use super::live_update::LockChoice;
use super::platform::rebuilt;
use super::{Pending, restart};
use crate::card_header;

/// The notification that Show and Replace share, and the one that is scheduled.
const SHOWN: NotificationId = NotificationId::new(0);
const SCHEDULED: NotificationId = NotificationId::new(1);

/// Where a tap on each leads: a number of its own, so the last tap says which one it was.
const FROM_SHOW: Place = Place::new(1);
const FROM_REPLACE: Place = Place::new(2);
const FROM_SCHEDULE: Place = Place::new(3);

/// How long after the tap the scheduled one is due.
const SCHEDULE_AFTER_MS: u32 = 10_000;

const TEXT: &str = "Fixed sample text from the gallery";

/// The lock-screen modes in the order of the control, which starts on the first.
const LOCK_MODES: [(LockChoice, &str); 3] = [
    (LockChoice::Hidden, "Hide"),
    (LockChoice::PublicTitle, "Title"),
    (LockChoice::Shown, "All"),
];

/// The line of the settings page before it was opened, and again after each permission check.
const NOT_OPENED: &str = "Settings not opened";

/// What the card knows of the permission: nothing before the first answer, then the last one.
type Access = Option<Result<PermissionState, NotificationError>>;

/// What the card's parts share.
#[derive(Clone, Copy)]
struct Notices {
    /// What the newest call came to.
    outcome: Signal<&'static str>,
    /// How many calls were made: the number of the newest.
    calls: Signal<u32>,
    /// `None` until the system answered, and where no half does.
    abilities: Signal<Option<Abilities>>,
    access: Signal<Access>,
    lock: Signal<LockChoice>,
}

impl Notices {
    /// The state of a new card, which asks for the abilities.
    fn new() -> Notices {
        let abilities = signal(None);
        notices::abilities(move |answer| abilities.set(answer.ok()));
        Notices {
            outcome: signal("nothing sent"),
            calls: signal(0),
            abilities,
            access: signal(None),
            lock: signal(LockChoice::Hidden),
        }
    }

    /// Whether the system has the ability that `read` gives, tracked; false while it is not known.
    fn can(self, read: fn(&Abilities) -> bool) -> bool {
        self.abilities.with(|a| a.as_ref().is_some_and(read))
    }

    /// A notification with the card's text, for `place`, in the lock-screen mode chosen.
    fn sample(self, title: &'static str, place: Place) -> Notification {
        Notification::fixed(title)
            .text(TEXT)
            .place(place)
            .lock_screen(self.lock.get_untracked().lock_screen())
    }

    /// Says that a call is on its way, and gives the callback that says what it came to: `done`, or
    /// why not. A show is answered over a second after its post, so its answer can come behind the
    /// one of a newer call, and then says nothing.
    fn waiting_for(
        self,
        done: &'static str,
    ) -> impl FnOnce(Result<(), NotificationError>) + 'static {
        self.outcome.set(super::WAITING);
        let number = self.calls.get_untracked().wrapping_add(1);
        self.calls.set(number);
        move |result| {
            if self.calls.get_untracked() != number {
                return;
            }
            self.outcome.set(match result {
                Ok(()) => done,
                Err(error) => refusal_words(&error),
            });
        }
    }

    fn show(self, title: &'static str, place: Place) {
        let told = self.waiting_for("The system took it");
        notices::show(SHOWN, self.sample(title, place), told);
    }

    fn schedule(self) {
        let told = self.waiting_for("The system took it, for 10 seconds from now or later");
        let sample = self.sample("Scheduled sample", FROM_SCHEDULE);
        notices::schedule(SCHEDULED, SCHEDULE_AFTER_MS, sample, told);
    }
}

/// The card. `last_tap` is what the gallery's root heard.
pub(crate) fn notifications_card(last_tap: Signal<Option<Tap>>) -> impl View {
    let card_state = Notices::new();
    card((
        card_header("Notifications", "fixed words"),
        send_row(card_state),
        text(move || card_state.outcome.get().to_owned())
            .name("Notification")
            .live(LiveRegion::Polite),
        text(move || tap_line(last_tap.get()))
            .name("Last tap")
            .live(LiveRegion::Polite),
        lock_part(card_state),
        permission_part(card_state),
        abilities_part(card_state),
    ))
    .gap(SPACE.s)
}

/// The buttons that post and take away. The one that only some systems have is the last, so its place
/// is not seen where it is empty.
fn send_row(state: Notices) -> impl View {
    row((
        button("Show it").on_tap(move || state.show("Sample notification", FROM_SHOW)),
        button("Replace it")
            .variant(ButtonVariant::Tonal)
            .on_tap(move || state.show("Sample notification, replaced", FROM_REPLACE)),
        button("Remove it")
            .variant(ButtonVariant::Tonal)
            .on_tap(move || {
                notices::remove(SHOWN, state.waiting_for("The system took the removal"));
            }),
        button("Clear all")
            .variant(ButtonVariant::Tonal)
            .on_tap(move || notices::clear(state.waiting_for("The system took the clear"))),
        rebuilt(move || {
            state
                .can(|a| a.schedules_while_closed)
                .then(|| -> Box<dyn View> { Box::new(schedule_button(state)) })
        }),
    ))
    .wrap()
    .gap(SPACE.s)
}

fn schedule_button(state: Notices) -> impl View {
    button("In 10 seconds")
        .variant(ButtonVariant::Tonal)
        .on_tap(move || state.schedule())
}

/// The lock-screen mode of the next notification, and what the mode does on this system.
fn lock_part(state: Notices) -> impl View {
    column((
        caption("On a locked screen"),
        segmented(LOCK_MODES.map(|(_, name)| segment(name)))
            .selected(move || {
                let now = state.lock.get();
                LOCK_MODES.iter().position(|(m, _)| *m == now).unwrap_or(0)
            })
            .on_change(move |index| {
                if let Some((mode, _)) = LOCK_MODES.get(index) {
                    state.lock.set(*mode);
                }
            })
            .label("Notification on a locked screen"),
        text(move || {
            let hides = state
                .abilities
                .with(|a| a.as_ref().map(|a| a.hides_on_lock_screen));
            lock_words(state.lock.get(), hides).to_owned()
        })
        .name("Notification lock mode")
        .live(LiveRegion::Polite),
    ))
    .gap(SPACE.s)
}

/// The permission: its state, read on a tap, the button that asks where the system has a dialog,
/// and the one that opens the system's settings while only those can change it.
fn permission_part(state: Notices) -> impl View {
    let pending = Pending::default();
    let (ask, open) = (Rc::clone(&pending), Rc::clone(&pending));
    let settings = signal(NOT_OPENED);
    let is_blocked = memo(move || {
        state
            .access
            .with(|a| matches!(a, Some(Ok(PermissionState::Blocked))))
    });
    column((
        text(move || format!("Permission: {}", state.access.with(access_words)))
            .name("Permission to notify")
            .live(LiveRegion::Polite),
        row((
            button("Check permission")
                .variant(ButtonVariant::Tonal)
                .on_tap(move || {
                    settings.set(NOT_OPENED);
                    restart(&pending, || {
                        notices::access(move |answer| state.access.set(Some(answer)))
                    });
                }),
            rebuilt(move || {
                let ask = Rc::clone(&ask);
                state
                    .can(|a| a.asks_permission)
                    .then(|| -> Box<dyn View> { Box::new(ask_button(state, ask)) })
            }),
            rebuilt(move || {
                let open = Rc::clone(&open);
                is_blocked
                    .get()
                    .then(|| -> Box<dyn View> { Box::new(settings_part(settings, open)) })
            }),
        ))
        .wrap()
        .gap(SPACE.s),
    ))
    .gap(SPACE.s)
}

fn ask_button(state: Notices, pending: Pending) -> impl View {
    button("Ask to notify").on_tap(move || {
        restart(&pending, || {
            notices::request_access(move |answer| state.access.set(Some(answer)))
        });
    })
}

/// Opens the system's settings, and says so where there is no such page.
fn settings_part(line: Signal<&'static str>, pending: Pending) -> impl View {
    column((
        button("Open settings").on_tap(move || {
            restart(&pending, || {
                notices::open_settings(move |answer| {
                    line.set(match answer {
                        Ok(true) => "Settings opened",
                        Ok(false) => "This system has no page for it",
                        Err(error) => refusal_words(&error),
                    });
                })
            });
        }),
        text(move || line.get().to_owned())
            .name("Notification settings page")
            .live(LiveRegion::Polite),
    ))
    .gap(SPACE.s)
}

/// What the system can do, one line each.
fn abilities_part(state: Notices) -> impl View {
    let line = move |name: &'static str, read: fn(&Abilities) -> bool| {
        text(move || {
            let answer = state.abilities.with(|a| match a.as_ref().map(read) {
                Some(true) => "yes",
                Some(false) => "no",
                None => "not known",
            });
            format!("{name}: {answer}")
        })
        .name(name)
    };
    column((
        caption("This system"),
        line("Hides one from a locked screen", |a| a.hides_on_lock_screen),
        line("Shows a scheduled one while the app is closed", |a| {
            a.schedules_while_closed
        }),
        line("Tells which one was tapped", |a| a.tells_place_of_tap),
        line("Says when notifications are off", |a| a.reports_when_off),
        line("Asks for a permission", |a| a.asks_permission),
    ))
    .gap(SPACE.xs)
}

fn tap_line(tap: Option<Tap>) -> String {
    match tap {
        Some(tap) => format!(
            "Last tap: notification {}, place {}",
            tap.id.number(),
            tap.place.number()
        ),
        None => "Last tap: none in this run".to_owned(),
    }
}

/// What `mode` does with the next notification where the system can hide a notification from a locked screen (`hides`), where
/// it cannot, and while that is not known.
fn lock_words(mode: LockChoice, hides: Option<bool>) -> &'static str {
    match (hides, mode) {
        (None, _) => "What a locked screen shows here is not known",
        (Some(true), LockChoice::Hidden) => {
            "The next one: a secure locked screen shows none of its text; Android can show the app's name"
        }
        (Some(true), LockChoice::PublicTitle) => {
            "The next one: all of it, or only a public title if you hide sensitive content"
        }
        (Some(true), LockChoice::Shown) => {
            "The next one: all of it, if your settings show notifications there"
        }
        (Some(false), LockChoice::Hidden) => {
            "This system cannot hide it from a locked screen, so it goes out with its title alone"
        }
        (Some(false), LockChoice::PublicTitle | LockChoice::Shown) => {
            "This system's own settings decide, and it goes out with its title and its text"
        }
    }
}

fn access_words(access: &Access) -> &'static str {
    match access {
        None => "not read",
        Some(Ok(PermissionState::Granted)) => "granted",
        Some(Ok(PermissionState::Denied)) => "not given",
        Some(Ok(PermissionState::Blocked)) => "blocked in the system's settings",
        Some(Ok(PermissionState::NotDeclared)) => "not declared by this build",
        // `PermissionState` may grow.
        Some(Ok(_)) => "not known",
        Some(Err(error)) => refusal_words(error),
    }
}

/// Why a call did nothing, in plain words. No message of the system's is shown.
pub(crate) fn refusal_words(error: &NotificationError) -> &'static str {
    match error {
        NotificationError::NotificationsOff => {
            "Not shown: notifications are off, or nothing on this system takes them"
        }
        NotificationError::ChannelOff => "Not shown: this kind of notification is turned off",
        NotificationError::NotOnThisSystem => "This system cannot do that",
        NotificationError::Unavailable => "This build has no notifications on this system",
        NotificationError::Busy => "Too many calls wait. Try again in a moment",
        NotificationError::Dropped => "Not sent: a newer call took its place",
        // The card's own words and numbers keep the plugin's rules, so what is left is a half that
        // failed, or an error the plugin gains later.
        _ => "The system did not do it",
    }
}
