//! The Notifications card, driven through `TestApp` with `TestNative` as the platform half of
//! `framebind.notifications`: what each button sends, the parts that only some systems have, each
//! refusal in words, the last tap, and rest.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use accesskit::Role;
use framebind_core::plugin::{PermissionState, PluginError, Reader, TestNative};
use framebind_core::{Signal, View, signal};
use framebind_plugin_notifications::platform::{
    ABILITIES, ACCESS, CLEAR, OPEN_SETTINGS, REMOVE, REQUEST_ACCESS, SCHEDULE, SHOW, TAPPED,
};
use framebind_plugin_notifications::{ContentError, Field, NotificationError};
use framebind_test::{Finder, TestApp};
use framebind_widgets::{SPACE, column, show_when};

use super::{PluginCall, button_finder, line_text, plugin_calls, press_button};
use crate::plugins::notifications::{notifications_card, refusal_words};
use crate::plugins::{self};
use crate::tests::glass_pages::phone_in;
use crate::{Layout, tests::Phone};

const CHANNEL: &str = "framebind.notifications";

/// The reply of a system that can do all of it, and of one that can do nothing: the version, then
/// one flag for each ability.
const ALL_ABILITIES: [u8; 6] = [1; 6];
const NO_ABILITIES: [u8; 6] = [1, 0, 0, 0, 0, 0];

type Reply = Result<Vec<u8>, PluginError>;

/// What a show or a schedule carries.
#[derive(Debug, PartialEq)]
struct Sent {
    id: u32,
    after_ms: Option<u32>,
    title: String,
    text: Option<String>,
    place: u32,
    lock_screen: u8,
    public_title: Option<String>,
}

fn read_option(r: &mut Reader<'_>) -> Option<String> {
    r.option()
        .expect("a flag")
        .then(|| r.str().expect("a text").to_owned())
}

fn sent(call: &PluginCall) -> Sent {
    let mut r = Reader::new(&call.payload);
    assert_eq!(r.u8(), Ok(1), "the version");
    let id = r.u32().expect("an id");
    let after_ms = (call.method == SCHEDULE).then(|| r.u32().expect("a delay"));
    assert_eq!(r.str(), Ok("default"), "the channel");
    assert_eq!(read_option(&mut r), None, "the default channel has no name");
    assert_eq!(r.u8(), Ok(1), "normal importance");
    let title = r.str().expect("a title").to_owned();
    let text = read_option(&mut r);
    let place = r.u32().expect("a place");
    let lock_screen = r.u8().expect("a mode");
    let public_title = (lock_screen == 1).then(|| read_option(&mut r)).flatten();
    r.finish().expect("nothing after it");
    Sent {
        id,
        after_ms,
        title,
        text,
        place,
        lock_screen,
        public_title,
    }
}

/// The card alone over a system with `abilities` that takes every call.
fn card_app(abilities: [u8; 6]) -> (TestApp, Arc<TestNative>) {
    card_app_answering(abilities, |method| match method {
        SHOW | SCHEDULE => Ok(vec![0]),
        ACCESS | REQUEST_ACCESS => Ok(vec![PermissionState::Granted.to_wire()]),
        OPEN_SETTINGS => Ok(vec![1]),
        _ => Ok(Vec::new()),
    })
}

/// The card alone over a system with `abilities` whose other answers are `answer`'s, after the
/// question that the card asks as it is built.
fn card_app_answering(
    abilities: [u8; 6],
    answer: impl Fn(u32) -> Reply + Send + Sync + 'static,
) -> (TestApp, Arc<TestNative>) {
    let (mut app, native) = TestApp::with_native(
        || column((notifications_card(signal(None)),)).padding(SPACE.l),
        move |native| {
            native.answer(CHANNEL, move |method, _| match method {
                ABILITIES => Ok(abilities.to_vec()),
                other => answer(other),
            });
        },
    );
    app.settle();
    let asked: Vec<u32> = plugin_calls(&native).iter().map(|c| c.method).collect();
    assert_eq!(asked, [ABILITIES], "nothing else is sent before a tap");
    (app, native)
}

/// Presses `button` and lets every answer arrive.
fn press(app: &mut TestApp, button: &str) {
    press_button(app, button);
    app.deliver_plugins();
    app.settle();
}

/// Presses `button`, and gives the one call it sent.
fn pressed(app: &mut TestApp, native: &TestNative, button: &str) -> PluginCall {
    press(app, button);
    let mut calls = plugin_calls(native);
    assert_eq!(calls.len(), 1, "{button}: {calls:?}");
    let call = calls.remove(0);
    assert_eq!(call.channel, CHANNEL);
    assert!(call.sensitive);
    call
}

