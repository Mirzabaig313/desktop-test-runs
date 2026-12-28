//! The live update card of the Plugins page, driven through `TestApp` with `TestNative` as the
//! Kotlin half of `framebind.live_update`: each control sends its call, each answer shows its
//! text, and nothing runs at rest. The page tests at the end open the whole Plugins page.

use std::sync::Arc;
use std::time::Duration;

use accesskit::Role;
use framebind_core::plugin::{Outgoing, PluginError, Reader, TestNative, Writer};
use framebind_plugin_live_update::{LiveContent, LiveUpdate, MAX_LIVE_UPDATES, start};
use framebind_test::TestApp;
use framebind_widgets::{SPACE, column, default_theme};

use super::super::{SCALE, quads, tonal};
use super::{
    PLUGINS, PluginCall, button_finder, line_finder, line_text, one, plugin_calls, press_button,
    scroll_through,
};
use crate::plugins::live_update::live_update_card;
use crate::plugins::live_update::stepper::seam::{driver, requested_period, try_driver};

const CHANNEL: &str = "framebind.live_update";
const ACCESS: u32 = 1;
const REQUEST_NOTIFICATIONS: u32 = 2;
const OPEN_PROMOTION_SETTINGS: u32 = 3;
const SHOW: u32 = 5;
const END: u32 = 6;
const END_ALL: u32 = 7;

/// Every control of the card, in its order.
const BUTTONS: [&str; 13] = [
    "Start",
    "Start journey",
    "Start countdown",
    "Advance",
    "Advance every second",
    "Lock: hidden",
    "Lock: public title",
    "Lock: shown",
    "End",
    "End all",
    "Check access",
    "Allow notifications",
    "Promotion settings",
];

/// Every result line of the card.
const LINES: [&str; 5] = [
    "Live update",
    "Lock screen",
    "Auto advance",
    "Access",
    "Promotion page",
];

/// What a show carries, as the Kotlin half reads it.
#[derive(Debug, PartialEq)]
struct Show {
    id: u32,
    title: String,
    text: Option<String>,
    chip: Option<String>,
    progress: Progress,
    countdown_ms: Option<u32>,
    lock_screen: u8,
    public_title: Option<String>,
}

#[derive(Debug, PartialEq)]
enum Progress {
    None,
    Determinate {
        value: u32,
        max: u32,
    },
    Journey {
        value: u32,
        segments: Vec<u32>,
        points: Vec<u32>,
    },
}

/// The card alone, on the Poco's width, with `TestNative` answering as `set_answers` says.
fn card_app(set_answers: impl FnOnce(&TestNative)) -> (TestApp, Arc<TestNative>) {
    TestApp::with_native(
        || column((live_update_card(),)).padding(SPACE.l),
        set_answers,
    )
}

/// A card with no answers: a test replies to each call by hand.
fn held_app() -> (TestApp, Arc<TestNative>) {
    card_app(|_| {})
}

/// The phone allows everything: shows are shown and requested, the page opens.
fn allow_all(native: &TestNative) {
    native.answer(CHANNEL, |method, _| match method {
        ACCESS | REQUEST_NOTIFICATIONS => Ok(access_reply(true, 0, 36)),
        OPEN_PROMOTION_SETTINGS => Ok(vec![1]),
        SHOW => Ok(vec![0, 1]),
        _ => Ok(Vec::new()),
    });
}

fn access_reply(notifications: bool, promotion: u8, platform_level: u32) -> Vec<u8> {
    let mut w = Writer::new();
    w.bool(notifications).u8(promotion).u32(platform_level);
    w.finish()
}

/// The one call of `method` among `received`.
fn only(received: Vec<PluginCall>, method: u32) -> PluginCall {
    let mut of_method: Vec<_> = received
        .into_iter()
        .filter(|c| c.method == method)
        .collect();
    assert_eq!(
        of_method.len(),
        1,
        "one call of method {method}: {of_method:?}"
    );
    of_method.remove(0)
}

fn decode_show(payload: &[u8]) -> Show {
    let mut r = Reader::new(payload);
    let id = r.u32().expect("id");
    let title = r.str().expect("title").to_owned();
    let text = r
        .option()
        .expect("text flag")
        .then(|| r.str().expect("text").to_owned());
    let chip = r
        .option()
        .expect("chip flag")
        .then(|| r.str().expect("chip").to_owned());
    let progress = match r.u8().expect("progress kind") {
        0 => Progress::None,
        2 => Progress::Determinate {
            value: r.u32().expect("value"),
            max: r.u32().expect("max"),
        },
        3 => {
            let value = r.u32().expect("value");
            let segments = (0..r.list_len(8).expect("segments"))
                .map(|_| {
                    let length = r.u32().expect("length");
                    r.u32().expect("color");
                    length
                })
                .collect();
            let points = (0..r.list_len(8).expect("points"))
                .map(|_| {
                    let position = r.u32().expect("position");
                    r.u32().expect("color");
                    position
                })
                .collect();
            Progress::Journey {
                value,
                segments,
                points,
            }
        }
        other => panic!("progress kind {other}"),
    };
    let countdown_ms = r
        .option()
        .expect("countdown flag")
        .then(|| r.u32().expect("ms"));
    let lock_screen = r.u8().expect("lock screen");
    let public_title = if lock_screen == 1 {
        r.option()
            .expect("public title flag")
            .then(|| r.str().expect("public title").to_owned())
    } else {
        None
    };
    r.u32().expect("stale after");
    r.finish().expect("nothing left over");
    Show {
        id,
        title,
        text,
        chip,
        progress,
        countdown_ms,
        lock_screen,
        public_title,
    }
}

