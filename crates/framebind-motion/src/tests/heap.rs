//! Pins the heap operations of each frame of a motion, as runs of (operations, frames).
//!
//! A motion runs once to warm up before it is counted. The same motion bound by hand is counted
//! too, so a pin shows what the helper adds. The first and last frames include placing and
//! disposing the test's panel.

use framebind_core::{
    Align, Animated, BuildCx, Dimension, Direction, Easing, ElementId, LayoutStyle, Signal,
    SpringConfig, Transform, Tween, View, Visual, signal, spring, tween,
};
use framebind_test::TestApp;
use framebind_test::heap::count;

use super::{
    A, B, Log, Panel, SIZE_SPRING_FRAMES, SPRING_FRAMES, TWEEN_FRAMES, TWEEN_MS, app_with,
};
use crate::{AnimatedShow, animated_show, animated_size, cross_fade};

/// A frame that moves one opacity: the clock's list of values and the signal write. Rerunning an
/// effect that reads the same signals as before does not allocate.
const FADE_FRAME_OPS: u64 = 2;
/// The check whether a leaving child is gone.
const EXIT_CHECK_OPS: u64 = 0;
/// A frame that moves an opacity, a height and the child in it.
const EXPAND_FRAME_OPS: u64 = 20;
/// The check whether the child is fully shown or gone.
const EXPAND_CHECK_OPS: u64 = 0;
/// The check that ends a spring near its target, per value.
const SETTLE_CHECK_OPS: u64 = 0;
const TWO_FADES_FRAME_OPS: u64 = 2;
/// A frame that moves the height of a box, and one that also moves its width.
const RESIZE_FRAME_OPS: u64 = 20;
const RESIZE_BOTH_FRAME_OPS: u64 = 32;
/// What `animated_size` adds when the width moves: the layout of its inner boxes.
const WIDTH_FRAME_OPS: u64 = 12;

/// The frame that shows a new child at opacity 0.
const SHOW_FIRST_FRAME_OPS: u64 = 21;
/// The frame that places a new child at height 0.
const EXPAND_FIRST_FRAME_OPS: u64 = 31;
/// The last frame of a grown child: the slot lets go of its height.
const EXPAND_LAST_FRAME_OPS: u64 = 40;
/// The first frame of a shrink: the child is held at its whole height.
const SHRINK_FIRST_FRAME_OPS: u64 = 26;
/// The frame that disposes the panel after a fade.
const HIDE_LAST_FRAME_OPS: u64 = 42;
/// The frame that disposes the panel after a fade and a shrink.
const SHRINK_LAST_FRAME_OPS: u64 = 52;
/// The frame that lays the new child out over the old one.
const SWAP_FIRST_FRAME_OPS: u64 = 48;
/// The frame that disposes the old child.
const SWAP_LAST_FRAME_OPS: u64 = 112;
/// The frame that finds a child's new height.
const RESIZE_FIRST_FRAME_OPS: u64 = 46;
/// The same with a new width, which is measured in a box with no width first.
const RESIZE_BOTH_FIRST_FRAME_OPS: u64 = 140;
/// The last frame of a width: the box lets go of it.
const RESIZE_BOTH_LAST_FRAME_OPS: u64 = 80;

const SPRING_SHOW_LAST_FRAME_OPS: u64 = 2;
const SPRING_HIDE_LAST_FRAME_OPS: u64 = 43;
const SPRING_EXPAND_FIRST_FRAME_OPS: u64 = 31;
/// The frame that ends the fade while the height still moves.
const SPRING_FADE_ENDS_OPS: u64 = 20;
/// A frame that moves the height alone, after the fade.
const SPRING_HEIGHT_FRAME_OPS: u64 = 20;
const SPRING_EXPAND_LAST_FRAME_OPS: u64 = 40;
const SPRING_SHRINK_LAST_FRAME_OPS: u64 = 53;
const SPRING_RESIZE_FIRST_FRAME_OPS: u64 = 46;
const SPRING_RESIZE_LAST_FRAME_OPS: u64 = 20;

/// A motion bound by hand: the tests' tween, or Compose's spring.
#[derive(Clone, Copy)]
enum ByHand {
    Tween,
    Spring,
}

impl ByHand {
    fn follow(self, target: impl Fn() -> f32 + 'static) -> Animated {
        match self {
            ByHand::Tween => tween(target, Tween::new(TWEEN_MS, Easing::FastOutSlowIn)),
            ByHand::Spring => spring(target, SpringConfig::new(400.0, 1.0)),
        }
    }
}