#[test]
fn show_and_replace_share_one_id() {
    let (mut app, native) = card_app(ALL_ABILITIES);
    assert_eq!(line_text(&mut app, "Notification"), "nothing sent");
    let show = pressed(&mut app, &native, "Show it");
    assert_eq!(show.method, SHOW);
    let first = sent(&show);
    assert_eq!(
        first,
        Sent {
            id: 0,
            after_ms: None,
            title: "Sample notification".to_owned(),
            text: Some("Fixed sample text from the gallery".to_owned()),
            place: 1,
            lock_screen: 0,
            public_title: None,
        }
    );
    assert_eq!(line_text(&mut app, "Notification"), "The system took it");
    let second = sent(&pressed(&mut app, &native, "Replace it"));
    assert_eq!(second.id, first.id, "the same place on screen");
    assert_ne!(second.title, first.title);
    assert_ne!(second.place, first.place, "a tap says which one it was");
}

#[test]
fn only_a_system_that_schedules_has_the_button() {
    let (mut app, native) = card_app(ALL_ABILITIES);
    let call = pressed(&mut app, &native, "In 10 seconds");
    assert_eq!(call.method, SCHEDULE);
    let scheduled = sent(&call);
    assert_eq!((scheduled.id, scheduled.after_ms), (1, Some(10_000)));
    assert_eq!(
        line_text(&mut app, "Notification"),
        "The system took it, for 10 seconds from now or later"
    );
    let (mut app, _native) = card_app(NO_ABILITIES);
    assert!(!app.shows(&button_finder("In 10 seconds")));
}

#[test]
fn remove_takes_one_and_clear_takes_all() {
    let (mut app, native) = card_app(NO_ABILITIES);
    let remove = pressed(&mut app, &native, "Remove it");
    assert_eq!((remove.method, &remove.payload[..]), (REMOVE, &[0; 4][..]));
    assert_eq!(
        line_text(&mut app, "Notification"),
        "The system took the removal"
    );
    let clear = pressed(&mut app, &native, "Clear all");
    assert_eq!((clear.method, clear.payload.len()), (CLEAR, 0));
    assert_eq!(
        line_text(&mut app, "Notification"),
        "The system took the clear"
    );
}

/// Chooses the segment `name`, as a screen reader does.
fn choose(app: &mut TestApp, name: &str) {
    app.accessibility_click(&Finder::label(name).and_role(Role::RadioButton));
    app.settle();
}

#[test]
fn each_lock_mode_is_sent_and_explained() {
    for (abilities, words) in [
        (
            ALL_ABILITIES,
            [
                "The next one: a secure locked screen shows none of its text; Android can show the app's name",
                "The next one: all of it, or only a public title if you hide sensitive content",
                "The next one: all of it, if your settings show notifications there",
            ],
        ),
        (
            NO_ABILITIES,
            [
                "This system cannot hide it from a locked screen, so it goes out with its title alone",
                "This system's own settings decide, and it goes out with its title and its text",
                "This system's own settings decide, and it goes out with its title and its text",
            ],
        ),
    ] {
        let (mut app, native) = card_app(abilities);
        let modes = [
            ("Hide", 0, None),
            ("Title", 1, Some("Sample public title")),
            ("All", 2, None),
        ];
        for ((name, mode, public_title), words) in modes.into_iter().zip(words) {
            // The first is chosen from the start, and a tap on it changes nothing.
            choose(&mut app, name);
            assert_eq!(line_text(&mut app, "Notification lock mode"), words);
            let show = sent(&pressed(&mut app, &native, "Show it"));
            assert_eq!(show.lock_screen, mode, "{name}");
            assert_eq!(show.public_title.as_deref(), public_title, "{name}");
        }
    }
}

#[test]
fn a_refused_notification_says_why() {
    let answer: Arc<Mutex<Reply>> = Arc::new(Mutex::new(Ok(vec![1])));
    let held = Arc::clone(&answer);
    let (mut app, _native) = card_app_answering(ALL_ABILITIES, move |_| {
        held.lock().unwrap_or_else(PoisonError::into_inner).clone()
    });
    for (reply, button, words) in [
        (
            Ok(vec![1]),
            "Show it",
            "Not shown: notifications are off, or nothing on this system takes them",
        ),
        (
            Ok(vec![2]),
            "Show it",
            "Not shown: this kind of notification is turned off",
        ),
        (Ok(vec![3]), "In 10 seconds", "This system cannot do that"),
        (
            Err(PluginError::Busy),
            "Show it",
            "Too many calls wait. Try again in a moment",
        ),
        (
            Err(PluginError::Plugin {
                code: 1,
                message: "words of the half".to_owned(),
            }),
            "Remove it",
            "The system did not do it",
        ),
    ] {
        *answer.lock().unwrap_or_else(PoisonError::into_inner) = reply;
        press(&mut app, button);
        assert_eq!(line_text(&mut app, "Notification"), words);
    }
    // The two that no answer of a half brings here.
    assert_eq!(
        refusal_words(&NotificationError::Dropped),
        "Not sent: a newer call took its place"
    );
    assert_eq!(
        refusal_words(&NotificationError::Content(ContentError::Empty(
            Field::Title
        ))),
        "The system did not do it"
    );
}

