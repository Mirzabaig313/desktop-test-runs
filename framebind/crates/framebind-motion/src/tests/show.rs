//! `animated_show`: the fade, the height, the exit's child, and reduce motion.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, Easing, Edges, ElementId, Env, Key, KeyEvent, LayoutStyle, Modifiers,
    Position, Signal, View, signal,
};
use framebind_test::{Finder, TestApp};

use super::{
    A, Log, RED, SIZE_SPRING_FRAMES, SPRING_FRAMES, TWEEN_FRAMES, TWEEN_MS, after_helper, app_with,
    assert_close, boxes, fixed_box, opacity, reachable,
};
use crate::{AnimatedShow, animated_show};

/// Panel A in an `animated_show` with `options`, above the yellow box.
struct Shown {
    app: TestApp,
    on: Signal<bool>,
    /// The panel's width and height.
    size: Signal<(u32, u32)>,
    env: Env,
    log: Log,
}

impl Shown {
    fn new(start: bool, options: impl FnOnce(AnimatedShow) -> AnimatedShow) -> Shown {
        Shown::in_layout(start, LayoutStyle::default(), options)
    }

    fn in_layout(
        start: bool,
        layout: LayoutStyle,
        options: impl FnOnce(AnimatedShow) -> AnimatedShow,
    ) -> Shown {
        let log = Log::default();
        let panels = log.clone();
        let mut made = None;
        let (app, env) = app_with(layout, || {
            let (on, size) = *made.insert((signal(start), signal((A.width, A.height))));
            let panel = move || panels.resizable(A, move || size.get());
            options(animated_show(move || on.get(), panel))
        });
        let (on, size) = made.expect("built");
        Shown {
            app,
            on,
            size,
            env,
            log,
        }
    }

    /// Sets the condition, then draws `frames`.
    fn turn(&mut self, on: bool, frames: u32) {
        let signal = self.on;
        self.app.update(|| signal.set(on));
        self.app.frames(frames);
    }

    /// Sets the panel's size, then draws `frames`.
    fn resize(&mut self, size: (u32, u32), frames: u32) {
        let signal = self.size;
        self.app.update(|| signal.set(size));
        self.app.frames(frames);
    }

    fn opacity(&self) -> f32 {
        opacity(&self.app, RED)
    }

    /// The helper's height in dp.
    fn height(&self) -> f32 {
        after_helper(&self.app).1
    }

    /// The top and the height of the panel as drawn, whole, before the clip.
    fn panel(&self) -> (f32, f32) {
        let [_, y, _, h] = boxes(&self.app, RED)[0].1;
        (y, h)
    }
}

/// A tween of [`TWEEN_MS`] along a straight line, for the tests that count frames.
fn linear(show: AnimatedShow) -> AnimatedShow {
    show.easing(Easing::Linear).duration_ms(TWEEN_MS)
}

/// [`linear`] with the opacity alone, for the tests of the fade.
fn fade_only(show: AnimatedShow) -> AnimatedShow {
    linear(show).expand(false)
}

#[test]
fn showing_fades_the_child_in() {
    let mut s = Shown::new(false, fade_only);
    assert_eq!(s.height(), 0.0, "an absent child takes no space");
    s.turn(true, 1);
    assert_eq!((s.opacity(), s.height()), (0.0, 100.0), "built at once");
    let mut last = 0.0;
    for n in 2..=TWEEN_FRAMES {
        assert!(s.app.frame());
        assert!(s.opacity() > last, "frame {n}");
        last = s.opacity();
    }
    assert_eq!(last, 1.0);
    assert_eq!(*s.log.built.borrow(), ["A"]);
}

/// Draws frames until one draws nothing, and gives how many were drawn.
fn frames_until_rest(s: &mut Shown) -> u32 {
    let mut drawn = 0;
    while s.app.frame() {
        drawn += 1;
        assert!(drawn < 80, "it does not come to rest");
    }
    drawn
}

#[test]
fn the_default_fade_is_composes_spring() {
    let mut s = Shown::new(false, |show| show.expand(false));
    s.turn(true, 1);
    assert_eq!(s.opacity(), 0.0);
    // 150 ms of a critically damped spring of stiffness 400: 1 - (1 + 20 t) e^(-20 t).
    s.app.frames(9);
    assert_close(s.opacity(), 0.800_85);
    // Within 0.01 of its end at 332 ms, which is where Compose ends it.
    assert_eq!(10 + frames_until_rest(&mut s), SPRING_FRAMES);
    assert_eq!(s.opacity(), 1.0);
}

