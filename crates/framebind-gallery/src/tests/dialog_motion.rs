//! The heap operations of the dialog's motion at 120 Hz over S3's page, and rest once it has ended.

use std::cell::Cell;
use std::rc::Rc;

use framebind_test::{TestApp, TestAppConfig, heap};

use crate::scene_set::{Controls, SceneId, view};

/// One frame at 120 Hz. `TestApp::frame` steps at 60 Hz.
const FRAME_NS: i64 = 8_333_333;

/// The pose is written in place and its bindings rerun without allocating. What the frames draw is
/// tested in `framebind-widgets`.
const MOTION_FRAME_OPS: u64 = 0;
/// This frame also puts the dialog's elements on screen.
const ENTER_FIRST_FRAME_OPS: u64 = 15;
/// This frame also takes the dialog's elements off the screen.
const EXIT_LAST_FRAME_OPS: u64 = 12;
/// A frame while an accessibility service is active. The card moves, so the tree is built again
/// each time.
const SERVICE_FRAME_OPS: u64 = 62;
/// The same for a frame of the exit.
const SERVICE_EXIT_FRAME_OPS: u64 = 169;

struct Sheets {
    app: TestApp,
    controls: Controls,
    now_ns: i64,
}

impl Sheets {
    fn new() -> Sheets {
        let slot = Rc::new(Cell::new(None));
        let in_root = Rc::clone(&slot);
        let app = TestApp::from_config(
            TestAppConfig {
                width_px: 1268,
                height_px: 2756,
                scale: 3.25,
                ..TestAppConfig::default()
            },
            move || {
                let controls = Controls {
                    interactive: true,
                    ..Controls::new()
                };
                in_root.set(Some(controls));
                view(SceneId::StackedSheets, controls)
            },
        );
        let now_ns = app.now_ns();
        Sheets {
            app,
            controls: slot.get().expect("built"),
            now_ns,
        }
    }

    /// Opens or closes the dialog and draws until nothing is wanted. Returns the heap operations of
    /// each drawn frame, and of the empty frame after them.
    fn play(&mut self, open: bool) -> (Vec<u64>, u64) {
        self.play_with(open, false)
    }

    /// [`Sheets::play`]. With `service`, the accessibility tree is built after each frame.
    fn play_with(&mut self, open: bool, service: bool) -> (Vec<u64>, u64) {
        let dialog = self.controls.dialog;
        self.app.update(|| dialog.set(open));
        let mut drawn = Vec::new();
        for _ in 0..120 {
            self.now_ns += FRAME_NS;
            let (app, now) = (self.app.app_mut(), self.now_ns);
            let (frame, ops) = heap::count(|| {
                let frame = app.frame(now);
                if service && frame.is_some() && app.take_accessibility_change() {
                    drop(app.accessibility_tree());
                }
                frame
            });
            let Some(frame) = frame else {
                return (drawn, ops);
            };
            drawn.push(ops);
            app.recycle_scene(frame.scene);
        }
        panic!("the motion never ends: {drawn:?}");
    }
}

/// Without the first and the last frame, which add and remove the dialog's elements.
fn middle(frames: &[u64]) -> &[u64] {
    &frames[1..frames.len() - 1]
}

#[test]
fn each_motion_frame_makes_its_pinned_heap_operations() {
    let mut s = Sheets::new();
    // The first round builds the dialog's text and warms the scene pool.
    s.play(true);
    s.play(false);
    let (open, _) = s.play(true);
    assert!(open.len() > 15, "{open:?}");
    assert!(
        middle(&open).iter().all(|&n| n == MOTION_FRAME_OPS),
        "{open:?}"
    );
    let (close, _) = s.play(false);
    assert!(close.len() > 15, "{close:?}");
    assert!(
        middle(&close).iter().all(|&n| n == MOTION_FRAME_OPS),
        "{close:?}"
    );
}

#[test]
fn nothing_is_asked_or_allocated_after_the_motion() {
    let mut s = Sheets::new();
    let (_, after_open) = s.play(true);
    assert_eq!(
        after_open, 0,
        "no heap operation in the frame after the enter"
    );
    s.app.assert_at_rest();
    s.app.assert_steady();
    let (_, after_close) = s.play(false);
    assert_eq!(
        after_close, 0,
        "no heap operation in the frame after the exit"
    );
    s.app.assert_at_rest();
    s.app.assert_steady();
}

#[test]
fn enter_and_exit_edge_frames_are_pinned() {
    let mut s = Sheets::new();
    s.play(true);
    s.play(false);
    let (open, _) = s.play(true);
    assert_eq!(open[0], ENTER_FIRST_FRAME_OPS, "{open:?}");
    let (close, _) = s.play(false);
    assert_eq!(close.last(), Some(&EXIT_LAST_FRAME_OPS), "{close:?}");
}

#[test]
fn a_service_rebuilds_the_tree_each_frame() {
    let mut s = Sheets::new();
    s.app.app_mut().set_accessibility_active(true);
    s.play_with(true, true);
    s.play_with(false, true);
    let (open, _) = s.play_with(true, true);
    assert!(open.len() > 15, "{open:?}");
    assert!(
        middle(&open).iter().all(|&n| n == SERVICE_FRAME_OPS),
        "{open:?}"
    );
    let (close, _) = s.play_with(false, true);
    assert!(close.len() > 15, "{close:?}");
    assert!(
        middle(&close).iter().all(|&n| n == SERVICE_EXIT_FRAME_OPS),
        "{close:?}"
    );
}
