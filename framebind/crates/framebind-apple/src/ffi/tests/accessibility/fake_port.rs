//! The glue through the exports, with the tests' element port in UIKit's place: the one tree a
//! question builds, the hook, the flush and its notifications, the background, the destroy, and
//! the rest with nothing queued.

use std::rc::Rc;

use accesskit::{Action, NodeId};
use framebind_core::{Adjust, RangeValue, Role, Semantics};
use framebind_host::accessibility_pacing::DEFAULT_INTERVAL_MS;

use super::super::queries::BULLET;
use super::super::secrets::password_with;
use super::*;
use crate::accessibility::{Shared, Target};
use crate::test_support::{FakeElement, fake_log, labelled, on_post};

thread_local! {
    /// The host [`ask_again`] asks.
    static ASKED_HOST: Cell<i64> = const { Cell::new(0) };
    /// What the elements export answered [`ask_again`]: how often, and how often null.
    static ANSWERS: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
    /// The taps the app of [`tap_app`] got.
    static TAPS: Cell<u32> = const { Cell::new(0) };
    /// The steps the app of [`adjust_app`] got.
    static STEPS: RefCell<Vec<Adjust>> = const { RefCell::new(Vec::new()) };
}

/// The text of the password the tests type.
const PASSWORD: &str = "fixed-sample";

/// The pacing's interval for a routine change, in ns.
const INTERVAL_NS: i64 = DEFAULT_INTERVAL_MS * 1_000_000;

/// UIKit's question for the view's elements, from inside another call into the host.
fn ask_again() {
    let null = framebind_host_accessibility_elements(ASKED_HOST.get()).is_null();
    let (asked, nulls) = ANSWERS.get();
    ANSWERS.set((asked + 1, nulls + u32::from(null)));
}

/// Attaches a stand-in view: the tests' port reads nothing through it, so it is an `NSObject`
/// that outlives the call only.
fn attach_stand_in(host: i64) -> bool {
    let object = NSObject::new();
    attach(host, as_ptr(&object), Some(count_hook))
}

/// The gallery on Home, attached and not asked.
fn attached_host() -> (i64, Clock) {
    let (host, clock) = home_host();
    assert!(attach_stand_in(host), "the first attach");
    (host, clock)
}

/// [`attached_host`] after UIKit's first question, at rest.
fn asked_host() -> (i64, Clock) {
    let (host, mut clock) = attached_host();
    assert!(!framebind_host_accessibility_elements(host).is_null());
    settle_flushed(host, &mut clock);
    (host, clock)
}

/// Frames, each with the flush the shell's after-call step makes, until none is wanted and no
/// deadline is left.
fn settle_flushed(host: i64, clock: &mut Clock) {
    for _ in 0..600 {
        let wanted = framebind_host_frame(host, clock.next());
        let flushed = framebind_host_accessibility_flush(host);
        if !wanted && !flushed && framebind_host_next_deadline_ns(host) == -1 {
            return;
        }
    }
    panic!("the app settles within 600 frames");
}

/// The state the elements of `host` share.
fn shared(host: i64) -> Rc<Shared<FakeElement>> {
    host_of(host).expect("a live host").accessibility_shared()
}

/// The element labelled `label` in the tree the glue holds.
fn node(host: i64, label: &str) -> NodeId {
    shared(host)
        .read_tree(|tree| labelled(tree, label))
        .expect("a tree is held and free")
}

/// UIKit asks the element labelled `label` for `action`: outside any export, as its method is
/// called.
fn act(host: i64, label: &str, action: Action) -> bool {
    let node = node(host, label);
    let shared = shared(host);
    let _question = shared.question();
    shared.queue(node, action)
}

/// UIKit activates the element labelled `label`.
fn activate(host: i64, label: &str) -> bool {
    act(host, label, Action::Click)
}

#[test]
fn a_second_attach_is_refused() {
    let host = new_host();
    assert!(attach_stand_in(host));
    assert!(!attach_stand_in(host));
    framebind_host_destroy(host);
}

#[test]
fn elements_build_the_tree_once() {
    let (host, mut clock) = attached_host();
    assert_eq!(reported(host, false), ["trees=0 assistive=0"]);
    assert!(!framebind_host_accessibility_elements(host).is_null());
    assert_eq!(reported(host, false), ["trees=1 assistive=0"]);
    assert!(!framebind_host_accessibility_elements(host).is_null());
    settle_flushed(host, &mut clock);
    assert_eq!(reported(host, false), ["trees=1 assistive=0"]);
    assert_eq!(hook_calls(), 0, "a question asks no flush");
    framebind_host_destroy(host);
}