/// The frames of a motion between its first and its last.
const MIDDLE_FRAMES: u32 = TWEEN_FRAMES - 2;
const SPRING_MIDDLE_FRAMES: u32 = SPRING_FRAMES - 2;
/// The frames between the end of a spring's fade and the last one of its height, over 100 dp.
const SPRING_HEIGHT_FRAMES: u32 = SIZE_SPRING_FRAMES - SPRING_FRAMES - 1;
/// 80 dp instead of 100 takes one frame less.
const SPRING_RESIZE_MIDDLE_FRAMES: u32 = SIZE_SPRING_FRAMES - 3;

/// Adds `frames` frames of `ops` operations, to the last run if it has the same count.
fn push_run(runs: &mut Vec<(u64, u32)>, ops: u64, frames: u32) {
    match runs.last_mut() {
        Some((last, n)) if *last == ops => *n += frames,
        _ => runs.push((ops, frames)),
    }
}

/// Draws `frames` frames and returns their heap operations as runs of equal frames. With `over` the
/// app must be at rest afterwards.
fn runs(app: &mut TestApp, frames: u32, over: bool) -> Vec<(u64, u32)> {
    let mut runs: Vec<(u64, u32)> = Vec::new();
    for _ in 0..frames {
        let (drawn, ops) = count(|| app.frame());
        assert!(drawn, "the motion asks for the frame: {runs:?}");
        push_run(&mut runs, ops, 1);
    }
    if over {
        app.assert_at_rest();
    }
    runs
}

/// Joins neighbouring phases of equal counts, as [`runs`] does.
fn merged(phases: &[(u64, u32)]) -> Vec<(u64, u32)> {
    let mut out: Vec<(u64, u32)> = Vec::new();
    for &(ops, frames) in phases {
        push_run(&mut out, ops, frames);
    }
    out
}

/// [`runs`] until a frame draws nothing.
fn runs_to_rest(app: &mut TestApp) -> Vec<(u64, u32)> {
    let mut runs: Vec<(u64, u32)> = Vec::new();
    loop {
        let (drawn, ops) = count(|| app.frame());
        if !drawn {
            return runs;
        }
        push_run(&mut runs, ops, 1);
        assert!(
            runs.iter().map(|r| r.1).sum::<u32>() < 60,
            "it does not come to rest"
        );
    }
}

/// The runs of a warm motion to true and of one back to false.
fn turn_runs<V: View>(helper: impl FnOnce(Signal<bool>) -> V) -> [Vec<(u64, u32)>; 2] {
    turn_runs_of(helper, |app| runs(app, TWEEN_FRAMES, true))
}

/// [`turn_runs`] with the frames drawn by `draw`.
fn turn_runs_of<V: View>(
    helper: impl FnOnce(Signal<bool>) -> V,
    draw: impl Fn(&mut TestApp) -> Vec<(u64, u32)>,
) -> [Vec<(u64, u32)>; 2] {
    let mut on = None;
    let (mut app, _) = app_with(LayoutStyle::default(), || helper(*on.insert(signal(false))));
    let on = on.expect("built");
    for shown in [true, false] {
        app.update(|| on.set(shown));
        app.settle();
    }
    [true, false].map(|shown| {
        app.update(|| on.set(shown));
        draw(&mut app)
    })
}

/// The cost of each moving frame of a motion bound by hand.
fn by_hand<V: View>(helper: impl FnOnce(Signal<bool>) -> V) -> u64 {
    let [there, back] = turn_runs(helper);
    assert_eq!(there, back);
    assert_eq!((there.len(), there[0].1), (2, 1), "{there:?}");
    there[1].0
}

/// [`by_hand`] for Compose's spring over the frames of the default fade. A bare spring runs on
/// after them.
fn spring_by_hand<V: View>(helper: impl FnOnce(Signal<bool>) -> V) -> u64 {
    let [there, back] = turn_runs_of(helper, |app| runs(app, SPRING_FRAMES, false));
    let ((ops, frames), (back_ops, _)) = (there[there.len() - 1], back[back.len() - 1]);
    assert_eq!((ops, frames), (back_ops, SPRING_FRAMES - 1));
    ops
}

/// A panel in a box whose opacity moves between `ends`.
fn bare_fade(on: Signal<bool>, ends: (f32, f32), motion: ByHand) -> impl View {
    let panel = Log::default().view(A);
    move |cx: &mut BuildCx| -> ElementId {
        let at = motion.follow(move || if on.get() { ends.1 } else { ends.0 });
        let slot = cx.element();
        cx.bind_visual(slot, move || Visual::default().opacity(at.get()));
        let panel = panel.build(cx);
        cx.set_children(slot, &[panel]);
        slot
    }
}