#[test]
fn the_default_fade_out_ends_as_composes() {
    let mut s = Shown::new(true, |show| show.expand(false));
    s.turn(false, 1);
    assert_eq!((s.opacity(), s.height()), (1.0, 100.0));
    s.app.frames(SPRING_FRAMES - 2);
    assert!(reachable(&mut s.app, A), "one frame before the end");
    assert_eq!(
        frames_until_rest(&mut s),
        1,
        "the child goes with its last frame"
    );
    assert!(!reachable(&mut s.app, A));
    assert_eq!((s.opacity(), s.height()), (0.0, 0.0));
}

#[test]
fn the_default_size_is_composes_spring() {
    let mut s = Shown::new(false, |show| show);
    s.turn(true, 1);
    assert_eq!((s.opacity(), s.height()), (0.0, 0.0));
    s.app.frames(9);
    assert_close(s.opacity(), 0.800_85);
    assert_close(s.height(), 80.085);
    // It ends 1 px from its size, later than the fade ends 0.01 from 1.
    assert_eq!(10 + frames_until_rest(&mut s), SIZE_SPRING_FRAMES);
    assert_eq!((s.opacity(), s.height()), (1.0, 100.0));
    s.turn(false, 1);
    assert_eq!(1 + frames_until_rest(&mut s), SIZE_SPRING_FRAMES);
    assert_eq!((s.opacity(), s.height()), (0.0, 0.0));
}

#[test]
fn an_undone_default_motion_rests() {
    for start in [false, true] {
        let mut s = Shown::new(start, |show| show);
        s.turn(!start, 0);
        s.turn(start, 1);
        s.app.assert_at_rest();
        assert_eq!(s.opacity(), if start { 1.0 } else { 0.0 });
    }
}

#[test]
fn a_default_motion_turned_round_keeps_its_speed() {
    let mut s = Shown::new(true, |show| show);
    s.turn(false, 9);
    let (before, height) = (s.opacity(), s.height());
    assert_close(before, 0.255);
    // The spring keeps its velocity: one frame after the turn it is still going down, where a
    // tween would already be going up.
    s.turn(true, 1);
    assert!(
        s.opacity() < before,
        "{} is not below {before}",
        s.opacity()
    );
    assert!(s.height() < height);
    s.app.settle();
    assert_eq!((s.opacity(), s.height()), (1.0, 100.0));
    assert_eq!(*s.log.built.borrow(), ["A"]);
}

#[test]
fn a_default_hiding_child_takes_taps() {
    let mut s = Shown::new(true, |show| show);
    s.turn(false, 8);
    s.app.tap(&Finder::label("A"));
    s.app.accessibility_click(&Finder::label("A"));
    assert_eq!(*s.log.tapped.borrow(), ["A", "A"]);
}

#[test]
fn a_default_hiding_child_keeps_focus() {
    let mut s = Shown::new(true, |show| show);
    let (focus, panel) = (s.env.focus, s.log.newest.get());
    s.app.update(|| focus.set(panel));
    // The box is still on its way after the fade, and the child goes with the later of the two.
    s.turn(false, SIZE_SPRING_FRAMES - 1);
    assert_eq!(s.opacity(), 0.0);
    assert_eq!(s.app.update(|| focus.get_untracked()), panel);
    s.app.frame();
    assert_eq!(s.app.update(|| focus.get_untracked()), None);
    assert!(!reachable(&mut s.app, A));
}

#[test]
fn an_app_duration_or_curve_makes_the_motion_a_tween() {
    // 300 ms is Compose's own length for a tween.
    let mut s = Shown::new(false, |show| show.easing(Easing::Linear));
    s.turn(true, 10);
    assert_close(s.opacity(), 9.0 / 18.0);
    let mut s = Shown::new(false, |show| show.duration_ms(500));
    s.turn(true, 16);
    assert_close(s.opacity(), Easing::FastOutSlowIn.ease(15.0 / 30.0));
}

#[test]
fn duration_and_easing_shape_the_fade() {
    // Frame 16 shows 250 ms: half of 500.
    let mut s = Shown::new(false, |show| fade_only(show).duration_ms(500));
    s.turn(true, TWEEN_FRAMES);
    assert_close(s.opacity(), 0.5);
    let mut s = Shown::new(false, |show| show.easing(Easing::EaseOut).duration_ms(500));
    s.turn(true, TWEEN_FRAMES);
    assert_close(s.opacity(), 0.875);
}

