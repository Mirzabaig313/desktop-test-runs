//! The snackbar and its host: showing, timing, actions, swipes, hosts that are freed, and
//! touches around the bar.

use framebind_core::testing;
use std::cell::Cell;
use std::rc::Rc;

use accesskit::{Action, Role};
use framebind_core::testing::AppCounts;
use framebind_core::{
    App, BuildCx, ElementId, Key, KeyEvent, LayoutStyle, Offsets, PointerEvent, PointerPhase,
    Signal, Transform, View, signal,
};

use super::accessibility::{act, labelled, tree};
use super::{
    FRAME, MS, NONE, app_at, bounds, fills_at, glyph_colors_at, label, middle, premul, run_frames,
    tap,
};
use crate::{column, default_theme, show_snackbar, snackbar, snackbar_host, text};

/// Whether a non-live label in the tree says `text`: shown, not an announcement.
pub(crate) fn shows(app: &mut App, text: &str) -> bool {
    tree(app)
        .nodes
        .iter()
        .any(|(_, n)| n.live().is_none() && n.value() == Some(text))
}

/// A screen in a snackbar host, with its host scope toggled by `alive`.
pub(super) fn snackbar_app(scale: f32) -> (App, Signal<bool>) {
    let out: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let o = out.clone();
    let app = app_at(400, scale, move || {
        let alive = signal(true);
        o.set(Some(alive));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || LayoutStyle {
                position: framebind_core::Position::Absolute,
                inset: Offsets {
                    top: Some(0.0),
                    end: Some(0.0),
                    bottom: Some(0.0),
                    start: Some(0.0),
                },
                ..LayoutStyle::default()
            });
            cx.bind_children(root, move |cx| {
                if !alive.get() {
                    return Vec::new();
                }
                vec![snackbar_host(column((text(label("Notes")),)).grow(1.0)).build(cx)]
            });
            root
        }
    });
    (app, out.get().expect("built"))
}

#[test]
fn snackbar_shows_announces_and_leaves_after_4_s() {
    let (mut app, _) = snackbar_app(1.0);
    app.set_accessibility_active(true);
    app.update(|| show_snackbar("Saved"));
    assert_eq!(
        AppCounts::of(&app).pending_announcements,
        1,
        "announced as it shows"
    );
    let start = 1_000 * MS;
    app.frame(start).expect("it shows");
    let u = tree(&mut app);
    let said: Vec<_> = u
        .nodes
        .iter()
        .filter(|(_, n)| n.live() == Some(accesskit::Live::Polite))
        .filter_map(|(_, n)| n.value())
        .collect();
    assert_eq!(said, ["Saved"]);
    assert!(shows(&mut app, "Saved"));
    // Above the safe area's bottom: 16 dp up from it, in the host's box.
    let u = tree(&mut app);
    let (id, _) = u
        .nodes
        .iter()
        .find(|(_, n)| n.live().is_none() && n.value() == Some("Saved"))
        .expect("shown");
    assert!(bounds(&u, *id).y1 <= 800.0 - 16.0);

    app.frame(start + 3_999 * MS);
    assert!(shows(&mut app, "Saved"), "still there just before 4 s");
    app.frame(start + 4_000 * MS).expect("it leaves");
    assert!(!shows(&mut app, "Saved"), "gone at 4 s");
}

#[test]
fn a_second_snackbar_replaces_the_first() {
    let (mut app, _) = snackbar_app(1.0);
    app.update(|| show_snackbar("One"));
    app.frame(0);
    app.frame(2_000 * MS);
    app.update(|| show_snackbar("Two"));
    app.frame(2_100 * MS);
    assert!(!shows(&mut app, "One"));
    assert!(shows(&mut app, "Two"));
    // The first one's timer went with it: at its 4 s the second stays.
    app.frame(4_050 * MS);
    assert!(shows(&mut app, "Two"));
    app.frame(6_100 * MS);
    assert!(!shows(&mut app, "Two"), "its own 4 s");
}