/// The newest show among `received`.
fn last_show(received: Vec<PluginCall>) -> Show {
    let call = received
        .into_iter()
        .rfind(|c| c.method == SHOW)
        .expect("a show was sent");
    decode_show(&call.payload)
}

fn the_show(received: Vec<PluginCall>) -> (PluginCall, Show) {
    let call = only(received, SHOW);
    let show = decode_show(&call.payload);
    (call, show)
}

/// How many shows `received` holds.
fn shows_in(received: Vec<PluginCall>) -> usize {
    received.iter().filter(|c| c.method == SHOW).count()
}

/// The native side answers the call `id` by hand, and the app delivers the answer.
fn reply(app: &mut TestApp, id: u64, result: Result<Vec<u8>, PluginError>) {
    app.app().plugin_bridge().reply(id, result);
    app.settle();
}

/// Presses a Start button of a card with no answers, grants the notification request that
/// follows, and returns the show that the grant sends.
fn start_held(app: &mut TestApp, native: &TestNative, name: &str) -> (PluginCall, Show) {
    press_button(app, name);
    let request = only(plugin_calls(native), REQUEST_NOTIFICATIONS);
    reply(app, request.id, Ok(access_reply(true, 0, 36)));
    the_show(plugin_calls(native))
}

/// Lets the step thread send `seconds` steps, as that many seconds would, and the app deliver
/// each one. The fake clock does not move: the thread keeps its own time.
fn step_seconds(app: &mut TestApp, seconds: u32) {
    let thread = driver();
    for _ in 0..seconds {
        thread.step();
        app.settle();
    }
}

/// Delivers what the other threads sent, as the host does in the background: no frame is drawn
/// there, so this never calls `frame`.
fn deliver_without_frames(app: &mut TestApp) {
    for _ in 0..4 {
        if !app.app_mut().deliver_plugin() {
            return;
        }
    }
}

#[test]
fn start_sends_a_show_with_fixed_text() {
    let (mut app, native) = held_app();
    app.tap(&button_finder("Start"));
    app.settle();
    let request = only(plugin_calls(&native), REQUEST_NOTIFICATIONS);
    reply(&mut app, request.id, Ok(access_reply(true, 0, 36)));
    let (call, show) = the_show(plugin_calls(&native));
    assert!(call.sensitive, "a show is sent as a sensitive payload");
    assert_eq!(
        show,
        Show {
            id: show.id,
            title: "Sample progress".to_owned(),
            text: Some("Fixed sample text from the gallery".to_owned()),
            chip: Some("0%".to_owned()),
            progress: Progress::Determinate { value: 0, max: 100 },
            countdown_ms: None,
            lock_screen: 0,
            public_title: None,
        }
    );
    assert_eq!(line_text(&mut app, "Live update"), "starting");
}

#[test]
fn start_asks_for_the_permission_first() {
    let (mut app, native) = held_app();
    press_button(&mut app, "Start");
    let received = plugin_calls(&native);
    assert_eq!(shows_in(received.clone()), 0, "no show before the answer");
    let request = only(received, REQUEST_NOTIFICATIONS);
    assert!(request.payload.is_empty());
    reply(&mut app, request.id, Ok(access_reply(true, 0, 36)));
    only(plugin_calls(&native), SHOW);
}

#[test]
fn a_refused_permission_starts_nothing() {
    let (mut app, native) = held_app();
    press_button(&mut app, "Start journey");
    let request = only(plugin_calls(&native), REQUEST_NOTIFICATIONS);
    reply(&mut app, request.id, Ok(access_reply(false, 0, 36)));
    assert_eq!(
        line_text(&mut app, "Live update"),
        "refused: notifications off"
    );
    assert_eq!(shows_in(plugin_calls(&native)), 0);
}

#[test]
fn a_failed_permission_request_shows_why() {
    let cases = [
        (PluginError::Missing, "refused: unavailable"),
        (PluginError::HostGone, "refused: unavailable"),
        (PluginError::BadMessage, "refused: failed"),
    ];
    for (error, text) in cases {
        let (mut app, native) = held_app();
        press_button(&mut app, "Start");
        let request = only(plugin_calls(&native), REQUEST_NOTIFICATIONS);
        reply(&mut app, request.id, Err(error));
        assert_eq!(line_text(&mut app, "Live update"), text);
        assert_eq!(shows_in(plugin_calls(&native)), 0);
    }
}

