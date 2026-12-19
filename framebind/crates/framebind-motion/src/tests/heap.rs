//! What a frame of each motion costs in heap operations (rule 11 allows a moving value its
//! signal write; at rest a frame costs none, which `assert_steady` checks in the other files).
//!
//! A motion is warmed by one whole run first, then pinned as runs of (heap operations, frames).
//! Each helper is held against the same motion bound by hand, so a pin says what the helper adds.
//! The first and the last frame also hold what the test's panel costs to place and to dispose.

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

/// A frame that moves one opacity, by hand or in a helper: the clock's list of the values to
/// write and the signal write. The rerun of the visual binding touches no heap, as every effect
/// rerun that reads what its last run read (the runtime keeps its lists' room; each count here
/// was recorded again on 2026-12-17 for that).
const FADE_FRAME_OPS: u64 = 2;
/// What a leaving child adds to a frame: the effect that looks whether it has gone, which
/// reruns off the heap.
const EXIT_CHECK_OPS: u64 = 0;
/// A frame that moves an opacity, a height and the child in it by hand: the signal writes, the
/// layout pass and the look at the frame signal the child's height is read from. The reruns of
/// the layout and the transform binding touch no heap.
const EXPAND_FRAME_OPS: u64 = 20;
/// What the effect that looks whether the child is shown whole, or gone, adds to a frame: none,
/// it reruns off the heap.
const EXPAND_CHECK_OPS: u64 = 0;
/// What the effect that ends a spring near its target adds to a frame, for each value that
/// moves: none, it reruns off the heap.
const SETTLE_CHECK_OPS: u64 = 0;
/// A frame that moves two opacities by hand.
const TWO_FADES_FRAME_OPS: u64 = 2;
/// A frame that moves the height of a box by hand, and one that moves its width too.
const RESIZE_FRAME_OPS: u64 = 20;
const RESIZE_BOTH_FRAME_OPS: u64 = 32;
/// What `animated_size` adds to a frame that moves its width: the layout of the boxes that keep
/// the child's width its own (the effect that looks whether it has arrived reruns off the heap).
const WIDTH_FRAME_OPS: u64 = 12;

/// The frame that shows a new child at opacity 0.
const SHOW_FIRST_FRAME_OPS: u64 = 21;
/// The frame that places a new child at height 0.
const EXPAND_FIRST_FRAME_OPS: u64 = 31;
/// The last frame of a grown child: the height is the child's own again.
const EXPAND_LAST_FRAME_OPS: u64 = 40;
/// The first frame of a shrink: the child is held at its whole height.
const SHRINK_FIRST_FRAME_OPS: u64 = 26;
/// The frame that disposes the panel after a fade.
const HIDE_LAST_FRAME_OPS: u64 = 40;
/// The frame that disposes the panel after a fade and a shrink.
const SHRINK_LAST_FRAME_OPS: u64 = 50;
/// The frame that lays the new child out over the old one.
const SWAP_FIRST_FRAME_OPS: u64 = 48;
/// The frame that disposes the old child.
const SWAP_LAST_FRAME_OPS: u64 = 109;
/// The frame that finds a child's new height and starts the box on its way.
const RESIZE_FIRST_FRAME_OPS: u64 = 46;
/// The same with a new width: the child is laid out in a box with no width, then in one that
/// moves.
const RESIZE_BOTH_FIRST_FRAME_OPS: u64 = 140;
/// The last frame of a width: it is let go.
const RESIZE_BOTH_LAST_FRAME_OPS: u64 = 80;

/// The last frame of a spring that shows a child: it ends 0.01 from its target.
const SPRING_SHOW_LAST_FRAME_OPS: u64 = 2;
/// The frame that disposes the panel after a spring.
const SPRING_HIDE_LAST_FRAME_OPS: u64 = 41;
/// The frame that places a new child at height 0, on a spring.
const SPRING_EXPAND_FIRST_FRAME_OPS: u64 = 31;
/// The frame that ends the fade of a spring whose height is still on its way.
const SPRING_FADE_ENDS_OPS: u64 = 20;
/// A frame that moves the height alone, after the fade.
const SPRING_HEIGHT_FRAME_OPS: u64 = 20;
/// The last frame of a spring that grows a child.
const SPRING_EXPAND_LAST_FRAME_OPS: u64 = 40;
/// The frame that disposes the panel after a spring that shrinks it.
const SPRING_SHRINK_LAST_FRAME_OPS: u64 = 51;
/// The first and the last frame of a box's height on a spring.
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
            ByHand::Tween => tween(target, Tween::new(TWEEN_MS as f32, Easing::FastOutSlowIn)),
            ByHand::Spring => spring(target, SpringConfig::new(400.0, 1.0)),
        }
    }
}