#[test]
fn a_hit_is_asked_in_points() {
    let (host, _clock) = attached_host();
    let (x, y) = middle_px(host, "Add one");
    let (x_pt, y_pt) = (f64::from(x / SCALE), f64::from(y / SCALE));
    assert!(!framebind_host_accessibility_hit_test(host, x_pt, y_pt).is_null());
    assert_eq!(
        fake_log().last_target,
        Some(Target::Element(node(host, "Add one")))
    );
    framebind_host_destroy(host);
}

#[test]
fn a_hit_on_a_row_is_the_row() {
    let (host, _clock) = list_host();
    assert!(attach_stand_in(host));
    assert!(!framebind_host_accessibility_elements(host).is_null());
    let bounds = shared(host)
        .read_tree(|tree| {
            let row = tree
                .state()
                .node_by_tree_local_id(labelled(tree, "Row 3"), accesskit::TreeId::ROOT)?;
            row.bounding_box()
        })
        .flatten()
        .expect("the row has a box");
    let scale = f64::from(SCALE);
    let (x_pt, y_pt) = (
        (bounds.x0 + bounds.x1) / 2.0 / scale,
        (bounds.y0 + bounds.y1) / 2.0 / scale,
    );
    assert!(!framebind_host_accessibility_hit_test(host, x_pt, y_pt).is_null());
    assert_eq!(
        fake_log().last_target,
        Some(Target::Element(node(host, "Row 3"))),
        "not its Delete, which lies over it"
    );
    framebind_host_destroy(host);
}

#[test]
fn the_elements_follow_the_density() {
    let (host, _clock) = attached_host();
    assert!(!framebind_host_accessibility_elements(host).is_null());
    assert!(
        (shared(host).scale() - f64::from(SCALE)).abs() < f64::EPSILON,
        "the tree a question builds"
    );
    // The tree a flush builds, at the density of that moment.
    framebind_host_accessibility_appear(host, false);
    framebind_host_accessibility_flush(host);
    assert!(framebind_host_config(host, 3.0, 1.0, 0, false));
    framebind_host_accessibility_appear(host, true);
    framebind_host_accessibility_flush(host);
    assert!((shared(host).scale() - 3.0).abs() < f64::EPSILON);
    framebind_host_destroy(host);
}

/// The target the focus export asked the port for, or `None` when it answered null.
fn focused(host: i64) -> Option<Target> {
    let before = fake_log().targets;
    let null = framebind_host_accessibility_focused(host).is_null();
    assert_eq!(
        fake_log().targets - before,
        u32::from(!null),
        "asked once, or not at all"
    );
    (!null).then(|| fake_log().last_target).flatten()
}

#[test]
fn the_focus_question_builds_no_tree() {
    let (host, _clock) = attached_host();
    assert_eq!(focused(host), None);
    assert_eq!(reported(host, false), ["trees=0 assistive=0"]);
    assert!(!framebind_host_accessibility_elements(host).is_null());
    assert_eq!(focused(host), Some(Target::View), "the focus is on nothing");
    assert_eq!(reported(host, false), ["trees=1 assistive=0"]);
    framebind_host_destroy(host);
}

#[test]
fn the_focus_follows_the_apps() {
    let (host, mut clock) = asked_host();
    assert!(act(host, "Add one", Action::Focus));
    assert!(framebind_host_accessibility_flush(host));
    settle_flushed(host, &mut clock);
    assert_eq!(focused(host), Some(Target::Element(node(host, "Add one"))));
    framebind_host_destroy(host);
}

#[test]
fn hit_test_refuses_non_finite_points() {
    let (host, _clock) = attached_host();
    for (x_pt, y_pt) in [
        (f64::NAN, 1.0),
        (1.0, f64::NAN),
        (f64::INFINITY, 1.0),
        (1.0, f64::NEG_INFINITY),
    ] {
        assert!(
            framebind_host_accessibility_hit_test(host, x_pt, y_pt).is_null(),
            "{x_pt} {y_pt}"
        );
    }
    assert_eq!(reported(host, false), ["trees=0 assistive=0"], "not built");
    framebind_host_destroy(host);
}