#[test]
fn a_second_start_cancels_the_first_request() {
    let (mut app, native) = held_app();
    press_button(&mut app, "Start");
    press_button(&mut app, "Start journey");
    let sent = native.take();
    assert!(
        matches!(
            sent.as_slice(),
            [
                Outgoing::Call { id: first, method: REQUEST_NOTIFICATIONS, .. },
                Outgoing::Cancel { id: cancelled, .. },
                Outgoing::Call { method: REQUEST_NOTIFICATIONS, .. },
            ] if first == cancelled
        ),
        "{sent:?}"
    );
}

#[test]
fn start_journey_sends_four_segments_and_two_points() {
    let (mut app, native) = held_app();
    let (_, show) = start_held(&mut app, &native, "Start journey");
    assert_eq!(show.title, "Sample journey");
    assert_eq!(
        show.progress,
        Progress::Journey {
            value: 0,
            segments: vec![25, 25, 25, 25],
            points: vec![25, 75],
        }
    );
    assert_eq!(show.lock_screen, 0, "the lock screen shows nothing");
}

#[test]
fn start_countdown_sends_ten_minutes() {
    let (mut app, native) = held_app();
    let (_, show) = start_held(&mut app, &native, "Start countdown");
    assert_eq!(show.title, "Sample countdown");
    assert_eq!(show.countdown_ms, Some(600_000));
    assert_eq!(show.progress, Progress::None);
    assert_eq!(show.chip, None);
}

#[test]
fn each_lock_mode_reaches_the_wire() {
    let modes = [
        ("Lock: hidden", 0, None),
        ("Lock: public title", 1, Some("Sample public title")),
        ("Lock: shown", 2, None),
    ];
    for (button, byte, public_title) in modes {
        let (mut app, native) = card_app(allow_all);
        press_button(&mut app, button);
        press_button(&mut app, "Start");
        let show = last_show(plugin_calls(&native));
        assert_eq!(show.lock_screen, byte, "{button}");
        assert_eq!(show.public_title.as_deref(), public_title, "{button}");
    }
}

#[test]
fn a_lock_mode_applies_to_later_steps() {
    let (mut app, native) = card_app(allow_all);
    press_button(&mut app, "Lock: shown");
    press_button(&mut app, "Start journey");
    press_button(&mut app, "Advance");
    let steps = plugin_calls(&native);
    assert_eq!(shows_in(steps.clone()), 2);
    assert_eq!(last_show(steps).lock_screen, 2);
}

#[test]
fn advance_sends_one_paced_update() {
    let (mut app, native) = held_app();
    let (call, first) = start_held(&mut app, &native, "Start");
    // Three taps while the first show is unanswered send nothing.
    for _ in 0..3 {
        press_button(&mut app, "Advance");
    }
    assert!(
        plugin_calls(&native).is_empty(),
        "one show in flight at a time"
    );
    // The answer lets the newest content go, once.
    reply(&mut app, call.id, Ok(vec![0, 1]));
    let (_, next) = the_show(plugin_calls(&native));
    assert_eq!(next.id, first.id);
    assert_eq!(
        next.progress,
        Progress::Determinate {
            value: 30,
            max: 100
        }
    );
    assert_eq!(next.chip.as_deref(), Some("30%"));
    assert_eq!(
        line_text(&mut app, "Live update"),
        "shown, promotion requested"
    );
}

#[test]
fn advance_holds_the_bar_at_its_end() {
    let (mut app, native) = card_app(allow_all);
    press_button(&mut app, "Start");
    for _ in 0..12 {
        press_button(&mut app, "Advance");
    }
    let shows: Vec<_> = plugin_calls(&native)
        .into_iter()
        .filter(|c| c.method == SHOW)
        .collect();
    // The start and twelve taps: the two taps past the end send the end again, never a value
    // the plugin would refuse.
    assert_eq!(shows.len(), 13);
    assert_eq!(
        decode_show(&shows[12].payload).progress,
        Progress::Determinate {
            value: 100,
            max: 100
        }
    );
}

#[test]
fn advance_moves_a_journey_and_leaves_a_countdown() {
    let (mut app, native) = card_app(allow_all);
    press_button(&mut app, "Start journey");
    press_button(&mut app, "Advance");
    let show = last_show(plugin_calls(&native));
    assert!(
        matches!(show.progress, Progress::Journey { value: 10, .. }),
        "{show:?}"
    );

    press_button(&mut app, "Start countdown");
    plugin_calls(&native);
    press_button(&mut app, "Advance");
    assert!(plugin_calls(&native).is_empty(), "a countdown has no step");
}

