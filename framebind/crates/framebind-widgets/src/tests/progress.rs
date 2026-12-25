//! The spinner and the progress bar: their labels, theme colours, value, and the steps their
//! animations draw at, while painted, in the foreground and under power saving.

use framebind_core::testing;
use std::cell::Cell;
use std::rc::Rc;

use accesskit::Role;
use framebind_core::testing::AppCounts;
use framebind_core::{
    App, BuildCx, Dimension, LayoutStyle, Signal, Transform, View, Visual, signal,
};

use super::accessibility::{all, labelled, tree};
use super::{
    FRAME, MS, Slot, app_at, counted, fills_at, label, painter, premul, probe, run_frames,
};
use crate::{column, default_theme, progress_bar, spinner};

/// A 200 dp clipping box holding a spinner, moved by `offset` (dp down): far enough, and the
/// spinner is culled.
fn spinner_app() -> (App, Signal<f32>) {
    let out: Rc<Cell<Option<Signal<f32>>>> = Rc::default();
    let o = out.clone();
    let app = app_at(400, 1.0, move || {
        let offset = signal(0.0_f32);
        o.set(Some(offset));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || LayoutStyle {
                width: Dimension::Dp(200.0),
                height: Dimension::Dp(200.0),
                ..LayoutStyle::default()
            });
            cx.bind_visual(root, || Visual::default().clip(true));
            cx.bind_transform(root, move || Transform::translate(0.0, offset.get()));
            let s = spinner().build(cx);
            cx.set_children(root, &[s]);
            root
        }
    });
    (app, out.get().expect("built"))
}

/// 120 Hz, as the maintainer's phone.
const FRAME_120: i64 = 8_333_333;
/// One step of the spinner's lead dot.
const STEP: i64 = 125 * MS;

/// What one offered frame did: drawn or not, the lead dot's index when drawn (its fill is
/// fully opaque), and whether it wanted another frame.
struct Offered {
    drawn: usize,
    leads: Vec<usize>,
    /// For each drawn frame that wanted no next frame: whether the app's deadline was then the
    /// next step boundary after it.
    deadlines_on_steps: bool,
}

/// Offers frames at 120 Hz from `*ns` for `ms`, as a host whose display runs at 120 Hz would
/// if the app asked for every frame; deadlines are checked against the spinner's steps.
fn offer(app: &mut App, ns: &mut i64, ms: i64) -> Offered {
    offer_steps(app, ns, ms, STEP)
}

/// [`offer`], with deadlines checked against steps of `step` ns.
fn offer_steps(app: &mut App, ns: &mut i64, ms: i64, step: i64) -> Offered {
    let end = *ns + ms * MS;
    let mut out = Offered {
        drawn: 0,
        leads: Vec::new(),
        deadlines_on_steps: true,
    };
    while *ns + FRAME_120 <= end {
        *ns += FRAME_120;
        let Some(f) = app.frame(*ns) else { continue };
        out.drawn += 1;
        let quads = testing::instances(&f.scene).quads;
        if let Some(lead) = quads.iter().position(|q| q.fill[3] == 1.0) {
            out.leads.push(lead);
        }
        if !f.wants_next {
            // The next step boundary (a frame within 1 ms before one counts as at it); the
            // wake time, given in f32 ms, may be a few ns off it.
            let next = ((*ns + MS) / step + 1) * step;
            let deadline = app.next_deadline_ns();
            if !deadline.is_none_or(|d| (d - next).abs() < 1_000) {
                eprintln!("at {ns}: deadline {deadline:?}, next step {next}");
                out.deadlines_on_steps = false;
            }
        }
    }
    out
}