#[test]
fn appear_activates_only_when_running() {
    let (host, _clock) = attached_host();
    framebind_host_accessibility_appear(host, false);
    assert_eq!(hook_calls(), 0);
    assert!(!framebind_host_accessibility_flush(host));
    assert_eq!(reported(host, false), ["trees=0 assistive=0"]);
    framebind_host_accessibility_appear(host, true);
    assert_eq!(hook_calls(), 1, "it asks for a flush");
    assert_eq!(reported(host, true), ["trees=0 assistive=1"]);
    framebind_host_accessibility_flush(host);
    assert_eq!(reported(host, true), ["trees=1 assistive=1"]);
    // Every assistive technology stopped: the flush drops the tree.
    framebind_host_accessibility_appear(host, false);
    assert_eq!(hook_calls(), 2);
    framebind_host_accessibility_flush(host);
    assert!(shared(host).read_tree(|_| ()).is_none());
    framebind_host_destroy(host);
}

#[test]
fn a_question_inside_an_export_answers_null() {
    let (host, _clock) = attached_host();
    ASKED_HOST.set(host);
    ON_HOOK.set(Some(ask_again));
    framebind_host_accessibility_appear(host, true);
    ON_HOOK.set(None);
    assert_eq!(ANSWERS.get(), (1, 1), "the second guard is refused");
    assert!(
        !framebind_host_accessibility_elements(host).is_null(),
        "and the next question is answered"
    );
    framebind_host_destroy(host);
}

#[test]
fn events_are_raised_after_the_guard() {
    let (host, mut clock) = asked_host();
    ASKED_HOST.set(host);
    on_post(Some(ask_again));
    assert!(activate(host, "List"));
    assert!(framebind_host_accessibility_flush(host));
    settle_flushed(host, &mut clock);
    on_post(None);
    let log = fake_log();
    assert!(log.posts > 0, "the new page is told");
    assert_eq!(log.posts_under_borrow, 0);
    let (asked, nulls) = ANSWERS.get();
    assert!(asked > 0 && nulls == 0, "{nulls} of {asked} were refused");
    framebind_host_destroy(host);
}

#[test]
fn a_panicking_post_keeps_the_answer() {
    let (host, mut clock) = asked_host();
    assert!(activate(host, "List"));
    assert!(framebind_host_accessibility_flush(host));
    // Frames with no flush, so the page's notifications wait.
    settle(host, &mut clock);
    assert!(activate(host, "Back"));
    with_process_sink(record, || {
        take_lines();
        on_post(Some(|| panic!("a test's panic in a post")));
        assert!(
            framebind_host_accessibility_flush(host),
            "the action ran: its frame is owed"
        );
        on_post(None);
        assert_eq!(
            lines_of(LOG_ERROR),
            ["panic=framebind_host_accessibility_flush"]
        );
    });
    settle_flushed(host, &mut clock);
    assert!(!shows(host, "Back"), "the host goes on");
    framebind_host_destroy(host);
}

#[test]
fn the_flush_runs_a_queued_click() {
    let (host, mut clock) = asked_host();
    assert!(activate(host, "List"));
    assert_eq!(hook_calls(), 1);
    assert!(!frame_due(host), "the element only queued");
    assert!(framebind_host_accessibility_flush(host));
    assert!(frame_due(host), "the host owes the frame");
    settle_flushed(host, &mut clock);
    assert!(shows(host, "Back"), "the List page shows");
    framebind_host_destroy(host);
}

#[test]
fn an_empty_flush_wants_no_frame() {
    let mut wanted = false;
    let (host, _clock) = home_host();
    let ops = heap::ops_here(|| wanted |= framebind_host_accessibility_flush(host));
    assert_eq!(ops, 0, "before the attach");
    assert!(attach_stand_in(host));
    let ops = heap::ops_here(|| wanted |= framebind_host_accessibility_flush(host));
    assert_eq!(ops, 0, "with no tree");
    framebind_host_destroy(host);
    let (host, _clock) = asked_host();
    let ops = heap::ops_here(|| wanted |= framebind_host_accessibility_flush(host));
    assert_eq!(ops, 0, "with a tree");
    assert!(!wanted);
    framebind_host_destroy(host);
}