#[test]
fn the_lock_line_shows_the_picked_mode() {
    // The picker's buttons look alike: `selected` reaches accessibility only, so the card says
    // in words which mode the next start and steps take.
    let (mut app, _native) = card_app(allow_all);
    assert_eq!(line_text(&mut app, "Lock screen"), "hidden");
    press_button(&mut app, "Lock: public title");
    assert_eq!(line_text(&mut app, "Lock screen"), "public title");
    press_button(&mut app, "Lock: shown");
    assert_eq!(line_text(&mut app, "Lock screen"), "shown");
    press_button(&mut app, "Lock: hidden");
    assert_eq!(line_text(&mut app, "Lock screen"), "hidden");
}

#[test]
fn auto_advance_steps_every_second() {
    let (mut app, native) = card_app(allow_all);
    press_button(&mut app, "Start");
    plugin_calls(&native);
    assert_eq!(line_text(&mut app, "Auto advance"), "off");
    press_button(&mut app, "Advance every second");
    assert_eq!(line_text(&mut app, "Auto advance"), "on");
    // The frame clock is not the thread's: five seconds of frames are no step.
    app.advance_ms(5000);
    app.settle();
    assert!(plugin_calls(&native).is_empty());
    for expected in [1, 2, 3] {
        step_seconds(&mut app, 1);
        let show = last_show(plugin_calls(&native));
        assert_eq!(
            show.progress,
            Progress::Determinate {
                value: expected,
                max: 100
            }
        );
    }
}

#[test]
fn auto_advance_stops_at_the_bar_end() {
    let (mut app, native) = card_app(allow_all);
    press_button(&mut app, "Start");
    plugin_calls(&native);
    press_button(&mut app, "Advance every second");
    let thread = driver();
    step_seconds(&mut app, 100);
    assert_eq!(shows_in(plugin_calls(&native)), 100);
    assert_eq!(line_text(&mut app, "Auto advance"), "off");
    app.assert_at_rest();
    assert!(thread.has_ended(), "the thread ends at the end of the bar");
}

#[test]
fn auto_advance_stops_on_end() {
    let (mut app, _native) = card_app(allow_all);
    press_button(&mut app, "Start");
    press_button(&mut app, "Advance every second");
    let thread = driver();
    press_button(&mut app, "End");
    assert_eq!(line_text(&mut app, "Auto advance"), "off");
    app.assert_at_rest();
    assert!(thread.has_ended(), "End ends the thread");
}

#[test]
fn auto_advance_stops_on_end_all() {
    let (mut app, _native) = card_app(allow_all);
    press_button(&mut app, "Start");
    press_button(&mut app, "Advance every second");
    let thread = driver();
    press_button(&mut app, "End all");
    assert_eq!(line_text(&mut app, "Auto advance"), "off");
    app.assert_at_rest();
    assert!(thread.has_ended(), "End all ends the thread");
}

#[test]
fn auto_advance_stops_when_removed() {
    let (mut app, native) = held_app();
    let (first, _) = start_held(&mut app, &native, "Start");
    reply(&mut app, first.id, Ok(vec![0, 1]));
    press_button(&mut app, "Advance every second");
    let thread = driver();
    step_seconds(&mut app, 1);
    let (step, _) = the_show(plugin_calls(&native));
    reply(&mut app, step.id, Ok(vec![3, 1]));
    assert_eq!(line_text(&mut app, "Live update"), "removed from the shade");
    assert_eq!(line_text(&mut app, "Auto advance"), "off");
    app.assert_at_rest();
    assert!(thread.has_ended(), "a removed live update ends the thread");
}

#[test]
fn auto_advance_stops_when_refused() {
    let (mut app, native) = held_app();
    let (first, _) = start_held(&mut app, &native, "Start");
    // The first show is unanswered, so the live update is still starting: a live state.
    press_button(&mut app, "Advance every second");
    assert_eq!(line_text(&mut app, "Auto advance"), "on");
    let thread = driver();
    reply(&mut app, first.id, Ok(vec![1, 1]));
    assert_eq!(
        line_text(&mut app, "Live update"),
        "refused: notifications off"
    );
    assert_eq!(line_text(&mut app, "Auto advance"), "off");
    app.assert_at_rest();
    assert!(thread.has_ended(), "a refused live update ends the thread");
}

#[test]
fn auto_advance_needs_a_bar_to_step() {
    let (mut app, native) = card_app(allow_all);
    press_button(&mut app, "Advance every second");
    assert_eq!(line_text(&mut app, "Auto advance"), "off");
    app.assert_at_rest();
    assert!(try_driver().is_none(), "nothing to step: no thread starts");
    press_button(&mut app, "Start countdown");
    plugin_calls(&native);
    press_button(&mut app, "Advance every second");
    assert_eq!(line_text(&mut app, "Auto advance"), "off");
    assert!(try_driver().is_none(), "a countdown has no step either");
    assert!(plugin_calls(&native).is_empty());
}