/// A spinner's picture changes eight times a second, so it asks for a frame only
/// then (one per 125 ms step): offered frames at 120 Hz, it draws 8 a second, not 120, and
/// between steps the app wants no frame and waits for the next step. It moves only while
/// painted and in the foreground, and stops within a step of leaving the screen.
#[test]
fn a_spinner_requests_frames_only_while_painted() {
    let (mut app, offset) = spinner_app();
    let mut ns = 0;
    let second = offer(&mut app, &mut ns, 1_000);
    assert!(
        (7..=9).contains(&second.drawn),
        "{} frames in a second at 120 Hz: one per step",
        second.drawn
    );
    assert!(
        second.deadlines_on_steps,
        "between steps it waits for the next one"
    );
    // The lead dot advances one step a frame and wraps after eight (a little more time, so
    // the frame at 1 s, just past the offered second, is in too).
    let mut leads = second.leads.clone();
    leads.extend(offer(&mut app, &mut ns, 200).leads);
    let leads = &leads;
    assert!(leads.len() >= 8, "{leads:?}");
    for pair in leads.windows(2) {
        assert_eq!((pair[0] + 1) % 8, pair[1], "one step at a time: {leads:?}");
    }
    let mut seen = leads.clone();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), 8, "round the circle: {leads:?}");

    // Culled outside the clip: the frame that moves it, at most one more step, then idle.
    app.update(|| offset.set(1_000.0));
    let gone = offer(&mut app, &mut ns, 500);
    assert!(gone.drawn <= 2, "{} frames after it left", gone.drawn);
    assert_eq!(app.next_deadline_ns(), None, "nothing to wake for");
    assert!(app.frame(ns + FRAME_120).is_none(), "idle");

    // Back in view: it steps again.
    app.update(|| offset.set(0.0));
    let back = offer(&mut app, &mut ns, 500);
    assert!(
        (4..=6).contains(&back.drawn),
        "{} frames in 500 ms",
        back.drawn
    );

    // In the background: no frames, nothing to wake for.
    app.set_foreground(false);
    let away = offer(&mut app, &mut ns, 500);
    assert!(away.drawn <= 2, "{} frames in the background", away.drawn);
    assert_eq!(app.next_deadline_ns(), None);
    app.set_foreground(true);
    let again = offer(&mut app, &mut ns, 500);
    assert!(
        (4..=6).contains(&again.drawn),
        "{} frames in 500 ms",
        again.drawn
    );
}

#[test]
fn a_spinner_is_a_labelled_progress_indicator_in_theme_colours() {
    let builds = Rc::new(Cell::new(0));
    let slot = Slot::default();
    let s = slot.clone();
    let mut app = App::new(
        painter(),
        counted(&builds, move || {
            column((
                probe(spinner(), &s),
                spinner().size(48.0).label(label("Loading notes")),
            ))
        }),
    );
    app.set_viewport(800, 1600, 2.0);
    app.frame(0).expect("frame");
    let u = tree(&mut app);
    let named: Vec<_> = all(&u, Role::ProgressIndicator)
        .into_iter()
        .map(|(_, n)| (n.label(), n.value()))
        .collect();
    assert_eq!(
        named,
        [(Some("Loading"), None), (Some("Loading notes"), None)]
    );
    for dark in [false, true] {
        app.set_system_dark(dark);
        let lead = premul(default_theme(dark).colors.primary);
        let fills = fills_at(&mut app, 0);
        assert_eq!(fills.len(), 16, "eight dots each");
        // The lead dot is the theme's colour itself; the others fade it.
        assert_eq!(
            fills.iter().filter(|f| **f == lead).count(),
            2,
            "dark={dark}"
        );
    }
    let f = app.layout_of(slot.get().expect("built")).expect("alive");
    assert_eq!((f.w, f.h), (24.0, 24.0));
    app.set_font_scale(2.0);
    app.set_font_weight_adjustment(300);
    app.frame(0);
    let f = app.layout_of(slot.get().expect("built")).expect("alive");
    assert_eq!((f.w, f.h), (24.0, 24.0), "not text: it keeps its size");
    assert_eq!(builds.get(), 1, "no rebuild");
}

/// Rule 6 for an animation: its frames (one per step) make no reactive node, measure and
/// lay out nothing, and draw the same instances into the same room, so all they change is its
/// own state.
#[test]
fn spinner_allocates_nothing_beyond_its_animation() {
    let (mut app, _) = spinner_app();
    let mut ns = 0;
    // Each frame at the time the app asks to be woken: the next step.
    let mut frame = |app: &mut App| {
        // (Right after the first paint the clock runs, not yet asleep: the next frame.)
        ns = app.next_deadline_ns().unwrap_or(ns + FRAME_120).max(ns + 1);
        let drawn = app.frame(ns).expect("a step");
        assert!(!drawn.wants_next, "nothing until the next step");
        let counts = drawn.scene.instance_counts();
        let room = drawn.scene.instance_capacities();
        app.recycle_scene(drawn.scene);
        (counts, room)
    };
    frame(&mut app);
    let (counts, room) = frame(&mut app);
    let nodes = AppCounts::of(&app).live_reactive_nodes;
    let stats = (
        AppCounts::of(&app).measure_calls,
        AppCounts::of(&app).layout_passes,
    );
    for _ in 0..40 {
        assert_eq!(frame(&mut app), (counts, room), "same scene, same room");
    }
    assert_eq!(
        AppCounts::of(&app).live_reactive_nodes,
        nodes,
        "no reactive node made"
    );
    assert_eq!(
        (
            AppCounts::of(&app).measure_calls,
            AppCounts::of(&app).layout_passes
        ),
        stats,
        "nothing measured or laid out"
    );
}