#[test]
fn a_snackbar_action_runs_once_and_dismisses() {
    let (mut app, _) = snackbar_app(2.0);
    let undone = Rc::new(Cell::new(0));
    let u2 = undone.clone();
    app.update(move || {
        snackbar("Note deleted")
            .button("Undo", move || u2.set(u2.get() + 1))
            .show();
    });
    app.frame(0);
    // An action keeps it for 10 s.
    app.frame(9_000 * MS);
    assert!(shows(&mut app, "Note deleted"));
    let u = tree(&mut app);
    let (undo, _) = labelled(&u, Role::Button, "Undo");
    let r = bounds(&u, undo);
    assert!(r.y1 - r.y0 >= 48.0, "a 48 dp target: {r:?}");
    let (x, y) = middle(r);
    tap(&mut app, x * 2.0, y * 2.0);
    assert_eq!(undone.get(), 1);
    assert!(
        !act(&mut app, undo, Action::Click),
        "gone with its snackbar"
    );
    app.frame(9_100 * MS);
    assert!(!shows(&mut app, "Note deleted"));
    assert_eq!(undone.get(), 1, "once");

    // The keyboard reaches its action, and a snackbar the action shows stays.
    let u3 = undone.clone();
    app.update(move || {
        snackbar("Archived")
            .button("Undo", move || {
                u3.set(u3.get() + 10);
                show_snackbar("Unarchived");
            })
            .show();
    });
    app.frame(10_000 * MS);
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert!(app.key_event(KeyEvent::new(Key::Enter, NONE)));
    assert_eq!(undone.get(), 11);
    app.frame(10_100 * MS);
    assert!(!shows(&mut app, "Archived"));
    assert!(shows(&mut app, "Unarchived"));
    // Without a tap, one with an action goes at 10 s.
    app.update(|| snackbar("Moved").button("Undo", || {}).show());
    app.frame(20_000 * MS);
    app.frame(29_999 * MS);
    assert!(shows(&mut app, "Moved"));
    app.frame(30_000 * MS);
    assert!(!shows(&mut app, "Moved"));
}

#[test]
fn a_snackbar_host_gone_cancels_its_timer() {
    let (mut app, alive) = snackbar_app(1.0);
    app.update(|| show_snackbar("Saved"));
    app.frame(0);
    assert!(app.next_deadline_ns().is_some(), "its 4 s are pending");
    app.update(|| alive.set(false));
    app.frame(FRAME);
    assert_eq!(app.next_deadline_ns(), None, "the timer went with its host");
    assert!(app.frame(5_000 * MS).is_none(), "nothing comes due");
    // With no host, a snackbar shows nowhere and says so in the log.
    app.update(|| show_snackbar("Lost"));
    assert!(!shows(&mut app, "Lost"));
    let warnings = app.take_warnings();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].kind, "SnackbarWithoutHost");
}

/// Shows a snackbar when dropped.
struct ShowOnDrop;

impl Drop for ShowOnDrop {
    fn drop(&mut self) {
        show_snackbar("Bye");
    }
}

/// A screen whose inner box holds a snackbar host and, built after it in the same run, an
/// effect that keeps a [`ShowOnDrop`]; `alive` false removes both. Freeing that run frees every
/// node first and drops their contents after, so the value's drop shows a snackbar while the
/// inner host's `Rc` (held by its own children effect, not dropped yet) is still alive and its
/// signal is gone. With `outer`, the whole screen is wrapped in a live host of its own.
fn freed_host_app(outer: bool) -> (App, Signal<bool>) {
    let out: Rc<Cell<Option<Signal<bool>>>> = Rc::default();
    let o = out.clone();
    let app = app_at(400, 1.0, move || {
        let alive = signal(true);
        o.set(Some(alive));
        move |cx: &mut BuildCx| {
            let inner = move |cx: &mut BuildCx| -> ElementId {
                let e = cx.element();
                cx.bind_children(e, move |cx| {
                    if !alive.get() {
                        return Vec::new();
                    }
                    let host = snackbar_host(column((text(label("Notes")),)).grow(1.0)).build(cx);
                    let guard = ShowOnDrop;
                    framebind_core::effect(move || {
                        let _ = &guard;
                    });
                    vec![host]
                });
                e
            };
            if outer {
                snackbar_host(column((inner,)).grow(1.0)).build(cx)
            } else {
                inner.build(cx)
            }
        }
    });
    (app, out.get().expect("built"))
}