#[test]
fn auto_advance_turned_off_asks_for_no_frame() {
    let (mut app, _native) = card_app(allow_all);
    press_button(&mut app, "Start");
    press_button(&mut app, "Advance every second");
    let thread = driver();
    press_button(&mut app, "Advance every second");
    assert_eq!(line_text(&mut app, "Auto advance"), "off");
    app.assert_at_rest();
    app.assert_steady();
    assert!(thread.has_ended(), "the switch off ends the thread");
}

#[test]
fn end_sends_an_end_for_its_live_update() {
    let (mut app, native) = card_app(allow_all);
    press_button(&mut app, "Start");
    let (_, show) = the_show(plugin_calls(&native));
    press_button(&mut app, "End");
    let end = only(plugin_calls(&native), END);
    assert_eq!(end.payload, show.id.to_le_bytes());
    assert_eq!(line_text(&mut app, "Live update"), "ended");
}

#[test]
fn end_without_a_live_update_sends_nothing() {
    let (mut app, native) = card_app(allow_all);
    press_button(&mut app, "End");
    press_button(&mut app, "Advance");
    assert!(plugin_calls(&native).is_empty());
    assert_eq!(line_text(&mut app, "Live update"), "not started");
}

#[test]
fn end_all_sends_one_end_all() {
    let (mut app, native) = card_app(allow_all);
    press_button(&mut app, "Start");
    plugin_calls(&native);
    press_button(&mut app, "End all");
    let end_all = only(plugin_calls(&native), END_ALL);
    assert!(end_all.payload.is_empty());
    assert_eq!(line_text(&mut app, "Live update"), "ended");
}

#[test]
fn a_second_start_replaces_the_first() {
    let (mut app, native) = card_app(allow_all);
    press_button(&mut app, "Start");
    let (_, first) = the_show(plugin_calls(&native));
    press_button(&mut app, "Start journey");
    let received = plugin_calls(&native);
    let end = only(received.clone(), END);
    assert_eq!(end.payload, first.id.to_le_bytes());
    let (_, second) = the_show(received);
    assert_ne!(second.id, first.id);
}

#[test]
fn each_answer_shows_its_text() {
    let cases: [(Vec<u8>, &str); 6] = [
        (vec![0, 0], "shown, promoted"),
        (vec![0, 1], "shown, promotion requested"),
        (vec![0, 2], "shown, promotion not allowed"),
        (vec![0, 3], "shown, promotion unsupported"),
        (vec![1, 1], "refused: notifications off"),
        (vec![2, 1], "refused: channel off"),
    ];
    for (answer, text) in cases {
        let (mut app, native) = held_app();
        let (call, _) = start_held(&mut app, &native, "Start");
        reply(&mut app, call.id, Ok(answer));
        assert_eq!(line_text(&mut app, "Live update"), text);
    }
}

#[test]
fn a_removed_live_update_takes_no_update() {
    let (mut app, native) = held_app();
    let (call, _) = start_held(&mut app, &native, "Start");
    reply(&mut app, call.id, Ok(vec![3, 1]));
    assert_eq!(line_text(&mut app, "Live update"), "removed from the shade");
    press_button(&mut app, "Advance");
    assert!(
        plugin_calls(&native).is_empty(),
        "a removed live update is not shown again"
    );
}

#[test]
fn a_failed_call_shows_the_error() {
    let (mut app, native) = held_app();
    let (call, _) = start_held(&mut app, &native, "Start");
    reply(&mut app, call.id, Err(PluginError::BadMessage));
    assert_eq!(line_text(&mut app, "Live update"), "refused: failed");
}

/// Takes `count` of the plugin's slots with live updates the card does not own.
fn take_slots(app: &mut TestApp, count: usize) -> Vec<LiveUpdate> {
    (0..count)
        .map(|_| {
            app.update(|| {
                start(LiveContent {
                    title: "Other".to_owned(),
                    ..LiveContent::default()
                })
            })
            .expect("a free slot")
        })
        .collect()
}

#[test]
fn a_full_set_says_there_are_too_many() {
    let (mut app, _native) = card_app(allow_all);
    let others = take_slots(&mut app, MAX_LIVE_UPDATES);
    press_button(&mut app, "Start");
    assert_eq!(line_text(&mut app, "Live update"), "too many live updates");
    drop(others);
}

#[test]
fn a_failed_start_still_ends_the_old_one() {
    let (mut app, native) = card_app(allow_all);
    let others = take_slots(&mut app, MAX_LIVE_UPDATES - 1);
    press_button(&mut app, "Start");
    plugin_calls(&native);
    // The old live update is still releasing its slot, so the new one finds none.
    press_button(&mut app, "Start journey");
    assert_eq!(line_text(&mut app, "Live update"), "too many live updates");
    only(plugin_calls(&native), END);
    drop(others);
}