#[test]
fn a_progress_bar_clamps_and_reports_its_value() {
    let out: Rc<Cell<Option<Signal<Option<f32>>>>> = Rc::default();
    let o = out.clone();
    let mut app = app_at(400, 1.0, move || {
        let value = signal(Some(0.4_f32));
        o.set(Some(value));
        column((progress_bar(move || value.get()).label(label("Upload")),)).padding(20.0)
    });
    let value = out.get().expect("built");
    let c = default_theme(false).colors;
    for (v, said, share) in [
        (Some(0.4), Some("40%"), Some(0.4)),
        (Some(1.5), Some("100%"), Some(1.0)),
        (Some(-1.0), Some("0%"), Some(0.0)),
        (Some(f32::NAN), Some("0%"), Some(0.0)),
        (Some(-0.0), Some("0%"), Some(0.0)),
        (None, None, None),
    ] {
        app.update(|| value.set(v));
        // The first value is the one it was built with: no change to repaint for.
        app.repaint_all();
        let frame = app.frame(0).expect("drawn");
        let quads = testing::instances(&frame.scene).quads;
        // The track across the 360 dp column, and the fill over it (none when empty; the
        // sweep starts just off the track).
        assert_eq!(quads[0].fill, premul(c.outline), "{v:?}");
        let track = quads[0].bounds[2];
        match share {
            Some(share) if share > 0.0 => {
                assert_eq!(quads.len(), 2);
                assert_eq!(quads[1].fill, premul(c.primary));
                assert!(
                    (quads[1].bounds[2] - track * share).abs() < 0.01,
                    "{v:?}: {:?} of {track}",
                    quads[1].bounds
                );
            }
            Some(_) => assert_eq!(quads.len(), 1, "{v:?}: nothing filled"),
            None => assert!(
                app.next_deadline_ns().is_some(),
                "the sweep moves: its next step waits"
            ),
        }
        if share.is_some() {
            // At rest: no next frame, and (a sleeping ticker asks for none either) nothing to
            // wake for.
            assert!(!frame.wants_next, "a measured bar is at rest");
            assert_eq!(app.next_deadline_ns(), None, "{v:?}: no sweep left asleep");
        }
        let u = tree(&mut app);
        let (_, node) = labelled(&u, Role::ProgressIndicator, "Upload");
        assert_eq!(node.value(), said, "{v:?}");
        assert!(node.live().is_none(), "read where it is, never announced");
    }
    // Measured again, after a step of the sweep: it stops at once.
    let mut ns = app.next_deadline_ns().expect("the sweep's next step");
    app.frame(ns).expect("a step");
    app.update(|| value.set(Some(0.5)));
    let (drawn, _) = run_frames(&mut app, &mut ns, 5);
    assert!(drawn <= 1, "{drawn}");
    assert_eq!(app.next_deadline_ns(), None, "nothing left asleep");
    assert!(app.frame(ns + FRAME).is_none(), "at rest");
}

#[test]
fn a_progress_bar_follows_the_theme_without_a_rebuild() {
    let builds = Rc::new(Cell::new(0));
    let mut app = App::new(
        painter(),
        counted(&builds, || column((progress_bar(|| Some(0.5)),))),
    );
    app.set_viewport(400, 800, 1.0);
    let first = app.frame(0).expect("frame");
    assert!(!first.wants_next);
    assert!(app.frame(FRAME).is_none(), "at rest it asks for nothing");
    assert_eq!(app.next_deadline_ns(), None, "and waits for nothing");
    for dark in [false, true] {
        app.set_system_dark(dark);
        let c = default_theme(dark).colors;
        assert_eq!(
            fills_at(&mut app, 0),
            [premul(c.outline), premul(c.primary)],
            "dark={dark}"
        );
    }
    app.set_font_scale(2.0);
    app.frame(0);
    assert_eq!(builds.get(), 1);
}

