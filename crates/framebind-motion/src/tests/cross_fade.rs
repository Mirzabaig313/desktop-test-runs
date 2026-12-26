//! `cross_fade`: the swap, the two children's box, a third key, and reduce motion.

use framebind_core::{Direction, Env, LayoutStyle, Signal, signal};
use framebind_test::TestApp;

use super::{
    A, B, BLUE, C, CROSS_FADE_FRAMES, GREEN, Log, Panel, RED, after_helper, app_with, assert_close,
    boxes, opacity, paint_order, reachable,
};
use crate::cross_fade;

/// A `cross_fade` over the panels, starting at A, before the yellow box.
struct Faded {
    app: TestApp,
    key: Signal<Panel>,
    env: Env,
    log: Log,
}

impl Faded {
    fn new() -> Faded {
        Faded::along(Direction::Column)
    }

    fn along(direction: Direction) -> Faded {
        let log = Log::default();
        let panels = log.clone();
        let mut key = None;
        let layout = LayoutStyle {
            direction,
            ..LayoutStyle::default()
        };
        let (app, env) = app_with(layout, || {
            let shown = *key.insert(signal(A));
            cross_fade(move || shown.get(), move |panel| panels.view(panel))
        });
        let key = key.expect("built");
        Faded { app, key, env, log }
    }

    /// Sets the key, then draws `frames`.
    fn turn(&mut self, panel: Panel, frames: u32) {
        let key = self.key;
        self.app.update(|| key.set(panel));
        self.app.frames(frames);
    }

    /// The opacities panels A, B and C are drawn with.
    fn opacities(&self) -> [f32; 3] {
        [RED, GREEN, BLUE].map(|color| opacity(&self.app, color))
    }

    fn built(&self) -> Vec<&'static str> {
        self.log.built.borrow().clone()
    }
}

#[test]
fn the_stack_is_as_large_as_the_larger() {
    for (direction, size) in [
        (Direction::Column, [100.0, 50.0, 180.0]),
        (Direction::Row, [200.0, 100.0, 120.0]),
    ] {
        let along = |f: &Faded| match direction {
            Direction::Row => after_helper(&f.app).0,
            _ => after_helper(&f.app).1,
        };
        let mut f = Faded::along(direction);
        assert_close(along(&f), size[0]);
        f.turn(B, 8);
        assert_close(along(&f), size[0]);
        assert_close(boxes(&f.app, RED)[0].1[2], 200.0);
        f.app.settle();
        assert_close(along(&f), size[1]);
        f.turn(C, 8);
        assert_close(along(&f), size[2]);
        f.app.settle();
        assert_close(along(&f), size[2]);
    }
}

#[test]
fn both_children_start_at_one_corner() {
    let mut f = Faded::new();
    f.turn(B, 8);
    for color in [RED, GREEN] {
        let [x, y, ..] = boxes(&f.app, color)[0].1;
        assert_eq!((x, y), (0.0, 0.0));
    }
}

#[test]
fn cross_fade_swaps_on_a_key_change() {
    let mut f = Faded::new();
    assert_eq!(
        f.opacities(),
        [1.0, 0.0, 0.0],
        "the first child is there at once"
    );
    f.app.assert_at_rest();
    f.turn(B, 1);
    assert_eq!(f.opacities(), [1.0, 0.0, 0.0]);
    let mut last = 0.0;
    for _ in 2..CROSS_FADE_FRAMES {
        f.app.frame();
        let [a, b, _] = f.opacities();
        // The curve's end is flat: an 8-bit opacity reaches 1 some frames before the end.
        assert!(b > last || b == 1.0, "{b}");
        assert_close(a + b, 1.0);
        last = b;
    }
    f.app.frame();
    assert_eq!(f.opacities(), [0.0, 1.0, 0.0]);
    assert_eq!(f.built(), ["A", "B"]);
    f.app.assert_at_rest();
}