#[test]
fn a_child_shown_at_start_does_not_fade() {
    let mut s = Shown::new(true, |show| show);
    assert_eq!((s.opacity(), s.height()), (1.0, 100.0));
    s.app.assert_at_rest();
}

#[test]
fn hiding_keeps_the_child_until_the_fade_ends() {
    let mut s = Shown::new(true, fade_only);
    s.turn(false, 1);
    assert_eq!((s.opacity(), s.height()), (1.0, 100.0));
    s.app.frames(TWEEN_FRAMES - 2);
    assert_close(s.opacity(), 1.0 / 15.0);
    assert_eq!(s.height(), 100.0, "the child keeps its space");
    s.app.frame();
    assert_eq!((s.opacity(), s.height()), (0.0, 0.0), "gone with its space");
    s.app.assert_at_rest();
}

#[test]
fn a_stalled_frame_does_not_cut_the_fade() {
    let mut s = Shown::new(true, fade_only);
    s.turn(false, 1);
    // One frame moves an animation by 64 ms at most, whatever time passed.
    s.app.advance_ms(400);
    s.app.frame();
    assert_close(s.opacity(), 1.0 - 64.0 / 250.0);
    s.app.settle();
    assert!(!reachable(&mut s.app, A));
}

#[test]
fn a_hiding_child_is_reachable_until_faded() {
    let mut s = Shown::new(true, fade_only);
    s.turn(false, TWEEN_FRAMES - 1);
    assert!(s.opacity() > 0.0);
    s.app.accessibility_click(&Finder::label("A"));
    assert_eq!(*s.log.tapped.borrow(), ["A"], "a service's click runs");
    s.app.frame();
    assert!(!reachable(&mut s.app, A));
}

#[test]
fn a_hiding_child_still_takes_a_tap() {
    let mut s = Shown::new(true, fade_only);
    s.turn(false, 8);
    s.app.tap(&Finder::label("A"));
    assert_eq!(*s.log.tapped.borrow(), ["A"]);
}

#[test]
fn a_hiding_child_keeps_focus_until_disposed() {
    let mut s = Shown::new(true, fade_only);
    let (focus, panel) = (s.env.focus, s.log.newest.get());
    s.app.update(|| focus.set(panel));
    s.turn(false, TWEEN_FRAMES - 1);
    assert_eq!(s.app.update(|| focus.get_untracked()), panel);
    s.app.frame();
    assert_eq!(s.app.update(|| focus.get_untracked()), None);
}

#[test]
fn tab_reaches_a_hiding_child() {
    let mut s = Shown::new(true, fade_only);
    s.turn(false, 8);
    let tab = KeyEvent::new(Key::Tab, Modifiers::default());
    s.app.app_mut().key_event(tab);
    let focus = s.env.focus;
    assert_eq!(s.app.update(|| focus.get_untracked()), s.log.newest.get());
}

#[test]
fn showing_during_a_hide_reverses_with_one_child() {
    let mut s = Shown::new(true, linear);
    s.turn(false, 9);
    let (before, height) = (s.opacity(), s.height());
    assert!(before > 0.3 && before < 0.6, "{before}");
    // The clock already runs, so the first frame moves: one of the 15 steps to the end.
    s.turn(true, 1);
    assert_close(s.opacity(), before + (1.0 - before) / 15.0);
    assert_close(s.height(), height + (100.0 - height) / 15.0);
    s.app.settle();
    assert_eq!((s.opacity(), s.height()), (1.0, 100.0));
    assert_eq!(*s.log.built.borrow(), ["A"]);
}

#[test]
fn a_shown_again_child_is_built_again() {
    let mut s = Shown::new(true, linear);
    s.turn(false, TWEEN_FRAMES);
    s.turn(true, TWEEN_FRAMES);
    assert_eq!((s.opacity(), s.height()), (1.0, 100.0));
    assert_eq!(*s.log.built.borrow(), ["A", "A"]);
}

#[test]
fn expand_grows_the_height_from_zero() {
    let mut s = Shown::new(false, linear);
    s.turn(true, 1);
    assert_eq!(s.height(), 0.0);
    for n in 1..=15_u8 {
        s.app.frame();
        let at = f32::from(n) / 15.0;
        assert_close(s.height(), 100.0 * at);
        assert_close(s.opacity(), at);
        // Whole, its bottom edge at the bottom of the box.
        assert_close(s.panel().0, s.height() - 100.0);
        assert_close(s.panel().1, 100.0);
    }
    s.app.assert_at_rest();
}