/// Fix wave (M6): a snackbar shown while its host's scope is being freed (its signal already
/// gone, the host itself not yet), with no other host, shows nowhere and says so, instead of
/// panicking. The skip count proves the freed host was there and passed over.
#[test]
fn a_snackbar_shown_while_its_host_is_freed_shows_nowhere() {
    let (mut app, alive) = freed_host_app(false);
    app.frame(0);
    app.take_warnings();
    let skipped = crate::snackbar::dead_hosts_skipped();
    app.update(|| alive.set(false));
    app.frame(FRAME);
    assert_eq!(
        crate::snackbar::dead_hosts_skipped(),
        skipped + 1,
        "the host being freed was found, and skipped"
    );
    let warnings = app.take_warnings();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].kind, "SnackbarWithoutHost");
    assert!(!shows(&mut app, "Bye"));
}

/// Re-review (Minor 1): a host being freed does not hide an older live one: the snackbar
/// shown as the inner screen goes falls back to the outer host, with no warning.
#[test]
fn a_snackbar_shown_while_an_inner_host_is_freed_goes_to_the_outer_one() {
    let (mut app, alive) = freed_host_app(true);
    app.frame(0);
    app.take_warnings();
    let skipped = crate::snackbar::dead_hosts_skipped();
    app.update(|| alive.set(false));
    app.frame(FRAME);
    assert_eq!(app.take_warnings(), [], "no warning");
    assert!(shows(&mut app, "Bye"), "on the outer host");
    assert_eq!(crate::snackbar::dead_hosts_skipped(), skipped + 1);
}

#[test]
fn a_snackbar_swiped_down_goes() {
    let (mut app, _) = snackbar_app(1.0);
    app.update(|| show_snackbar("Copied"));
    app.frame(0);
    let (x, y) = middle(bar_bounds(&mut app, "Copied"));
    app.pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, 0));
    for (n, dy) in [10.0, 25.0, 45.0].into_iter().enumerate() {
        let t = (n as i64 + 1) * 16 * MS;
        app.pointer(PointerEvent::touch(PointerPhase::Move, 0, x, y + dy, t));
    }
    app.pointer(PointerEvent::touch(
        PointerPhase::Up,
        0,
        x,
        y + 45.0,
        64 * MS,
    ));
    app.frame(100 * MS);
    assert!(!shows(&mut app, "Copied"));
    assert_eq!(app.next_deadline_ns(), None, "its timer went too");

    a_short_slow_swipe_keeps_it(&mut app);
}

/// [`a_snackbar_swiped_down_goes`]: a short, slow swipe keeps the bar; it springs back to
/// where it was, then rests.
fn a_short_slow_swipe_keeps_it(app: &mut App) {
    // A short, slow swipe: it stays, and springs back to where it was, then rests.
    app.update(|| show_snackbar("Kept"));
    app.frame(200 * MS);
    let at = |app: &mut App| bar_bounds(app, "Kept");
    let rest = at(app);
    let (x, y) = middle(rest);
    let t0 = 300 * MS;
    app.pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, t0));
    for n in 1..=4_i64 {
        let dy = 4.0 * n as f32;
        app.pointer(PointerEvent::touch(
            PointerPhase::Move,
            0,
            x,
            y + dy,
            t0 + n * 100 * MS,
        ));
    }
    app.frame(t0 + 450 * MS);
    let held = at(app);
    assert!(held.y0 > rest.y0 + 10.0, "it follows the finger: {held:?}");
    app.pointer(PointerEvent::touch(
        PointerPhase::Up,
        0,
        x,
        y + 16.0,
        t0 + 500 * MS,
    ));
    let mut ns = t0 + 500 * MS;
    let (drawn, _) = run_frames(app, &mut ns, 120);
    assert!(
        drawn > 2 && drawn < 120,
        "it springs back over {drawn} frames, then rests"
    );
    assert!(shows(app, "Kept"), "a short swipe keeps it");
    assert_eq!(at(app), rest, "back where it was");
}