/// [`bare_fade`] from 0 to 1, with the box's height moving too.
fn bare_expand(on: Signal<bool>, motion: ByHand) -> impl View {
    let panel = Log::default().view(A);
    move |cx: &mut BuildCx| -> ElementId {
        let at = motion.follow(move || if on.get() { 1.0 } else { 0.0 });
        let slot = cx.element();
        cx.bind_visual(slot, move || Visual::default().opacity(at.get()).clip(true));
        let panel = panel.build(cx);
        let natural = cx.frame_signal(panel);
        let height = motion.follow(move || if on.get() { natural.get().h } else { 0.0 });
        cx.bind_layout(slot, move || height_of(height.get()));
        cx.bind_transform(slot, move || {
            Transform::translate(0.0, height.get() - natural.get().h)
        });
        cx.set_children(slot, &[panel]);
        slot
    }
}

/// `child` in a box that moves to its height, and with `width` to its width too.
fn bare_resize(child: impl View, width: bool, motion: ByHand) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let slot = cx.element();
        cx.bind_visual(slot, || Visual::default().clip(true));
        let child = child.build(cx);
        let natural = cx.frame_signal(child);
        let height = motion.follow(move || natural.get().h);
        let across = width.then(|| motion.follow(move || natural.get().w));
        cx.bind_layout(slot, move || LayoutStyle {
            width: across.map_or(Dimension::Auto, |across| Dimension::Dp(across.get())),
            ..height_of(height.get())
        });
        cx.set_children(slot, &[child]);
        slot
    }
}

fn height_of(height: f32) -> LayoutStyle {
    LayoutStyle {
        height: Dimension::Dp(height),
        ..LayoutStyle::default()
    }
}

/// Two boxes, one fading in as the other fades out.
fn two_bare_fades(on: Signal<bool>) -> impl View {
    let (old, new) = (
        bare_fade(on, (1.0, 0.0), ByHand::Tween),
        bare_fade(on, (0.0, 1.0), ByHand::Tween),
    );
    move |cx: &mut BuildCx| -> ElementId {
        let both = cx.element();
        let children = [old.build(cx), new.build(cx)];
        cx.set_children(both, &children);
        both
    }
}

fn shown(on: Signal<bool>) -> AnimatedShow {
    let panels = Log::default();
    animated_show(move || on.get(), move || panels.view(A)).duration_ms(TWEEN_MS)
}

#[test]
fn a_fade_frame_costs_its_pinned_count() {
    let bare = by_hand(|on| bare_fade(on, (0.0, 1.0), ByHand::Tween));
    assert_eq!(bare, FADE_FRAME_OPS);
    let [shows, hides] = turn_runs(|on| shown(on).expand(false));
    assert_eq!(
        shows,
        merged(&[(SHOW_FIRST_FRAME_OPS, 1), (bare, MIDDLE_FRAMES + 1)])
    );
    assert_eq!(
        hides,
        merged(&[
            (0, 1),
            (bare + EXIT_CHECK_OPS, MIDDLE_FRAMES),
            (HIDE_LAST_FRAME_OPS, 1)
        ])
    );
}

#[test]
fn an_expand_frame_costs_its_pinned_count() {
    let bare = by_hand(|on| bare_expand(on, ByHand::Tween));
    assert_eq!(bare, EXPAND_FRAME_OPS);
    let [grows, shrinks] = turn_runs(shown);
    assert_eq!(
        grows,
        merged(&[
            (EXPAND_FIRST_FRAME_OPS, 1),
            (bare + EXPAND_CHECK_OPS, MIDDLE_FRAMES),
            (EXPAND_LAST_FRAME_OPS, 1)
        ])
    );
    assert_eq!(
        shrinks,
        merged(&[
            (SHRINK_FIRST_FRAME_OPS, 1),
            (bare + EXPAND_CHECK_OPS, MIDDLE_FRAMES),
            (SHRINK_LAST_FRAME_OPS, 1)
        ])
    );
}

#[test]
fn a_cross_fade_frame_costs_its_pinned_count() {
    let bare = by_hand(two_bare_fades);
    assert_eq!(bare, TWO_FADES_FRAME_OPS);
    let mut key: Option<Signal<Panel>> = None;
    let (mut app, _) = app_with(LayoutStyle::default(), || {
        let shown = *key.insert(signal(A));
        let panels = Log::default();
        cross_fade(move || shown.get(), move |panel| panels.view(panel)).duration_ms(TWEEN_MS)
    });
    let key = key.expect("built");
    for panel in [B, A] {
        app.update(|| key.set(panel));
        app.settle();
    }
    app.update(|| key.set(B));
    assert_eq!(
        runs(&mut app, TWEEN_FRAMES, true),
        merged(&[
            (SWAP_FIRST_FRAME_OPS, 1),
            (bare + EXIT_CHECK_OPS, MIDDLE_FRAMES),
            (SWAP_LAST_FRAME_OPS, 1)
        ])
    );
}