#[test]
fn check_access_shows_what_the_phone_allows() {
    let (mut app, native) = held_app();
    assert_eq!(line_text(&mut app, "Access"), "not read yet");
    press_button(&mut app, "Check access");
    let call = only(plugin_calls(&native), ACCESS);
    assert!(call.payload.is_empty());
    reply(&mut app, call.id, Ok(access_reply(false, 1, 33)));
    assert_eq!(
        line_text(&mut app, "Access"),
        "notifications off, promotion not allowed, platform level 33"
    );
}

#[test]
fn allow_notifications_sends_the_request() {
    let (mut app, native) = held_app();
    press_button(&mut app, "Allow notifications");
    let call = only(plugin_calls(&native), REQUEST_NOTIFICATIONS);
    reply(&mut app, call.id, Ok(access_reply(true, 0, 36)));
    assert_eq!(
        line_text(&mut app, "Access"),
        "notifications on, promotion allowed, platform level 36"
    );
}

#[test]
fn a_refused_allow_notifications_shows_off() {
    let (mut app, native) = held_app();
    press_button(&mut app, "Allow notifications");
    let call = only(plugin_calls(&native), REQUEST_NOTIFICATIONS);
    reply(&mut app, call.id, Ok(access_reply(false, 0, 36)));
    assert_eq!(
        line_text(&mut app, "Access"),
        "notifications off, promotion allowed, platform level 36"
    );
    // A Start after the refusal asks again, and a second refusal starts nothing.
    press_button(&mut app, "Start");
    let again = only(plugin_calls(&native), REQUEST_NOTIFICATIONS);
    reply(&mut app, again.id, Ok(access_reply(false, 0, 36)));
    assert_eq!(
        line_text(&mut app, "Live update"),
        "refused: notifications off"
    );
}

#[test]
fn promotion_settings_says_whether_a_page_opened() {
    for (answer, text) in [(1_u8, "opened"), (0, "no such page on this phone")] {
        let (mut app, native) = held_app();
        assert_eq!(line_text(&mut app, "Promotion page"), "not opened yet");
        press_button(&mut app, "Promotion settings");
        let call = only(plugin_calls(&native), OPEN_PROMOTION_SETTINGS);
        reply(&mut app, call.id, Ok(vec![answer]));
        assert_eq!(line_text(&mut app, "Promotion page"), text);
    }
}

#[test]
fn a_second_tap_cancels_the_first_call() {
    let (mut app, native) = held_app();
    press_button(&mut app, "Check access");
    press_button(&mut app, "Check access");
    let sent = native.take();
    assert!(
        matches!(
            sent.as_slice(),
            [
                Outgoing::Call { id: first, method: ACCESS, .. },
                Outgoing::Cancel { id: cancelled, .. },
                Outgoing::Call { method: ACCESS, .. },
            ] if first == cancelled
        ),
        "{sent:?}"
    );
}

#[test]
fn an_undecodable_reply_shows_the_error() {
    let (mut app, native) = held_app();
    press_button(&mut app, "Check access");
    let call = only(plugin_calls(&native), ACCESS);
    reply(&mut app, call.id, Ok(vec![1, 2, 3]));
    assert_eq!(line_text(&mut app, "Access"), "BadMessage");
}

#[test]
fn a_plugin_error_shows_its_code_only() {
    let (mut app, native) = held_app();
    press_button(&mut app, "Check access");
    let call = only(plugin_calls(&native), ACCESS);
    let error = PluginError::Plugin {
        code: 7,
        message: "private words".into(),
    };
    reply(&mut app, call.id, Err(error));
    assert_eq!(line_text(&mut app, "Access"), "plugin error 7");
}

#[test]
fn a_missing_native_half_shows_unavailable() {
    let mut app = TestApp::new(|| column((live_update_card(),)).padding(SPACE.l));
    let not_ending = BUTTONS.iter().filter(|name| !name.starts_with("End"));
    for name in not_ending {
        press_button(&mut app, name);
    }
    assert_eq!(line_text(&mut app, "Live update"), "refused: unavailable");
    assert_eq!(line_text(&mut app, "Access"), "unavailable");
    assert_eq!(line_text(&mut app, "Promotion page"), "unavailable");
    // The ends have nothing to end, and the card goes on working.
    press_button(&mut app, "End");
    press_button(&mut app, "End all");
    press_button(&mut app, "Start");
    assert_eq!(line_text(&mut app, "Live update"), "refused: unavailable");
    app.assert_at_rest();
}