#[test]
fn a_flushed_click_settles_to_rest() {
    let (host, mut clock) = asked_host();
    assert!(activate(host, "Add one"));
    assert!(framebind_host_accessibility_flush(host));
    settle_flushed(host, &mut clock);
    let drawn = framebind_host_submitted_frames(host);
    let mut wanted = false;
    let ops = heap::ops_here(|| {
        for _ in 0..90 {
            wanted |= framebind_host_frame(host, clock.next());
            wanted |= framebind_host_accessibility_flush(host);
        }
    });
    assert!(!wanted, "no frame is wanted at rest");
    assert_eq!(ops, 0, "90 steady frames and flushes touch no heap");
    assert_eq!(framebind_host_submitted_frames(host), drawn);
    assert_eq!(framebind_host_next_deadline_ns(host), -1, "no deadline");
    assert_eq!(hook_calls(), 1);
    assert!(activate(host, "Add one"));
    assert_eq!(hook_calls(), 2, "the next action asks for its flush");
    framebind_host_destroy(host);
}

#[test]
fn a_held_change_is_a_deadline() {
    let (host, mut clock) = asked_host();
    let mut drawn_at = Vec::new();
    for h_px in [1700, 1720] {
        assert!(framebind_host_resize(host, 780, h_px));
        framebind_host_frame(host, clock.next());
        framebind_host_accessibility_flush(host);
        drawn_at.push(clock.0);
    }
    assert_eq!(
        framebind_host_next_deadline_ns(host),
        drawn_at[0] + INTERVAL_NS,
        "the first layout goes at once and the second waits"
    );
    settle_flushed(host, &mut clock);
    framebind_host_destroy(host);
}

/// An app with one adjustable element, which records its steps in [`STEPS`].
fn adjust_app() -> AppConfig {
    AppConfig::new(|| {
        |cx: &mut BuildCx| {
            let root = cx.element();
            let slider = cx.element();
            cx.bind_layout(slider, || LayoutStyle {
                width: Dimension::Dp(100.0),
                height: Dimension::Dp(40.0),
                ..LayoutStyle::default()
            });
            cx.bind_semantics(slider, || Semantics {
                role: Role::Slider,
                label: Some("Level".to_owned()),
                range: Some(RangeValue::new(5.0, 0.0, 10.0)),
                ..Semantics::default()
            });
            cx.on_adjust(slider, |step| {
                STEPS.with(|steps| steps.borrow_mut().push(step));
            });
            cx.set_children(root, &[slider]);
            root
        }
    })
}

#[test]
fn an_increment_and_a_decrement_reach_the_app() {
    let host = new_host_of(adjust_app(), record);
    let (fake, _probe) = FakeBackend::new();
    draw_into(host, Size { w: 400, h: 400 }, fake);
    assert!(attach_stand_in(host));
    assert!(!framebind_host_accessibility_elements(host).is_null());
    assert!(act(host, "Level", Action::Increment));
    assert!(act(host, "Level", Action::Decrement));
    assert!(framebind_host_accessibility_flush(host));
    STEPS.with(|steps| {
        assert_eq!(*steps.borrow(), [Adjust::Increment, Adjust::Decrement]);
    });
    framebind_host_destroy(host);
}

/// An app with two buttons: "Tap" counts its taps in [`TAPS`], and "Panic" panics.
fn tap_app() -> AppConfig {
    AppConfig::new(|| {
        |cx: &mut BuildCx| {
            let root = cx.element();
            let tap = tap_button(cx, "Tap", || TAPS.set(TAPS.get() + 1));
            let panic = tap_button(cx, "Panic", || panic!("a test's panic in a tap"));
            cx.set_children(root, &[tap, panic]);
            root
        }
    })
}

/// A button of 100 by 40 dp labelled `label` that runs `on_tap`.
fn tap_button(
    cx: &mut BuildCx,
    label: &'static str,
    on_tap: impl FnMut() + 'static,
) -> framebind_core::ElementId {
    let button = cx.element();
    cx.bind_layout(button, || LayoutStyle {
        width: Dimension::Dp(100.0),
        height: Dimension::Dp(40.0),
        ..LayoutStyle::default()
    });
    cx.bind_semantics(button, move || Semantics {
        role: Role::Button,
        label: Some(label.to_owned()),
        ..Semantics::default()
    });
    cx.on_tap(button, on_tap);
    button
}

/// [`tap_app`]'s host, attached and asked once, at rest.
fn tap_host() -> (i64, Clock) {
    let host = new_host_of(tap_app(), record);
    let (fake, _probe) = FakeBackend::new();
    let mut clock = draw_into(host, Size { w: 400, h: 400 }, fake);
    assert!(attach_stand_in(host));
    assert!(!framebind_host_accessibility_elements(host).is_null());
    settle_flushed(host, &mut clock);
    (host, clock)
}

