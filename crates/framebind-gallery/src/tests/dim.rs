//! The heap operations of S7's push on the Pixel 6 at 60 Hz, and that no frame is asked for once
//! the push has settled: the baseline the navigator's dim keeps whichever way it is drawn.

use std::cell::Cell;
use std::rc::Rc;

use framebind_test::{TestApp, TestAppConfig, heap};

// The phone harness's frame step is one frame at 60 Hz, the Pixel 6's refresh.
use super::FRAME_NS;
use crate::scene_set::{Controls, SceneId, Step, view};

const PIXEL_6_SCALE: f32 = 2.625;

/// The heap operations of a steady frame of a push, as measured: every frame after the first,
/// which builds the pushed screen and is not pinned. 46 before effect reruns kept their lists'
/// room (2026-12-17).
const PUSH_FRAME_OPS: u64 = 4;
/// The steady frames (counted from the first frame after the one that builds the pushed screen,
/// which is 0) that make operations more, with how many more, when the dim is darkened. They are
/// the same in every push after the first.
const PUSH_EXTRA_OPS_DARKENED: [(usize, u64); 2] = [(1, 2), (4, 1)];
/// The same for the blended dim: one operation fewer on frame 1.
const PUSH_EXTRA_OPS_BLENDED: [(usize, u64); 2] = [(1, 1), (4, 1)];
/// The frames of a push at 60 Hz on the Pixel 6.
const PUSH_FRAMES: usize = 24;

/// S7 on the Pixel 6, with the controls its "Open" button pushes by.
struct Transition {
    app: TestApp,
    controls: Controls,
    now_ns: i64,
}

impl Transition {
    fn new() -> Transition {
        Transition::drawing(false)
    }

    /// S7 with the navigator's dim darkened (`blended` false) or blended as a black layer.
    fn drawing(blended: bool) -> Transition {
        let slot = Rc::new(Cell::new(None));
        let in_root = Rc::clone(&slot);
        let app = TestApp::from_config(
            TestAppConfig {
                width_px: 1080,
                height_px: 2400,
                scale: PIXEL_6_SCALE,
                ..TestAppConfig::default()
            },
            move || {
                let controls = Controls {
                    interactive: true,
                    blended_dim: blended,
                    ..Controls::new()
                };
                in_root.set(Some(controls));
                view(SceneId::Transition, controls)
            },
        );
        let now_ns = app.now_ns();
        Transition {
            app,
            controls: slot.get().expect("built"),
            now_ns,
        }
    }

    /// Runs `change` and draws 60 Hz frames until none is drawn; the heap operations of each
    /// drawn frame, and of the one after them, which draws nothing.
    fn play(&mut self, change: impl FnOnce(Controls)) -> (Vec<u64>, u64) {
        let controls = self.controls;
        self.app.update(|| change(controls));
        let mut drawn = Vec::new();
        for _ in 0..120 {
            self.now_ns += FRAME_NS;
            let (app, now) = (self.app.app_mut(), self.now_ns);
            let (frame, ops) = heap::count(|| app.frame(now));
            let Some(frame) = frame else {
                return (drawn, ops);
            };
            drawn.push(ops);
            app.recycle_scene(frame.scene);
        }
        panic!("the motion never ends: {drawn:?}");
    }

    fn push(&mut self) -> (Vec<u64>, u64) {
        self.play(|c| c.apply(Step::Push, PIXEL_6_SCALE))
    }

    fn pop(&mut self) -> (Vec<u64>, u64) {
        self.play(|c| {
            let nav = c.nav.get_untracked().expect("the navigator is built");
            assert!(nav.pop(), "the text page is on the stack");
        })
    }
}

#[test]
fn a_push_frame_makes_the_pinned_heap_operations() {
    let mut s = Transition::new();
    // The first round builds the text page's text and warms the scene pool.
    s.push();
    s.pop();
    let (frames, _) = s.push();
    assert_eq!(frames.len(), PUSH_FRAMES, "{frames:?}");
    // The first frame puts the pushed screen's elements on screen; the others are steady.
    let steady = &frames[1..];
    assert_eq!(
        steady,
        expected_ops(steady.len(), &PUSH_EXTRA_OPS_DARKENED),
        "{frames:?}"
    );
}

/// The pinned operations of `count` steady frames: the baseline and each frame's extras.
fn expected_ops(count: usize, extras: &[(usize, u64)]) -> Vec<u64> {
    (0..count)
        .map(|i| {
            let more = extras
                .iter()
                .find(|(frame, _)| *frame == i)
                .map_or(0, |e| e.1);
            PUSH_FRAME_OPS + more
        })
        .collect()
}

#[test]
fn no_frame_is_asked_after_a_push_settles() {
    let mut s = Transition::new();
    let (_, after) = s.push();
    // The frame after the last drawn one draws nothing, and makes no heap operation.
    assert_eq!(after, 0);
    let (app, now) = (s.app.app_mut(), s.now_ns + FRAME_NS);
    assert_eq!(app.next_deadline_ns(), None, "no timer is pending at rest");
    assert!(app.frame(now).is_none(), "no frame is wanted at rest");
}

/// The blended dim makes the darkened one's heap operations, but for one fewer on frame 1: the
/// black layer is one more visual on an element the navigator already builds.
#[test]
fn a_blended_push_frame_makes_the_pinned_heap_operations() {
    let mut s = Transition::drawing(true);
    s.push();
    s.pop();
    let (frames, after) = s.push();
    assert_eq!(frames.len(), PUSH_FRAMES, "{frames:?}");
    assert_eq!(after, 0);
    let steady = &frames[1..];
    assert_eq!(
        steady,
        expected_ops(steady.len(), &PUSH_EXTRA_OPS_BLENDED),
        "{frames:?}"
    );
}

#[test]
fn no_frame_is_asked_after_a_blended_push_settles() {
    let mut s = Transition::drawing(true);
    let (_, after) = s.push();
    assert_eq!(after, 0);
    let (app, now) = (s.app.app_mut(), s.now_ns + FRAME_NS);
    assert_eq!(app.next_deadline_ns(), None, "no timer is pending at rest");
    assert!(app.frame(now).is_none(), "no frame is wanted at rest");
    s.pop();
    let (app, now) = (s.app.app_mut(), s.now_ns + 2 * FRAME_NS);
    assert_eq!(app.next_deadline_ns(), None);
    assert!(app.frame(now).is_none());
}