/// Two signals a test's builder hands back.
type Pair<A, B> = Rc<Cell<Option<(Signal<A>, Signal<B>)>>>;

/// A spinner shown (by `show`) inside a column, with a second one shown by `second`.
fn shown_spinners() -> (App, Signal<bool>, Signal<bool>) {
    let out: Pair<bool, bool> = Rc::default();
    let o = out.clone();
    let app = app_at(400, 1.0, move || {
        let (show, second) = (signal(false), signal(false));
        o.set(Some((show, second)));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_children(root, move |cx| {
                let mut kids = Vec::new();
                if show.get() {
                    kids.push(spinner().build(cx));
                }
                if second.get() {
                    kids.push(spinner().build(cx));
                }
                kids
            });
            root
        }
    });
    let (show, second) = out.get().expect("built");
    (app, show, second)
}

/// A spinner shown at any time paints the frame clock's step at once
/// (no stale dot for a frame, then a jump), and a second spinner shown mid-turn adds no frame
/// outside the step rate.
#[test]
fn a_spinner_starts_on_the_frame_clocks_step() {
    let (mut app, show, second) = shown_spinners();
    // Shown at 1.3 s: step 10, so the lead dot is the third (10 % 8 = 2).
    app.update(|| show.set(true));
    let t = 1_300 * MS;
    let f = app.frame(t).expect("it shows");
    let lead = testing::instances(&f.scene)
        .quads
        .iter()
        .position(|q| q.fill[3] == 1.0);
    assert_eq!(lead, Some(2), "the step of the frame clock, at once");
    assert!(!f.wants_next, "asleep until the next step");
    assert_eq!(
        app.next_deadline_ns().map(|d| (d + MS / 2) / MS),
        Some(1_375)
    );

    // A second one shown mid-step: its frame draws it; after that only step frames come.
    let mut ns = 1_420 * MS;
    app.update(|| second.set(true));
    let f = app.frame(ns).expect("it shows");
    let quads = testing::instances(&f.scene).quads;
    let leads: Vec<_> = quads
        .chunks(8)
        .map(|d| d.iter().position(|q| q.fill[3] == 1.0))
        .collect();
    assert_eq!(leads, [Some(3), Some(3)], "both on step 11, together");
    let mut times = Vec::new();
    let end = ns + 500 * MS;
    while ns + FRAME_120 <= end {
        ns += FRAME_120;
        if app.frame(ns).is_some() {
            times.push(ns);
        }
    }
    assert_eq!(times.len(), 4, "a frame per step: {times:?}");
    for t in times {
        assert!(t % STEP < FRAME_120 + MS, "on a step boundary: {t}");
    }
}

/// The bar's sweep: 32 steps a second, 31.25 ms each.
const SWEEP_STEP: i64 = 1_000 * MS / 32;

/// A bar inside a 200 dp clipping box moved by `offset`, with its value in `value`.
fn bar_app() -> (App, Signal<f32>, Signal<Option<f32>>) {
    let out: Pair<f32, Option<f32>> = Rc::default();
    let o = out.clone();
    let app = app_at(400, 1.0, move || {
        let (offset, value) = (signal(0.0_f32), signal(None::<f32>));
        o.set(Some((offset, value)));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || LayoutStyle {
                width: Dimension::Dp(360.0),
                height: Dimension::Dp(200.0),
                ..LayoutStyle::default()
            });
            cx.bind_visual(root, || Visual::default().clip(true));
            cx.bind_transform(root, move || Transform::translate(0.0, offset.get()));
            let b = progress_bar(move || value.get()).build(cx);
            cx.set_children(root, &[b]);
            root
        }
    });
    let (offset, value) = out.get().expect("built");
    (app, offset, value)
}