#[test]
fn every_label_is_in_the_accessibility_tree() {
    let (mut app, _native) = held_app();
    for name in BUTTONS {
        let node = app.node(&button_finder(name));
        let b = node.bounds_dp;
        assert!(b.x1 - b.x0 >= 48.0, "{name} is 48 dp wide: {b:?}");
        // Drawn at the look's 44 dp control height; the hit outset reaches 48 dp.
        assert!(b.y1 - b.y0 >= 44.0, "{name} is 44 dp high: {b:?}");
        assert!(
            b.x0 >= 0.0 && b.x1 <= 393.0,
            "{name} is inside the width: {b:?}"
        );
        assert!(!node.disabled, "{name} is enabled");
    }
    for name in LINES {
        assert!(
            app.value_of(&line_finder(name)).is_some(),
            "{name} has a value"
        );
    }
}

#[test]
fn the_buttons_wrap_inside_the_card_at_font_scale_2() {
    let (mut app, _native) = held_app();
    app.app_mut().set_font_scale(2.0);
    app.settle();
    let panel = quads(app.scene(), default_theme(false).colors.surface)[0];
    let right_dp = (panel[0] + panel[2]) / SCALE;
    for name in BUTTONS {
        let b = app.node(&button_finder(name)).bounds_dp;
        assert!(
            b.x1 as f32 <= right_dp + 0.01,
            "{name} ends at {} dp, the card at {right_dp} dp",
            b.x1
        );
        assert!(b.y1 - b.y0 >= 44.0, "{name} keeps its height: {b:?}");
    }
    // Rows that held two or three buttons at font scale 1 now fall onto more lines.
    let top = |app: &mut TestApp, name: &str| app.node(&button_finder(name)).bounds_dp.y0;
    let starts = ["Start", "Start journey", "Start countdown"].map(|name| top(&mut app, name));
    assert!(starts[2] > starts[0], "the Start buttons wrap: {starts:?}");
    let (step, every) = (
        top(&mut app, "Advance"),
        top(&mut app, "Advance every second"),
    );
    assert!(every > step, "the step buttons wrap: {step} and {every}");
}

#[test]
fn auto_advance_steps_in_the_background() {
    let (mut app, native) = card_app(allow_all);
    press_button(&mut app, "Start");
    press_button(&mut app, "Advance every second");
    plugin_calls(&native);
    app.app_mut().set_foreground(false);
    let thread = driver();
    for expected in [1, 2, 3] {
        thread.step();
        deliver_without_frames(&mut app);
        let show = last_show(plugin_calls(&native));
        assert_eq!(
            show.progress,
            Progress::Determinate {
                value: expected,
                max: 100
            }
        );
    }
}

#[test]
fn the_thread_waits_one_second_between_steps() {
    let (mut app, _native) = card_app(allow_all);
    press_button(&mut app, "Start");
    press_button(&mut app, "Advance every second");
    assert_eq!(requested_period(), Some(Duration::from_millis(1000)));
}

#[test]
fn no_thread_runs_until_the_switch_is_on() {
    let (mut app, _native) = card_app(allow_all);
    assert!(try_driver().is_none());
    press_button(&mut app, "Start");
    press_button(&mut app, "Advance");
    assert!(try_driver().is_none());
    press_button(&mut app, "Advance every second");
    assert!(try_driver().is_some());
}

#[test]
fn a_new_switch_on_starts_a_new_thread() {
    let (mut app, _native) = card_app(allow_all);
    press_button(&mut app, "Start");
    press_button(&mut app, "Advance every second");
    let first = driver();
    press_button(&mut app, "Advance every second");
    assert!(first.has_ended(), "the switch off ended it");
    press_button(&mut app, "Advance every second");
    let second = driver();
    assert!(!second.has_ended());
    assert!(first.has_ended());
}

#[test]
fn a_step_sent_before_switch_off_is_dropped() {
    let (mut app, native) = card_app(allow_all);
    press_button(&mut app, "Start");
    press_button(&mut app, "Advance every second");
    plugin_calls(&native);
    driver().step();
    app.accessibility_click(&button_finder("Advance every second"));
    app.settle();
    assert_eq!(line_text(&mut app, "Auto advance"), "off");
    assert_eq!(shows_in(plugin_calls(&native)), 0, "no step after the off");
}

#[test]
fn a_panicking_wake_hook_switches_the_card_off() {
    let (mut app, _native) = card_app(allow_all);
    press_button(&mut app, "Start");
    press_button(&mut app, "Advance every second");
    assert_eq!(line_text(&mut app, "Auto advance"), "on");
    app.app_mut()
        .set_wake(Arc::new(|| panic!("the host's wake hook broke")));
    let thread = driver();
    thread.send_step();
    assert!(thread.has_ended(), "the panic ended the thread");
    app.settle();
    assert_eq!(line_text(&mut app, "Auto advance"), "off");
    app.assert_at_rest();
}

#[test]
fn a_step_of_an_earlier_run_is_dropped() {
    let (mut app, native) = card_app(allow_all);
    press_button(&mut app, "Start");
    press_button(&mut app, "Advance every second");
    plugin_calls(&native);
    driver().step();
    app.accessibility_click(&button_finder("Advance every second"));
    app.accessibility_click(&button_finder("Advance every second"));
    app.settle();
    assert_eq!(line_text(&mut app, "Auto advance"), "on");
    assert_eq!(shows_in(plugin_calls(&native)), 0, "the old step is stale");
    step_seconds(&mut app, 1);
    let show = last_show(plugin_calls(&native));
    assert_eq!(show.progress, Progress::Determinate { value: 1, max: 100 });
}