#[test]
fn without_a_half_the_card_says_so() {
    let mut app = TestApp::new(|| column((notifications_card(signal(None)),)).padding(SPACE.l));
    app.settle();
    press(&mut app, "Show it");
    assert_eq!(
        line_text(&mut app, "Notification"),
        "This build has no notifications on this system"
    );
    assert_eq!(
        line_text(&mut app, "Tells which one was tapped"),
        "Tells which one was tapped: not known"
    );
    assert!(!app.shows(&button_finder("In 10 seconds")));
    assert!(!app.shows(&button_finder("Ask to notify")));
    app.assert_at_rest();
}

#[test]
fn the_permission_line_shows_each_state() {
    let state = Arc::new(Mutex::new(PermissionState::Granted));
    let held = Arc::clone(&state);
    let (mut app, native) = card_app_answering(ALL_ABILITIES, move |method| {
        let state = *held.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(match method {
            OPEN_SETTINGS => vec![0],
            _ => vec![state.to_wire()],
        })
    });
    let settings = button_finder("Open settings");
    assert_eq!(
        line_text(&mut app, "Permission to notify"),
        "Permission: not read"
    );
    for (now, words) in [
        (PermissionState::Granted, "Permission: granted"),
        (PermissionState::Denied, "Permission: not given"),
        (
            PermissionState::NotDeclared,
            "Permission: not declared by this build",
        ),
        (
            PermissionState::Blocked,
            "Permission: blocked in the system's settings",
        ),
    ] {
        *state.lock().unwrap_or_else(PoisonError::into_inner) = now;
        let check = pressed(&mut app, &native, "Check permission");
        assert_eq!(check.method, ACCESS, "a check does not ask");
        assert_eq!(line_text(&mut app, "Permission to notify"), words);
        assert_eq!(app.shows(&settings), now == PermissionState::Blocked);
    }
    let open = pressed(&mut app, &native, "Open settings");
    assert_eq!(open.method, OPEN_SETTINGS);
    assert_eq!(
        line_text(&mut app, "Notification settings page"),
        "This system has no page for it"
    );
    let ask = pressed(&mut app, &native, "Ask to notify");
    assert_eq!(ask.method, REQUEST_ACCESS);
    // A system with no dialog has no button that asks.
    let (mut app, _native) = card_app(NO_ABILITIES);
    assert!(!app.shows(&button_finder("Ask to notify")));
}

#[test]
fn each_ability_has_its_line() {
    let names = [
        "Hides one from a locked screen",
        "Shows a scheduled one while the app is closed",
        "Tells which one was tapped",
        "Says when notifications are off",
        "Asks for a permission",
    ];
    for (one, _) in names.iter().enumerate() {
        let mut abilities = NO_ABILITIES;
        abilities[one + 1] = 1;
        let (mut app, _native) = card_app(abilities);
        for (i, name) in names.iter().enumerate() {
            let answer = if i == one { "yes" } else { "no" };
            assert_eq!(line_text(&mut app, name), format!("{name}: {answer}"));
        }
    }
}

#[test]
fn the_card_rests() {
    let (mut app, _native) = card_app(ALL_ABILITIES);
    app.assert_steady();
    press(&mut app, "Show it");
    app.assert_at_rest();
}

/// Tall enough that the whole Plugins page is in the accessibility tree.
const TALL_H: u32 = 30_000;

/// The Plugins page pushed in `layout`, whole.
pub(super) fn plugins_page(layout: Layout) -> Phone {
    let mut p = phone_in(layout, TALL_H);
    push_plugins(&mut p);
    p
}

fn push_plugins(p: &mut Phone) {
    p.settle();
    let g = p.g;
    p.app.update(move || g.nav.push(move || plugins::screen(g)));
    p.settle();
}