/// Fix round 4 (item 9): the indeterminate bar's sweep draws 32 times a second, not at the
/// display's rate: offered frames at 120 Hz it draws 32 a second, between steps it wants no
/// frame and waits for the next step, and the segment moves the same distance each step. A
/// measured value, leaving the screen and the background stop it.
#[test]
fn sweeping_bar_draws_at_32_hz_when_painted() {
    let (mut app, offset, value) = bar_app();
    let mut ns = 0;
    let second = offer_steps(&mut app, &mut ns, 1_000, SWEEP_STEP);
    assert!(
        (31..=33).contains(&second.drawn),
        "{} frames in a second",
        second.drawn
    );
    assert!(
        second.deadlines_on_steps,
        "between steps it waits for the next one"
    );

    // Even motion: the segment's leading edge moves the same distance at each step (360 dp
    // bar, 1.5 s sweep of 48 steps: (360 + 144) / 48 = 10.5 dp).
    let mut xs = Vec::new();
    for _ in 0..6 {
        ns = app.next_deadline_ns().expect("a step");
        let f = app.frame(ns).expect("a step");
        let quads = testing::instances(&f.scene).quads;
        // The segment: the second quad (after the track), when it shows.
        if let Some(q) = quads.get(1) {
            xs.push((q.bounds[0], q.bounds[2]));
        }
    }
    let ends: Vec<f32> = xs.iter().map(|(x, w)| x + w).collect();
    for pair in ends.windows(2) {
        let moved = pair[1] - pair[0];
        assert!(
            (moved - 10.5).abs() < 0.05 || pair[1] < pair[0],
            "10.5 dp a step (or round again): {ends:?}"
        );
    }

    // Measured: it stops at once.
    app.update(|| value.set(Some(0.5)));
    let measured = offer_steps(&mut app, &mut ns, 300, SWEEP_STEP);
    assert!(
        measured.drawn <= 1,
        "only the frame that draws the value: {}",
        measured.drawn
    );
    assert_eq!(app.next_deadline_ns(), None);

    // Sweeping again, then culled: stops; back: sweeps; background: stops.
    app.update(|| value.set(None));
    let again = offer_steps(&mut app, &mut ns, 300, SWEEP_STEP);
    // 300 ms at 32 a second, and the frame that shows the change.
    assert!((9..=11).contains(&again.drawn), "{}", again.drawn);
    app.update(|| offset.set(1_000.0));
    let gone = offer_steps(&mut app, &mut ns, 300, SWEEP_STEP);
    assert!(gone.drawn <= 2, "{}", gone.drawn);
    assert_eq!(app.next_deadline_ns(), None);
    app.update(|| offset.set(0.0));
    let back = offer_steps(&mut app, &mut ns, 300, SWEEP_STEP);
    assert!((9..=11).contains(&back.drawn), "{}", back.drawn);
    app.set_foreground(false);
    let away = offer_steps(&mut app, &mut ns, 300, SWEEP_STEP);
    assert!(away.drawn <= 2, "{}", away.drawn);
    assert_eq!(app.next_deadline_ns(), None);
}

/// Fix round 5: every spinner step (125 ms) falls on a sweep step (31.25 ms), so a bar and a
/// spinner showing together draw at most 33 frames a second, not 36 or 37.
#[test]
fn a_bar_and_a_spinner_together_share_their_frames() {
    let mut app = app_at(400, 1.0, || column((spinner(), progress_bar(|| None))));
    let mut ns = 0;
    let second = offer_steps(&mut app, &mut ns, 1_000, SWEEP_STEP);
    assert!(second.drawn <= 33, "{} frames in a second", second.drawn);
    assert!(second.drawn >= 31, "both still move: {}", second.drawn);
    assert!(second.deadlines_on_steps, "between steps they wait");
}

/// The bar's sweep while power saving: 16 steps a second, 62.5 ms each.
const SLOW_SWEEP_STEP: i64 = 1_000 * MS / 16;

/// The leading edge of the bar's segment in each of `n` frames drawn at the app's deadlines
/// (`None` while it is off the track), and those frames' times.
fn sweep_edges(app: &mut App, ns: &mut i64, n: usize) -> Vec<(i64, Option<f32>)> {
    (0..n)
        .map(|_| {
            *ns = app.next_deadline_ns().expect("a step");
            let f = app.frame(*ns).expect("a step");
            let edge = testing::instances(&f.scene)
                .quads
                .get(1)
                .map(|q| q.bounds[0] + q.bounds[2]);
            (*ns, edge)
        })
        .collect()
}