fn shown_by_spring(on: Signal<bool>) -> AnimatedShow {
    animated_show(move || on.get(), || Log::default().view(A))
}

#[test]
fn a_spring_frame_costs_its_pinned_count() {
    let bare = spring_by_hand(|on| bare_fade(on, (0.0, 1.0), ByHand::Spring));
    assert_eq!(bare, FADE_FRAME_OPS);
    let moving = bare + SETTLE_CHECK_OPS;
    let [shows, hides] = turn_runs_of(|on| shown_by_spring(on).expand(false), runs_to_rest);
    assert_eq!(
        shows,
        merged(&[
            (SHOW_FIRST_FRAME_OPS, 1),
            (moving, SPRING_MIDDLE_FRAMES),
            (SPRING_SHOW_LAST_FRAME_OPS, 1)
        ])
    );
    assert_eq!(
        hides,
        merged(&[
            (0, 1),
            (moving + EXIT_CHECK_OPS, SPRING_MIDDLE_FRAMES),
            (SPRING_HIDE_LAST_FRAME_OPS, 1)
        ])
    );
}

#[test]
fn a_default_show_frame_costs_its_pinned_count() {
    let bare = spring_by_hand(|on| bare_expand(on, ByHand::Spring));
    assert_eq!(bare, EXPAND_FRAME_OPS);
    let moving = bare + 2 * SETTLE_CHECK_OPS + EXPAND_CHECK_OPS;
    let phases = |first, last| {
        merged(&[
            (first, 1),
            (moving, SPRING_MIDDLE_FRAMES),
            (SPRING_FADE_ENDS_OPS, 1),
            (SPRING_HEIGHT_FRAME_OPS, SPRING_HEIGHT_FRAMES),
            (last, 1),
        ])
    };
    let [grows, shrinks] = turn_runs_of(shown_by_spring, runs_to_rest);
    let grow = phases(SPRING_EXPAND_FIRST_FRAME_OPS, SPRING_EXPAND_LAST_FRAME_OPS);
    assert_eq!(grows, grow);
    let shrink = phases(SHRINK_FIRST_FRAME_OPS, SPRING_SHRINK_LAST_FRAME_OPS);
    assert_eq!(shrinks, shrink);
}

/// Panel A, 100 or 180 dp high.
fn grown(on: Signal<bool>) -> impl View {
    Log::default().resizable(A, move || (A.width, if on.get() { 180 } else { 100 }))
}

/// `view` in a row, where it keeps its own width.
fn in_row(view: impl View) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let row = cx.element();
        cx.bind_layout(row, || LayoutStyle {
            direction: Direction::Row,
            align_items: Align::Start,
            ..LayoutStyle::default()
        });
        let view = view.build(cx);
        cx.set_children(row, &[view]);
        row
    }
}

#[test]
fn a_resize_frame_costs_its_pinned_count() {
    let bare = by_hand(|on| bare_resize(grown(on), false, ByHand::Tween));
    assert_eq!(bare, RESIZE_FRAME_OPS);
    let each_way = merged(&[(RESIZE_FIRST_FRAME_OPS, 1), (bare, MIDDLE_FRAMES + 1)]);
    let helper = |on| animated_size(grown(on)).duration_ms(TWEEN_MS);
    assert_eq!(turn_runs(helper), [each_way.clone(), each_way]);

    let each_way = merged(&[
        (SPRING_RESIZE_FIRST_FRAME_OPS, 1),
        (bare + SETTLE_CHECK_OPS, SPRING_RESIZE_MIDDLE_FRAMES),
        (SPRING_RESIZE_LAST_FRAME_OPS, 1),
    ]);
    let helper = |on| animated_size(grown(on));
    assert_eq!(
        turn_runs_of(helper, runs_to_rest),
        [each_way.clone(), each_way]
    );
}

#[test]
fn a_resize_frame_of_both_sides_is_pinned() {
    let panel = |on: Signal<bool>| {
        let size = move || if on.get() { (300, 180) } else { (200, 100) };
        Log::default().resizable(A, size)
    };
    let bare = by_hand(|on| in_row(bare_resize(panel(on), true, ByHand::Tween)));
    assert_eq!(bare, RESIZE_BOTH_FRAME_OPS);
    let each_way = merged(&[
        (RESIZE_BOTH_FIRST_FRAME_OPS, 1),
        (bare + WIDTH_FRAME_OPS, MIDDLE_FRAMES),
        (RESIZE_BOTH_LAST_FRAME_OPS, 1),
    ]);
    let helper = |on| in_row(animated_size(panel(on)).duration_ms(TWEEN_MS));
    assert_eq!(turn_runs(helper), [each_way.clone(), each_way]);
}