#[test]
fn dropping_the_app_ends_the_thread() {
    let (mut app, _native) = card_app(allow_all);
    press_button(&mut app, "Start");
    press_button(&mut app, "Advance every second");
    let thread = driver();
    drop(app);
    assert!(thread.has_ended());
}

#[test]
fn the_card_adds_nothing_at_rest() {
    let (mut app, native) = card_app(allow_all);
    app.assert_at_rest();
    press_button(&mut app, "Start");
    press_button(&mut app, "Advance");
    press_button(&mut app, "Check access");
    plugin_calls(&native);
    assert_eq!(
        line_text(&mut app, "Live update"),
        "shown, promotion requested"
    );
    app.assert_at_rest();
    app.assert_steady();
}

/// Scrolls the Plugins page a page at a time until the card's first and last buttons are both
/// in the tree, and returns that tree: the card sits below the fold, above the Platform cards.
fn scroll_to_the_card(p: &mut super::super::Phone) -> accesskit::TreeUpdate {
    let holds = |u: &accesskit::TreeUpdate, name: &str| {
        u.nodes
            .iter()
            .any(|(_, n)| n.role() == Role::Button && n.label() == Some(name))
    };
    for _ in 0..12 {
        let u = scroll_through(p, "Plugins", 0).remove(0);
        if holds(&u, BUTTONS[0]) && holds(&u, BUTTONS[BUTTONS.len() - 1]) {
            return u;
        }
        scroll_through(p, "Plugins", 1);
    }
    panic!("a scroll brings the live update card into the tree");
}

#[test]
fn the_plugins_page_holds_the_card() {
    let mut p = super::super::phone();
    let native = TestNative::install(&mut p.app);
    p.open(PLUGINS);
    let u = scroll_to_the_card(&mut p);
    one(&u, Role::Button, "Start");
    one(&u, Role::Label, "Live update");
    // Opening the page asks no plugin anything but the Connectivity card's first ask and what the
    // system can do with a notification.
    let calls = plugin_calls(&native);
    assert!(
        calls
            .iter()
            .all(|call| [super::CONNECTIVITY, super::NOTIFICATIONS].contains(&call.channel)),
        "{calls:?}"
    );
}

#[test]
fn leaving_the_page_ends_the_live_update() {
    let mut p = super::super::phone();
    let native = TestNative::install_with(&mut p.app, allow_all);
    p.open(PLUGINS);
    scroll_to_the_card(&mut p);
    super::click(&mut p, "Start");
    let (_, show) = the_show(plugin_calls(&native));
    assert_eq!(
        super::line(&mut p, "Live update"),
        "shown, promotion requested"
    );
    super::click(&mut p, "Back");
    assert_eq!(p.depth(), 1);
    let end = only(plugin_calls(&native), END);
    assert_eq!(end.payload, show.id.to_le_bytes());
}

#[test]
fn leaving_the_page_stops_the_auto_advance() {
    let mut p = super::super::phone();
    let native = TestNative::install_with(&mut p.app, allow_all);
    p.open(PLUGINS);
    scroll_to_the_card(&mut p);
    super::click(&mut p, "Start");
    super::click(&mut p, "Advance every second");
    assert_eq!(super::line(&mut p, "Auto advance"), "on");
    plugin_calls(&native);
    let thread = driver();
    super::click(&mut p, "Back");
    assert!(thread.has_ended(), "the thread ended with the page");
    for _ in 0..200 {
        p.frame();
    }
    assert_eq!(shows_in(plugin_calls(&native)), 0);
    assert_eq!(p.app.next_deadline_ns(), None, "no timer is left");
}

#[test]
fn the_card_follows_the_dark_theme() {
    let mut p = super::super::phone();
    p.open(PLUGINS);
    p.app.set_system_dark(true);
    scroll_to_the_card(&mut p);
    let scene = p.settle();
    // Cancel above the card, and the card's tonal buttons below its first row (the bar's Back is
    // an icon button, with no fill).
    assert!(tonal(&scene, true).len() >= 8, "{:?}", tonal(&scene, true));
    assert_eq!(
        tonal(&scene, false),
        Vec::<[f32; 4]>::new(),
        "no light colour"
    );
    // The card's three Start buttons are filled with the theme's button colour. Indigo 600 is
    // the same in both themes, so the light theme's mark is its white surface.
    let filled = quads(&scene, default_theme(true).colors.primary_fill);
    assert!(filled.len() >= 3, "{filled:?}");
    assert_eq!(quads(&scene, default_theme(false).colors.surface).len(), 0);
}