#[test]
fn the_default_fade_is_composes_tween() {
    let mut f = Faded::new();
    f.turn(B, 1);
    // 150 ms of 300 along cubic-bezier(0.4, 0, 0.2, 1), which is 0.775561 at the middle.
    f.app.frames(9);
    let [a, b, _] = f.opacities();
    assert_close(b, 0.775_561);
    assert_close(a, 1.0 - 0.775_561);
    f.app.frames(CROSS_FADE_FRAMES - 10);
    assert_eq!(f.opacities(), [0.0, 1.0, 0.0]);
    f.app.assert_at_rest();
}

#[test]
fn duration_sets_the_fade_length() {
    let mut key = None;
    let log = Log::default();
    let panels = log.clone();
    let (mut app, _) = app_with(LayoutStyle::default(), || {
        let shown = *key.insert(signal(A));
        cross_fade(move || shown.get(), move |panel| panels.view(panel)).duration_ms(100)
    });
    let key = key.expect("built");
    app.update(|| key.set(B));
    app.frames(6);
    assert!(opacity(&app, RED) > 0.0);
    app.frame();
    assert_eq!(opacity(&app, RED), 0.0);
}

#[test]
fn the_outgoing_child_is_reachable_until_faded() {
    let mut f = Faded::new();
    f.turn(B, CROSS_FADE_FRAMES - 1);
    assert!(reachable(&mut f.app, A) && reachable(&mut f.app, B));
    f.app.frame();
    assert!(!reachable(&mut f.app, A));
    assert!(reachable(&mut f.app, B));
}

#[test]
fn the_incoming_child_is_hit_first() {
    let mut f = Faded::new();
    f.turn(B, 8);
    // B covers 100 by 50 of A's 200 by 100.
    f.app.tap_at(50.0, 25.0);
    f.app.tap_at(150.0, 75.0);
    assert_eq!(*f.log.tapped.borrow(), ["B", "A"]);
}

#[test]
fn the_outgoing_child_keeps_focus_until_disposed() {
    let mut f = Faded::new();
    let (focus, panel) = (f.env.focus, f.log.newest.get());
    f.app.update(|| focus.set(panel));
    f.turn(B, CROSS_FADE_FRAMES - 1);
    assert_eq!(f.app.update(|| focus.get_untracked()), panel);
    f.app.frame();
    assert_eq!(f.app.update(|| focus.get_untracked()), None);
}

#[test]
fn a_third_key_drops_the_oldest() {
    let mut f = Faded::new();
    f.turn(B, 10);
    let [_, b, _] = f.opacities();
    f.turn(C, 2);
    let [a, now, c] = f.opacities();
    assert_eq!(a, 0.0);
    assert!(now < b && now > b - 0.1, "B fades out from where it was");
    assert!(c > 0.0 && c < 0.1);
    assert!(!reachable(&mut f.app, A));
    f.app.settle();
    assert_eq!(f.opacities(), [0.0, 0.0, 1.0]);
    assert_eq!(f.built(), ["A", "B", "C"]);
}

#[test]
fn a_returning_key_fades_back_in() {
    let mut f = Faded::new();
    f.turn(B, 10);
    let [a, b, _] = f.opacities();
    f.turn(A, 2);
    let [back, out, _] = f.opacities();
    assert!(back > a && back < a + 0.1, "A fades in from where it was");
    assert!(out < b && out > b - 0.1, "B fades out from where it was");
    f.app.settle();
    assert_eq!(f.opacities(), [1.0, 0.0, 0.0]);
    assert_eq!(f.built(), ["A", "B"]);
    assert_close(after_helper(&f.app).1, 100.0);
}

#[test]
fn the_same_key_rebuilds_nothing() {
    let mut f = Faded::new();
    f.turn(A, 0);
    f.app.assert_at_rest();
    assert_eq!(f.built(), ["A"]);
}