/// Drags the bar `dy_dp` down at `scale` px per dp, in steps of 100 ms (as the other drags here
/// do), lets go held still, and counts the frames the spring-back draws. Also returns the bar's
/// bounds at rest before, and after.
fn spring_back_frames(scale: f32, dy_dp: f32) -> (usize, accesskit::Rect, accesskit::Rect) {
    let (mut app, _) = snackbar_app(scale);
    app.update(|| show_snackbar("Kept"));
    app.frame(200 * MS);
    let rest = bar_bounds(&mut app, "Kept");
    // The bounds are in dp, the pointer in pixels.
    let (x, y) = middle(rest);
    let (x, y) = (x * scale, y * scale);
    let t0 = 300 * MS;
    app.pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, t0));
    for n in 1..=4_i64 {
        let dy = dy_dp / 4.0 * n as f32 * scale;
        let t = t0 + n * 100 * MS;
        app.pointer(PointerEvent::touch(PointerPhase::Move, 0, x, y + dy, t));
    }
    app.frame(t0 + 450 * MS);
    let end = (y + dy_dp * scale, t0 + 500 * MS);
    app.pointer(PointerEvent::touch(PointerPhase::Up, 0, x, end.0, end.1));
    let mut ns = end.1;
    let (drawn, _) = run_frames(&mut app, &mut ns, 500);
    (drawn, rest, bar_bounds(&mut app, "Kept"))
}

/// The spring-back of a dropped bar ends by the half-pixel rule: it springs back to the very
/// place it was, and the frames it draws follow the density (the old rule, 0.01 dp, drew 31
/// frames here at both 1 and 2.625 px per dp).
#[test]
fn a_dropped_snackbar_springs_back_by_the_pixel_rule() {
    let (one, rest, back) = spring_back_frames(1.0, 16.0);
    assert_eq!(back, rest, "back where it was");
    let (dense, rest, back) = spring_back_frames(2.625, 16.0);
    assert_eq!(back, rest, "back where it was");
    assert_eq!((one, dense), (13, 15));
}

/// A drag of 30 dp (under the dismiss distance) still springs all the way back.
#[test]
fn a_far_dropped_snackbar_still_springs_back_fully() {
    let (drawn, rest, back) = spring_back_frames(2.625, 30.0);
    assert_eq!(back, rest, "back where it was");
    assert_eq!(drawn, 17, "frames");
}

/// A screen in a snackbar host inside a holder that fills the window and is bound to `transform`.
fn scaled_snackbar_app(transform: Transform) -> App {
    app_at(400, 1.0, move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let full = || LayoutStyle {
                position: framebind_core::Position::Absolute,
                inset: Offsets {
                    top: Some(0.0),
                    end: Some(0.0),
                    bottom: Some(0.0),
                    start: Some(0.0),
                },
                ..LayoutStyle::default()
            };
            cx.bind_layout(root, full);
            let holder = cx.element();
            cx.bind_layout(holder, full);
            cx.bind_transform(holder, move || transform);
            let host = snackbar_host(column((text(label("Notes")),)).grow(1.0)).build(cx);
            cx.set_children(holder, &[host]);
            cx.set_children(root, &[holder]);
            root
        }
    })
}

/// How far (screen dp) the bar's top moves while a finger drags it down by 4, 8, 12 and 16 dp, in
/// a host inside a holder bound to `transform`.
fn drag_shift(transform: Transform) -> f64 {
    let mut app = scaled_snackbar_app(transform);
    app.update(|| show_snackbar("Kept"));
    app.frame(200 * MS);
    let rest = bar_bounds(&mut app, "Kept");
    let (x, y) = middle(rest);
    let t0 = 300 * MS;
    app.pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, t0));
    for n in 1..=4_i64 {
        let dy = 4.0 * n as f32;
        let t = t0 + n * 100 * MS;
        app.pointer(PointerEvent::touch(PointerPhase::Move, 0, x, y + dy, t));
    }
    app.frame(t0 + 450 * MS);
    bar_bounds(&mut app, "Kept").y0 - rest.y0
}

