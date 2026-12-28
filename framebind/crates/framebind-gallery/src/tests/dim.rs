//! The heap operations of S7's push at 60 Hz with either kind of dim, and rest once it has settled.

use std::cell::Cell;
use std::rc::Rc;

use framebind_test::{TestApp, TestAppConfig, heap};

use super::FRAME_NS;
use crate::scene_set::{Controls, SceneId, Step, view};

const PIXEL_6_SCALE: f32 = 2.625;

/// The heap operations of a steady frame of a push. The first frame builds the pushed screen and is
/// not steady.
const PUSH_FRAME_OPS: u64 = 4;
/// The steady frames that make more operations, with how many more. Frame 0 is the first after the
/// one that builds the pushed screen.
const PUSH_EXTRA_OPS_DARKENED: [(usize, u64); 2] = [(1, 2), (4, 1)];
/// The same for the blended dim.
const PUSH_EXTRA_OPS_BLENDED: [(usize, u64); 2] = [(1, 1), (4, 1)];
/// The frames of a push at 60 Hz.
const PUSH_FRAMES: usize = 24;

struct Transition {
    app: TestApp,
    controls: Controls,
    now_ns: i64,
}

impl Transition {
    fn new() -> Transition {
        Transition::drawing(false)
    }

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

    /// Runs `change` and draws until nothing is wanted. Returns the heap operations of each drawn
    /// frame, and of the empty frame after them.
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
    let steady = &frames[1..];
    assert_eq!(
        steady,
        expected_ops(steady.len(), &PUSH_EXTRA_OPS_DARKENED),
        "{frames:?}"
    );
}

/// The heap operations of `count` steady frames.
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
    assert_eq!(after, 0);
    let (app, now) = (s.app.app_mut(), s.now_ns + FRAME_NS);
    assert_eq!(app.next_deadline_ns(), None, "no timer is pending at rest");
    assert!(app.frame(now).is_none(), "no frame is wanted at rest");
}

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