#[test]
fn a_tap_before_the_page_opens_is_shown() {
    for layout in [Layout::Soft, Layout::Glass] {
        let mut p = phone_in(layout, TALL_H);
        TestNative::install(&mut p.app);
        p.settle();
        let bridge = p.app.plugin_bridge();
        // The version, then notification 0 and place 2.
        assert!(bridge.event(CHANNEL, TAPPED, vec![1, 0, 0, 0, 0, 2, 0, 0, 0]));
        push_plugins(&mut p);
        let tapped = "Last tap: notification 0, place 2";
        assert_eq!(super::line(&mut p, "Last tap"), tapped, "{layout:?}");
        // An id past the last one is no tap.
        assert!(bridge.event(CHANNEL, TAPPED, vec![1, 24, 0, 0, 0, 3, 0, 0, 0]));
        p.settle();
        assert_eq!(super::line(&mut p, "Last tap"), tapped, "{layout:?}");
    }
}

/// Every control of the three cards is on the page once, by name, in both layouts.
#[test]
fn both_layouts_have_the_new_cards() {
    for layout in [Layout::Soft, Layout::Glass] {
        let mut p = plugins_page(layout);
        let u = super::checked(&mut p, "Plugins");
        for heading in ["Notifications", "Secure store", "App settings"] {
            super::one(&u, Role::Heading, heading);
        }
        for name in [
            "Show it",
            "Replace it",
            "Remove it",
            "Clear all",
            "Check permission",
            "Store the value",
            "Read it back",
            "Delete it",
            "Clear the store",
            "Unlock the store",
            "Who can read it?",
        ] {
            super::one(&u, Role::Button, name);
        }
        for name in ["Hide", "App", "System"] {
            assert_eq!(super::is_chosen(&u, name), Some(true), "{layout:?}: {name}");
        }
    }
}

/// The card over a half whose answers the test gives, shown while the signal is true.
fn held_card() -> (TestApp, Signal<bool>, Arc<TestNative>) {
    let made = Rc::new(Cell::new(None));
    let out = Rc::clone(&made);
    let (app, native) = TestApp::with_native(
        move || {
            move |cx: &mut framebind_core::BuildCx| {
                let shown = signal(true);
                out.set(Some(shown));
                show_when(move || shown.get(), || notifications_card(signal(None))).build(cx)
            }
        },
        |_| {},
    );
    let shown = made.take().expect("the root's build ran");
    (app, shown, native)
}

fn held_call(app: &mut TestApp, native: &TestNative, button: &str, method: u32) -> u64 {
    press_button(app, button);
    let calls = plugin_calls(native);
    let call = calls.iter().find(|call| call.method == method);
    call.unwrap_or_else(|| panic!("{button}: {calls:?}")).id
}

fn answer(app: &mut TestApp, call: u64, reply: Vec<u8>) {
    app.app().plugin_bridge().reply(call, Ok(reply));
    app.deliver_plugins();
    app.settle();
}

#[test]
fn a_late_answer_does_not_speak_for_a_newer_call() {
    let (mut app, _shown, native) = held_card();
    let show = held_call(&mut app, &native, "Show it", SHOW);
    let clear = held_call(&mut app, &native, "Clear all", CLEAR);
    answer(&mut app, clear, Vec::new());
    let cleared = "The system took the clear";
    assert_eq!(line_text(&mut app, "Notification"), cleared);
    answer(&mut app, show, vec![0]);
    assert_eq!(line_text(&mut app, "Notification"), cleared);
}

#[test]
fn an_answer_after_the_page_closed_does_nothing() {
    let (mut app, shown, native) = held_card();
    let show = held_call(&mut app, &native, "Show it", SHOW);
    app.update(|| shown.set(false));
    app.settle();
    answer(&mut app, show, vec![0]);
    app.assert_at_rest();
    app.update(|| shown.set(true));
    app.settle();
    assert_eq!(line_text(&mut app, "Notification"), "nothing sent");
}

#[test]
fn a_permission_check_forgets_the_settings_line() {
    let (mut app, _native) = card_app_answering(ALL_ABILITIES, |method| {
        Ok(match method {
            OPEN_SETTINGS => vec![1],
            _ => vec![PermissionState::Blocked.to_wire()],
        })
    });
    press(&mut app, "Check permission");
    let page = "Notification settings page";
    press(&mut app, "Open settings");
    assert_eq!(line_text(&mut app, page), "Settings opened");
    press(&mut app, "Check permission");
    assert_eq!(line_text(&mut app, page), "Settings not opened");
}

#[test]
fn large_text_is_not_cut_in_either_theme() {
    let (mut app, _native) = card_app(ALL_ABILITIES);
    super::assert_large_text_is_whole(&mut app, &button_finder("Show it"));
}