#[test]
fn a_removed_child_does_not_come_back() {
    let mut f = Faded::new();
    f.turn(B, CROSS_FADE_FRAMES);
    f.turn(A, CROSS_FADE_FRAMES);
    assert_eq!(f.built(), ["A", "B", "A"]);
    assert_eq!(f.opacities(), [1.0, 0.0, 0.0]);
}

#[test]
fn a_key_changed_twice_before_a_frame_settles() {
    let mut f = Faded::new();
    f.turn(B, 0);
    f.turn(C, 1);
    // B never showed, so it goes, and A is still there for C to fade in over.
    assert_eq!(f.opacities(), [1.0, 0.0, 0.0]);
    assert_eq!(f.built(), ["A", "B", "C"]);
    f.app.settle();
    assert_eq!(f.opacities(), [0.0, 0.0, 1.0]);
    f.app.assert_at_rest();
}

#[test]
fn a_returning_key_keeps_its_place() {
    let mut f = Faded::new();
    f.turn(B, 4);
    assert_eq!(paint_order(&f.app), "AB");
    f.turn(A, 1);
    assert_eq!(
        paint_order(&f.app),
        "AB",
        "A fades back in under B, as it was"
    );
    // B is still on top, so it takes the tap that both cover.
    f.app.tap_at(50.0, 25.0);
    assert_eq!(*f.log.tapped.borrow(), ["B"]);
}

#[test]
fn a_key_that_returns_and_a_new_one_leave_two_children() {
    let mut f = Faded::new();
    f.turn(B, 4);
    f.turn(A, 1);
    f.turn(C, 1);
    // A was the one fading in, so B, which was fading out, is the one that goes.
    let [a, b, c] = f.opacities();
    assert!(a > 0.0 && c > 0.0, "A fades out and C fades in");
    assert_eq!(b, 0.0);
    assert!(!reachable(&mut f.app, B));
    f.app.settle();
    assert_eq!(f.opacities(), [0.0, 0.0, 1.0]);
    assert_eq!(f.built(), ["A", "B", "C"]);
}

#[test]
fn a_change_undone_before_a_frame_rests() {
    let mut f = Faded::new();
    f.turn(B, 0);
    // The frame that draws the change; then A has nothing to move.
    f.turn(A, 1);
    assert_eq!(f.opacities(), [1.0, 0.0, 0.0]);
    f.app.assert_at_rest();
}

#[test]
fn a_zero_duration_swaps_at_once() {
    let log = Log::default();
    let panels = log.clone();
    let mut key = None;
    let (mut app, _) = app_with(LayoutStyle::default(), || {
        let shown = *key.insert(signal(A));
        cross_fade(move || shown.get(), move |panel| panels.view(panel)).duration_ms(0)
    });
    let key = key.expect("built");
    app.update(|| key.set(B));
    app.frame();
    assert_eq!((opacity(&app, RED), opacity(&app, GREEN)), (0.0, 1.0));
    app.assert_at_rest();
}

#[test]
fn reduce_motion_swaps_at_once() {
    let mut f = Faded::new();
    let choice = f.env.reduce_motion_override;
    f.app.update(|| choice.set(Some(true)));
    f.app.settle();
    f.turn(B, 1);
    assert_eq!(f.opacities(), [0.0, 1.0, 0.0]);
    assert_close(after_helper(&f.app).1, 50.0);
    f.app.assert_at_rest();
}

#[test]
fn reduce_motion_ends_a_running_cross_fade() {
    let mut f = Faded::new();
    f.turn(B, 5);
    let choice = f.env.reduce_motion_override;
    f.app.update(|| choice.set(Some(true)));
    f.app.frame();
    assert_eq!(f.opacities(), [0.0, 1.0, 0.0]);
    f.app.assert_at_rest();
}

#[test]
fn a_settled_cross_fade_wants_no_frame() {
    let mut f = Faded::new();
    f.app.assert_steady();
    f.turn(B, CROSS_FADE_FRAMES);
    f.app.assert_at_rest();
    f.app.assert_steady();
}