#[test]
fn a_panicking_action_keeps_the_frame() {
    let (host, _clock) = tap_host();
    for label in ["Tap", "Panic", "Tap"] {
        assert!(activate(host, label));
    }
    assert_eq!(hook_calls(), 1, "one flush for the three");
    with_process_sink(record, || {
        take_lines();
        assert!(
            framebind_host_accessibility_flush(host),
            "the first action ran: its frame is owed"
        );
        assert_eq!(
            lines_of(LOG_ERROR),
            ["panic=framebind_host_accessibility_flush"]
        );
    });
    assert!(frame_due(host));
    assert_eq!(TAPS.get(), 1);
    assert_eq!(hook_calls(), 2, "the action behind it asks for a flush");
    assert!(framebind_host_accessibility_flush(host));
    assert_eq!(TAPS.get(), 2);
    // Alone, a panicking action wants its frame too: it may have changed the app.
    assert!(activate(host, "Panic"));
    with_process_sink(record, || {
        assert!(framebind_host_accessibility_flush(host));
    });
    framebind_host_destroy(host);
}

#[test]
fn an_action_the_app_refuses_wants_no_frame() {
    let (host, _clock) = tap_host();
    assert!(act(host, "Tap", Action::Increment));
    assert!(!framebind_host_accessibility_flush(host));
    assert!(!frame_due(host));
    framebind_host_destroy(host);
}

#[test]
fn destroy_drops_queued_actions_unrun() {
    let (host, _clock) = tap_host();
    assert!(activate(host, "Tap"));
    assert!(framebind_host_accessibility_flush(host));
    assert_eq!(TAPS.get(), 1, "a flushed action runs");
    assert!(activate(host, "Tap"));
    let shared = shared(host);
    framebind_host_destroy(host);
    assert_eq!(TAPS.get(), 1, "a queued one is dropped");
    assert!(shared.view().is_none() && shared.read_tree(|_| ()).is_none());
    // The flush the hook posted comes after the destroy.
    assert!(!framebind_host_accessibility_flush(host));
    assert_eq!(TAPS.get(), 1);
}

/// A password, typed, shown and in the tree the glue holds, on the Fields page, whose caret
/// blinks.
fn shown_password(mode: AppMode) -> i64 {
    APP_MODE.set(mode);
    let (host, _clock) = password_with(PASSWORD, true);
    APP_MODE.set(AppMode::Declared);
    assert!(attach_stand_in(host));
    assert!(!framebind_host_accessibility_elements(host).is_null());
    assert_eq!(password_value(host).as_deref(), Some(PASSWORD), "it shows");
    host
}

/// The password field's value in the tree the glue holds; `None` with no tree.
fn password_value(host: i64) -> Option<String> {
    let shared = shared(host);
    let id = shared.read_tree(|tree| labelled(tree, "Password"))?;
    shared
        .read_tree(|tree| {
            let node = tree
                .state()
                .node_by_tree_local_id(id, accesskit::TreeId::ROOT)?;
            node.value()
        })
        .flatten()
}

#[test]
fn background_replaces_the_tree() {
    let host = shown_password(AppMode::Declared);
    let before = reported(host, false);
    let forgets = fake_log().forgets;
    framebind_host_foreground(host, false);
    assert_ne!(reported(host, false), before, "the masked tree was built");
    assert_eq!(fake_log().forgets, forgets + 1);
    assert!(password_value(host).is_none(), "and then dropped");
    framebind_host_foreground(host, true);
    assert!(!framebind_host_accessibility_elements(host).is_null());
    let masked = password_value(host).expect("the next question builds the tree");
    assert!(masked.chars().all(|c| c == BULLET), "masked again");
    framebind_host_destroy(host);
}

#[test]
fn a_kept_text_background_masks_the_tree() {
    let host = shown_password(AppMode::KeepsText);
    let forgets = fake_log().forgets;
    framebind_host_foreground(host, false);
    assert_eq!(fake_log().forgets, forgets, "the tree stays");
    let masked = password_value(host).expect("the tree stays");
    assert!(masked.chars().all(|c| c == BULLET), "with bullets");
    framebind_host_destroy(host);
}

#[test]
fn report_logs_trees_and_assistive() {
    let (host, _clock) = attached_host();
    assert_eq!(reported(host, true), ["trees=0 assistive=1"]);
    assert!(!framebind_host_accessibility_elements(host).is_null());
    assert_eq!(reported(host, false), ["trees=1 assistive=0"]);
    framebind_host_destroy(host);
}