#[test]
fn expand_shrinks_the_height_to_zero() {
    let mut s = Shown::new(true, linear);
    s.turn(false, 1);
    for n in 1..=15_u8 {
        s.app.frame();
        assert_close(s.height(), 100.0 - 100.0 * f32::from(n) / 15.0);
    }
    assert_eq!(s.height(), 0.0);
    assert!(!reachable(&mut s.app, A));
}

#[test]
fn expand_clips_the_child_to_the_height() {
    let top = LayoutStyle {
        padding: Edges {
            top: 60.0,
            ..Edges::ZERO
        },
        ..LayoutStyle::default()
    };
    let mut s = Shown::in_layout(true, top, linear);
    s.turn(false, 11);
    let height = s.height() - 60.0;
    assert!(height > 10.0 && height < 50.0, "{height}");
    // The child is whole, so its upper part lies above the box.
    assert_close(s.panel().0, 60.0 + height - 100.0);
    s.app.tap_at(5.0, 50.0);
    assert!(s.log.tapped.borrow().is_empty(), "above the clip");
    s.app.tap_at(5.0, 65.0);
    assert_eq!(*s.log.tapped.borrow(), ["A"]);
}

#[test]
fn the_bottom_edge_shows_first() {
    let mut s = Shown::new(false, linear);
    s.turn(true, 7);
    assert_close(s.height(), 40.0);
    assert_close(s.panel().0, -60.0);
    // Found where it is drawn: the tap lands in the part that shows.
    let found = s.app.node(&Finder::label("A")).bounds_dp;
    assert_close(found.y0 as f32, 0.0);
    assert_close(found.y1 as f32, 40.0);
    s.app.tap(&Finder::label("A"));
    assert_eq!(*s.log.tapped.borrow(), ["A"]);
}

#[test]
fn a_low_childs_space_stays_gone() {
    // 8 dp are 22 px: the box ends before the fade does, and the child is not there again.
    let mut s = Shown::new(true, |show| show);
    s.resize((100, 8), 1);
    s.turn(false, SPRING_FRAMES - 1);
    assert_eq!(s.height(), 0.0);
    s.app.frame();
    assert_eq!((s.opacity(), s.height()), (0.0, 0.0));
    s.app.assert_at_rest();
}

#[test]
fn a_shown_child_changes_its_height_at_once() {
    let mut s = Shown::new(true, |show| show);
    for height in [160, 30] {
        s.resize((100, height), 1);
        assert_eq!(s.height(), height as f32);
        s.app.assert_at_rest();
    }
    // After a motion too.
    s.turn(false, SIZE_SPRING_FRAMES);
    s.turn(true, SIZE_SPRING_FRAMES);
    s.resize((100, 70), 1);
    assert_eq!(s.height(), 70.0);
    s.app.assert_at_rest();
}

#[test]
fn a_child_that_grows_as_it_shows_retargets() {
    let mut s = Shown::new(false, linear);
    s.turn(true, 6);
    s.resize((100, 190), 1);
    assert_close(s.height(), 40.0);
    s.app.frame();
    assert_close(s.height(), 50.0);
    s.app.settle();
    assert_eq!((s.height(), s.panel()), (190.0, (0.0, 190.0)));
}

/// The default motion, one with no length, and the default with reduce motion on.
const WAYS: [(Option<u32>, bool); 3] = [(None, false), (Some(0), false), (None, true)];

fn timed(show: AnimatedShow, duration_ms: Option<u32>) -> AnimatedShow {
    match duration_ms {
        Some(duration_ms) => show.duration_ms(duration_ms),
        None => show,
    }
}