#[test]
fn a_scaled_snackbar_follows_the_finger() {
    let plain = drag_shift(Transform::IDENTITY);
    assert!(plain > 10.0, "it follows the finger: {plain}");
    // Half size about the window's top-left: the bar is half as large and follows as far.
    let half = drag_shift(Transform::scale_about(0.5, (0.0, 0.0)));
    assert!((half - plain).abs() < 1.0, "{half} against {plain}");
}

#[test]
fn an_unscaled_snackbar_follows_as_it_did() {
    assert_eq!(
        drag_shift(Transform::scale(1.0)),
        drag_shift(Transform::IDENTITY)
    );
}

/// The bounds of the showing snackbar whose message is `message` (its label, not its
/// announcement).
fn bar_bounds(app: &mut App, message: &str) -> accesskit::Rect {
    let u = tree(app);
    let (id, _) = u
        .nodes
        .iter()
        .find(|(_, n)| n.live().is_none() && n.value() == Some(message))
        .expect("shown");
    bounds(&u, *id)
}

#[test]
fn snackbar_follows_the_theme_and_font_scale() {
    let (mut app, _) = snackbar_app(1.0);
    app.update(|| show_snackbar("Saved"));
    app.frame(0);
    let height = |app: &mut App| {
        let u = tree(app);
        let (id, _) = u
            .nodes
            .iter()
            .find(|(_, n)| n.live().is_none() && n.value() == Some("Saved"))
            .expect("shown");
        let r = bounds(&u, *id);
        r.y1 - r.y0
    };
    for dark in [false, true] {
        app.set_system_dark(dark);
        let c = default_theme(dark).colors;
        assert!(fills_at(&mut app, 0).contains(&premul(c.on_surface)));
        assert!(glyph_colors_at(&mut app, 0).contains(&premul(c.surface)));
    }
    let before = height(&mut app);
    let uvs = |app: &mut App| {
        app.repaint_all();
        let f = app.frame(0).expect("drawn");
        testing::instances(&f.scene)
            .glyphs
            .iter()
            .map(|g| g.uv)
            .collect::<Vec<_>>()
    };
    let regular = uvs(&mut app);
    app.set_font_weight_adjustment(300);
    assert_ne!(uvs(&mut app), regular, "bold text redraws its message");
    app.set_font_scale(2.0);
    app.frame(0);
    assert!(height(&mut app) > before * 1.5, "its text grows");
}

/// Hosts built and dropped without showing anything leave no pile of
/// dead entries behind.
#[test]
fn snackbar_hosts_that_come_and_go_stay_bounded() {
    let (mut app, alive) = snackbar_app(1.0);
    for n in 0..100 {
        app.update(|| alive.set(n % 2 == 1));
        app.frame(0);
    }
    let entries = app.update(crate::snackbar::host_entries);
    assert!(entries <= 2, "{entries} entries");
}

/// On a window wider than the bar, the room beside a showing
/// snackbar, and the strip a dragged bar uncovers, pass touches to what is behind; the bar's
/// action is still hit.
#[test]
fn touches_beside_a_snackbar_reach_what_is_behind() {
    let behind = Rc::new(Cell::new(0));
    let b = behind.clone();
    let mut app = app_at(900, 1.0, move || {
        snackbar_host(
            column((move |cx: &mut BuildCx| {
                let e = cx.element();
                cx.bind_layout(e, || LayoutStyle {
                    grow: 1.0,
                    ..LayoutStyle::default()
                });
                let b = b.clone();
                cx.on_tap(e, move || b.set(b.get() + 1));
                e
            },))
            .grow(1.0),
        )
    });
    beside_and_on_an_action_bar(&mut app, &behind);
    the_strip_a_dragged_bar_uncovers(&mut app, &behind);
}