/// The frames of a motion between its first and its last.
const MIDDLE_FRAMES: u32 = TWEEN_FRAMES - 2;
/// The same for a spring that fades a child.
const SPRING_MIDDLE_FRAMES: u32 = SPRING_FRAMES - 2;
/// The frames between the end of a spring's fade and the last of its height, 100 dp.
const SPRING_HEIGHT_FRAMES: u32 = SIZE_SPRING_FRAMES - SPRING_FRAMES - 1;
/// The frames of a spring that moves a box by 80 dp between its first and its last: less far to
/// go than 100 dp, so one fewer.
const SPRING_RESIZE_MIDDLE_FRAMES: u32 = SIZE_SPRING_FRAMES - 3;

/// Draws `frames` frames of a motion and gives their heap operations as runs of equal frames. A
/// motion that must be over by then is checked to be at rest.
fn runs(app: &mut TestApp, frames: u32, over: bool) -> Vec<(u64, u32)> {
    let mut runs: Vec<(u64, u32)> = Vec::new();
    for _ in 0..frames {
        let (drawn, ops) = count(|| app.frame());
        assert!(drawn, "the motion asks for the frame: {runs:?}");
        match runs.last_mut() {
            Some((last, frames)) if *last == ops => *frames += 1,
            _ => runs.push((ops, 1)),
        }
    }
    if over {
        app.assert_at_rest();
    }
    runs
}

/// The runs `phases` make: phases of equal counts next to each other read as one run, as
/// [`runs`] counts them (since 2026-12-18 most of a motion's frames cost the same).
fn merged(phases: &[(u64, u32)]) -> Vec<(u64, u32)> {
    let mut out: Vec<(u64, u32)> = Vec::new();
    for &(ops, frames) in phases {
        match out.last_mut() {
            Some((last, n)) if *last == ops => *n += frames,
            _ => out.push((ops, frames)),
        }
    }
    out
}

/// Draws frames until one draws nothing and gives their heap operations as runs of equal frames.
fn runs_to_rest(app: &mut TestApp) -> Vec<(u64, u32)> {
    let mut runs: Vec<(u64, u32)> = Vec::new();
    loop {
        let (drawn, ops) = count(|| app.frame());
        if !drawn {
            return runs;
        }
        match runs.last_mut() {
            Some((last, frames)) if *last == ops => *frames += 1,
            _ => runs.push((ops, 1)),
        }
        assert!(
            runs.iter().map(|r| r.1).sum::<u32>() < 60,
            "it does not come to rest"
        );
    }
}

/// The runs of a motion to true and of one back to false in `helper`, warm.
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

/// What a motion bound by hand costs in each of its moving frames, all after its first.
fn by_hand<V: View>(helper: impl FnOnce(Signal<bool>) -> V) -> u64 {
    let [there, back] = turn_runs(helper);
    assert_eq!(there, back);
    assert_eq!((there.len(), there[0].1), (2, 1), "{there:?}");
    there[1].0
}

/// [`by_hand`] for Compose's spring, over the frames of the default fade; a bare spring runs on
/// after them.
fn spring_by_hand<V: View>(helper: impl FnOnce(Signal<bool>) -> V) -> u64 {
    let [there, back] = turn_runs_of(helper, |app| runs(app, SPRING_FRAMES, false));
    let ((ops, frames), (back_ops, _)) = (there[there.len() - 1], back[back.len() - 1]);
    assert_eq!((ops, frames), (back_ops, SPRING_FRAMES - 1));
    ops
}

/// A panel in a box whose opacity moves by hand between `ends`.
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

/// [`bare_fade`] in from 0 with the box's height moving too, its bottom edge first.
fn bare_expand(on: Signal<bool>, motion: ByHand) -> impl View {
    let panel = Log::default().view(A);
    move |cx: &mut BuildCx| -> ElementId {
        let at = motion.follow(move || if on.get() { 1.0 } else { 0.0 });
        let slot = cx.element();
        cx.bind_visual(slot, move || Visual::default().opacity(at.get()).clip(true));
        let panel = panel.build(cx);
        // Read from the layout, as a height nobody wrote down has to be.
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

/// `child` in a box that moves by hand to its height, and with `width` to its width too.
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

/// Two boxes with a bare tween each, one fading in as the other fades out.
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

/// `view` in a row, whose children keep their own width.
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

/// Each moving frame lays out once and writes one signal a side, as the same box by hand does.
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