/// Fix round 6: while the host asks to save power the sweep draws 16 times a second, in even
/// steps of 21 dp on a 360 dp bar (504 / 24); the spinner keeps its 8; a measured bar asks
/// for nothing.
#[test]
fn a_bar_sweeps_at_half_rate_while_power_saving() {
    let (mut app, _, value) = bar_app();
    app.set_power_saving(true);
    let mut ns = 0;
    let second = offer_steps(&mut app, &mut ns, 1_000, SLOW_SWEEP_STEP);
    assert!(
        (15..=17).contains(&second.drawn),
        "{} frames in a second",
        second.drawn
    );
    assert!(
        second.deadlines_on_steps,
        "between steps it waits for the next one"
    );
    let edges = sweep_edges(&mut app, &mut ns, 6);
    for pair in edges.windows(2) {
        let gap = pair[1].0 - pair[0].0;
        assert!(
            (gap - SLOW_SWEEP_STEP).abs() < MS,
            "62.5 ms a step: {edges:?}"
        );
        if let (Some(a), Some(b)) = (pair[0].1, pair[1].1) {
            assert!(
                (b - a - 21.0).abs() < 0.05 || b < a,
                "21 dp a step: {edges:?}"
            );
        }
    }
    // Measured: at rest in this mode too.
    app.update(|| value.set(Some(0.5)));
    let measured = offer_steps(&mut app, &mut ns, 300, SLOW_SWEEP_STEP);
    assert!(measured.drawn <= 1, "{}", measured.drawn);
    assert_eq!(app.next_deadline_ns(), None);
}

/// Fix round 6: flipping power saving while the bar sweeps changes the rate at the next step,
/// with no rebuild and no jump back: the segment simply goes on in larger steps.
#[test]
fn power_saving_changes_the_sweep_at_the_next_step() {
    let (mut app, _, _) = bar_app();
    let mut ns = 0;
    let before = sweep_edges(&mut app, &mut ns, 4);
    app.set_power_saving(true);
    let after = sweep_edges(&mut app, &mut ns, 6);
    let all: Vec<_> = before.iter().chain(&after).copied().collect();
    // Before: 31.25 ms steps; after the flip: 62.5 ms steps (the first one may be shorter,
    // to the next 62.5 ms boundary).
    for pair in before.windows(2) {
        assert!((pair[1].0 - pair[0].0 - SWEEP_STEP).abs() < MS, "{all:?}");
    }
    for pair in after[1..].windows(2) {
        assert!(
            (pair[1].0 - pair[0].0 - SLOW_SWEEP_STEP).abs() < MS,
            "{all:?}"
        );
    }
    // Continuous: never back, and only by whole 10.5 dp steps (or a wrap round). The step
    // that switches may not move at all: the slow steps fall on every other normal one.
    for pair in all.windows(2) {
        if let (Some(a), Some(b)) = (pair[0].1, pair[1].1) {
            if b < a - 100.0 {
                continue;
            }
            let steps = (b - a) / 10.5;
            assert!(
                steps > -0.01 && (steps - steps.round()).abs() < 0.01,
                "{all:?}"
            );
        }
    }
    // And back: 31.25 ms again from the next step.
    app.set_power_saving(false);
    let again = sweep_edges(&mut app, &mut ns, 4);
    for pair in again[1..].windows(2) {
        assert!((pair[1].0 - pair[0].0 - SWEEP_STEP).abs() < MS, "{again:?}");
    }
}

/// Fix round 6: while power saving, a spinner still draws 8 times a second, and a bar and a
/// spinner together at most 17 (the spinner's steps fall on the bar's 62.5 ms steps).
#[test]
fn power_saving_keeps_the_spinner_and_shares_frames() {
    let (mut app, _) = spinner_app();
    app.set_power_saving(true);
    let mut ns = 0;
    let second = offer(&mut app, &mut ns, 1_000);
    assert!((7..=9).contains(&second.drawn), "spinner: {}", second.drawn);

    let mut app = app_at(400, 1.0, || column((spinner(), progress_bar(|| None))));
    app.set_power_saving(true);
    let mut ns = 0;
    let both = offer_steps(&mut app, &mut ns, 1_000, SLOW_SWEEP_STEP);
    assert!(
        (15..=17).contains(&both.drawn),
        "bar and spinner: {}",
        both.drawn
    );
    assert!(both.deadlines_on_steps);
}