/// [`touches_beside_a_snackbar_reach_what_is_behind`]: a bar with an action; a tap beside it
/// reaches what is behind (counted in `behind`), a tap on its action runs the action.
fn beside_and_on_an_action_bar(app: &mut App, behind: &Rc<Cell<u32>>) {
    let undone = Rc::new(Cell::new(0));
    let u2 = undone.clone();
    app.update(move || {
        snackbar("Archived")
            .button("Undo", move || u2.set(u2.get() + 1))
            .show();
    });
    app.frame(0);
    let u = tree(app);
    let (id, _) = u
        .nodes
        .iter()
        .find(|(_, n)| n.live().is_none() && n.value() == Some("Archived"))
        .expect("shown");
    let message = bounds(&u, *id);
    let undo = bounds(&u, labelled(&u, Role::Button, "Undo").0);
    let y = ((message.y0 + message.y1) / 2.0) as f32;
    // Beside the bar (it is 560 dp wide and centred in 868 dp).
    assert!(message.x0 > 100.0, "{message:?}");
    tap(app, 50.0, y);
    assert_eq!(
        behind.get(),
        1,
        "a tap beside the bar reaches what is behind"
    );
    // On the bar: its action.
    let (x, uy) = middle(undo);
    tap(app, x, uy);
    assert_eq!(
        (undone.get(), behind.get()),
        (1, 1),
        "the bar's action is hit"
    );
}

/// [`touches_beside_a_snackbar_reach_what_is_behind`]: a bar dragged down and released short
/// springs back; the room beside it and the strip it uncovered pass touches through.
fn the_strip_a_dragged_bar_uncovers(app: &mut App, behind: &Rc<Cell<u32>>) {
    // Dragged down and held: the strip it uncovered passes touches through.
    app.update(|| show_snackbar("Kept"));
    app.frame(100 * MS);
    let bar = bar_bounds(app, "Kept");
    let (bx, by) = middle(bar);
    let top = bar.y0 as f32;
    let t0 = 200 * MS;
    app.pointer(PointerEvent::touch(PointerPhase::Down, 0, bx, by, t0));
    for n in 1..=4_i64 {
        let dy = 6.0 * n as f32;
        app.pointer(PointerEvent::touch(
            PointerPhase::Move,
            0,
            bx,
            by + dy,
            t0 + n * 100 * MS,
        ));
    }
    app.frame(t0 + 450 * MS);
    app.pointer(PointerEvent::touch(
        PointerPhase::Up,
        0,
        bx,
        by + 24.0,
        t0 + 500 * MS,
    ));
    // Released short: it springs back from 24 dp down; the next frame still shows it low.
    app.frame(t0 + 500 * MS + FRAME);
    let before = behind.get();
    press_at(app, (50.0, top + 2.0), t0 + 520 * MS, t0 + 530 * MS);
    assert_eq!(
        behind.get(),
        before + 1,
        "the room beside it, during the spring"
    );
    let held = bar_bounds(app, "Kept");
    assert!(held.y0 > bar.y0 + 1.0, "still low: {held:?}");
    press_at(app, (bx, top + 1.0), t0 + 540 * MS, t0 + 550 * MS);
    assert_eq!(behind.get(), before + 2, "the strip the bar uncovered");
}

/// A touch down at `at` (dp at scale 1) at `down` ns and up at the same place at `up` ns.
fn press_at(app: &mut App, (x, y): (f32, f32), down: i64, up: i64) {
    app.pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, down));
    app.pointer(PointerEvent::touch(PointerPhase::Up, 0, x, y, up));
}

/// The bottom of the snackbar "Saved" in a host inside a `bars_inset` whose end is `bar_dp`.
fn snackbar_bottom(bar_dp: f32) -> f64 {
    let mut app = framebind_test::TestApp::new(move || {
        let inset = signal(crate::ContentInset::new(0.0, bar_dp));
        crate::bars_inset(inset, || snackbar_host(column((text("Page"),)).grow(1.0)))
    });
    app.update(|| show_snackbar("Saved"));
    app.settle();
    let tree = app.tree();
    let (_, node) = tree
        .nodes
        .iter()
        .find(|(_, n)| n.value() == Some("Saved"))
        .expect("the snackbar shows");
    node.bounds().expect("placed").y1
}

/// A snackbar rests above a bar that floats over the screen's bottom, not under it.
#[test]
fn a_snackbar_rests_above_a_floating_bar() {
    let (free, under_bar) = (snackbar_bottom(0.0), snackbar_bottom(100.0));
    assert!(
        (free - under_bar - 100.0).abs() < 0.5,
        "{free} and {under_bar}"
    );
}