/// An absolutely placed child has no height in the flow and is drawn over what follows it.
#[test]
fn a_child_out_of_the_flow_shows() {
    for (duration_ms, reduce) in WAYS {
        let (mut on, tapped) = (None, Rc::new(Cell::new(0)));
        let taps = Rc::clone(&tapped);
        let (mut app, env) = app_with(LayoutStyle::default(), || {
            let on = *on.insert(signal(false));
            let badge = move || {
                let taps = Rc::clone(&taps);
                move |cx: &mut BuildCx| -> ElementId {
                    let e = fixed_box(cx, RED, 0, 0);
                    cx.bind_layout(e, || LayoutStyle {
                        position: Position::Absolute,
                        width: Dimension::Dp(80.0),
                        height: Dimension::Dp(40.0),
                        ..LayoutStyle::default()
                    });
                    cx.on_tap(e, move || taps.set(taps.get() + 1));
                    e
                }
            };
            timed(animated_show(move || on.get(), badge), duration_ms)
        });
        let (on, choice) = (on.expect("built"), env.reduce_motion_override);
        app.update(|| {
            choice.set(Some(reduce));
            on.set(true);
        });
        app.settle();
        assert_eq!(opacity(&app, RED), 1.0, "{duration_ms:?} {reduce}");
        app.tap_at(40.0, 30.0);
        assert_eq!(tapped.get(), 1, "{duration_ms:?} {reduce}");
        app.settle();
        app.assert_at_rest();
        for (shows, end) in [(false, 0.0), (true, 1.0), (false, 0.0)] {
            app.update(|| on.set(shows));
            app.frames(5);
            let there = opacity(&app, RED);
            let fades = duration_ms.is_none() && !reduce;
            assert_eq!(fades, there > 0.0 && there < 1.0, "it fades both ways");
            app.settle();
            assert_eq!(opacity(&app, RED), end);
        }
    }
}

#[test]
fn an_empty_child_filled_later_grows_at_once() {
    for (duration_ms, reduce) in WAYS {
        let mut s = Shown::new(false, |show| timed(show, duration_ms));
        let choice = s.env.reduce_motion_override;
        s.app.update(|| choice.set(Some(reduce)));
        s.resize((100, 0), 0);
        s.turn(true, 1);
        s.app.settle();
        assert_eq!(s.height(), 0.0);
        s.resize((100, 70), 1);
        assert_eq!(s.height(), 70.0, "{duration_ms:?} {reduce}");
        s.app.assert_at_rest();
    }
}

#[test]
fn a_child_after_an_empty_one_grows() {
    let mut s = Shown::new(false, linear);
    s.resize((100, 0), 0);
    s.turn(true, 20);
    s.turn(false, 20);
    s.resize((100, 150), 0);
    s.turn(true, 1);
    assert_eq!(s.height(), 0.0);
    s.app.frame();
    assert_close(s.height(), 10.0);
}

/// A child its parent had shrunk leaves as it was shown, and does not jump to its whole height.
#[test]
fn a_shrunk_child_leaves_at_its_height() {
    let low = LayoutStyle {
        max_height: Dimension::Dp(60.0),
        ..LayoutStyle::default()
    };
    let (mut on, seen) = (None, Rc::new(Cell::new(None)));
    let given = Rc::clone(&seen);
    let (mut app, _) = app_with(low, || {
        let on = *on.insert(signal(true));
        let tall = move || tall_child(Rc::clone(&given));
        linear(animated_show(move || on.get(), tall))
    });
    let (on, child) = (on.expect("built"), seen.get().expect("built"));
    app.update(|| on.set(false));
    for n in 0..15_u8 {
        app.frame();
        assert_eq!(app.app().layout_of(child).expect("alive").h, 50.0);
        let [_, y, _, _] = boxes(&app, RED)[0].1;
        assert_close(y, -50.0 * f32::from(n) / 15.0);
    }
}

/// A child 200 dp high that shrinks when its parent is lower.
fn tall_child(given: Rc<Cell<Option<ElementId>>>) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let e = fixed_box(cx, RED, 0, 0);
        cx.bind_layout(e, || LayoutStyle {
            height: Dimension::Dp(200.0),
            ..LayoutStyle::default()
        });
        given.set(Some(e));
        e
    }
}

#[test]
fn without_expand_the_height_stays() {
    let mut s = Shown::new(false, |show| show.expand(false));
    s.turn(true, 1);
    assert_eq!(s.height(), 100.0);
    s.app.settle();
    s.turn(false, 5);
    assert_eq!((s.height(), s.panel()), (100.0, (0.0, 100.0)));
}

/// At rest a child in a parent that is too low shrinks, as a child with no helper does.
#[test]
fn a_shown_child_shrinks_with_its_parent() {
    let low = LayoutStyle {
        max_height: Dimension::Dp(60.0),
        ..LayoutStyle::default()
    };
    let mut heights = Vec::new();
    for start in [true, false] {
        let mut on = None;
        let seen: Rc<Cell<Option<ElementId>>> = Rc::default();
        let given = Rc::clone(&seen);
        let (mut app, _) = app_with(low, || {
            let on = *on.insert(signal(start));
            animated_show(move || on.get(), move || tall_child(Rc::clone(&given)))
        });
        let on = on.expect("built");
        app.update(|| on.set(true));
        app.settle();
        let child = seen.get().expect("built");
        heights.push(app.app().layout_of(child).expect("alive").h);
    }
    assert_eq!(heights, [50.0, 50.0], "60 less the yellow box");
}

#[test]
fn expand_without_fade_stays_opaque() {
    let mut s = Shown::new(true, |show| linear(show).fade(false));
    s.turn(false, 9);
    assert_eq!(s.opacity(), 1.0);
    assert!(s.height() < 50.0);
    s.app.settle();
    assert_eq!((s.opacity(), s.height()), (0.0, 0.0));
}

#[test]
fn without_fade_or_expand_it_switches_at_once() {
    let mut s = Shown::new(false, |show| show.fade(false).expand(false));
    s.turn(true, 1);
    assert_eq!((s.opacity(), s.height()), (1.0, 100.0));
    s.app.assert_at_rest();
    s.turn(false, 1);
    assert_eq!((s.opacity(), s.height()), (0.0, 0.0));
    s.app.assert_at_rest();
}

#[test]
fn a_zero_duration_switches_at_once() {
    let mut s = Shown::new(false, |show| show.duration_ms(0));
    s.turn(true, 1);
    assert_eq!((s.opacity(), s.height()), (1.0, 100.0));
    s.turn(false, 1);
    assert_eq!((s.opacity(), s.height()), (0.0, 0.0));
    s.app.assert_at_rest();
}

#[test]
fn a_hidden_child_takes_no_gap() {
    let gap = LayoutStyle {
        gap: 12.0,
        ..LayoutStyle::default()
    };
    let mut s = Shown::in_layout(false, gap, linear);
    assert_eq!(s.height(), 0.0);
    s.turn(true, TWEEN_FRAMES);
    assert_eq!(s.height(), 112.0);
}

#[test]
fn reduce_motion_shows_and_hides_at_once() {
    let mut s = Shown::new(false, |show| show);
    let choice = s.env.reduce_motion_override;
    s.app.update(|| choice.set(Some(true)));
    s.app.settle();
    s.turn(true, 1);
    assert_eq!((s.opacity(), s.height()), (1.0, 100.0));
    s.app.assert_at_rest();
    s.turn(false, 1);
    assert_eq!((s.opacity(), s.height()), (0.0, 0.0));
    s.app.assert_at_rest();
}

#[test]
fn reduce_motion_ends_a_running_fade() {
    let mut s = Shown::new(true, linear);
    s.turn(false, 5);
    let choice = s.env.reduce_motion_override;
    s.app.update(|| choice.set(Some(true)));
    s.app.frame();
    assert_eq!(s.opacity(), 0.0);
    s.app.assert_at_rest();
}

#[test]
fn a_hide_undone_before_a_frame_rests() {
    let mut s = Shown::new(true, fade_only);
    s.turn(false, 0);
    s.turn(true, 0);
    s.app.assert_at_rest();
    assert_eq!((s.opacity(), s.height()), (1.0, 100.0));
}

#[test]
fn expand_without_fade_stays_reachable_until_gone() {
    let mut s = Shown::new(true, |show| linear(show).fade(false));
    s.turn(false, 9);
    assert_eq!(s.opacity(), 1.0);
    assert!(
        reachable(&mut s.app, A),
        "nothing faded, so it is still there"
    );
    s.app.settle();
    assert!(!reachable(&mut s.app, A));
}

#[test]
fn a_show_undone_before_a_frame_rests() {
    let mut s = Shown::new(false, linear);
    s.turn(true, 0);
    s.turn(false, 1);
    assert_eq!((s.opacity(), s.height()), (0.0, 0.0));
    s.app.assert_at_rest();
}

#[test]
fn animated_show_at_rest_wants_no_frame() {
    for start in [false, true] {
        let mut s = Shown::new(start, |show| show);
        s.app.assert_steady();
    }
}

#[test]
fn a_finished_fade_wants_no_frame() {
    let mut s = Shown::new(false, |show| show);
    for on in [true, false, true] {
        s.turn(on, SIZE_SPRING_FRAMES);
        s.app.assert_at_rest();
        s.app.assert_steady();
    }
}
