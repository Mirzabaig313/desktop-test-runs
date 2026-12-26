//! The dialog's motion (fade and slide) on the Poco (1268 by 2756 px, density 3.25, 120 Hz) over
//! S3's page: what its frames cost in heap operations, and that nothing is asked for once it has
//! ended.

use std::cell::Cell;
use std::rc::Rc;

use framebind_test::{TestApp, TestAppConfig, heap};

use crate::scene_set::{Controls, SceneId, view};

/// One frame at 120 Hz. `TestApp::frame` steps 60 Hz, so the clock here is the test's own.
const FRAME_NS: i64 = 8_333_333;

/// The heap operations of one frame of the motion: none. The pose is written in place, the two
/// bindings that read it (the overlay's opacity and the card's transform) rerun off the heap,
/// and the ticker that steps the motion makes none (a navigator transition's frame makes 8,
/// `PUSH_FRAME_OPS` in `dim.rs`). A count of none does not show that a frame moved anything:
/// `framebind-widgets`' `dialog_motion.rs` tests check what each frame draws
/// (`enter_follows_the_standard_curve`, `exit_follows_the_standard_accelerate_curve`). The counts
/// here were recorded again on
/// 2026-12-17, when effect reruns came to keep their lists' room (12, 27, 30, 74 and 181
/// before).
const MOTION_FRAME_OPS: u64 = 0;
/// The first frame of the enter, which also puts the dialog's elements on screen.
const ENTER_FIRST_FRAME_OPS: u64 = 15;
/// The last frame of the exit, which also takes the dialog's elements off the screen.
const EXIT_LAST_FRAME_OPS: u64 = 12;
/// A frame of the enter as a host with an accessibility service makes it: the frame, then the
/// change taken and the tree built, as the Android host does. The card's offset moves every frame,
/// so the tree is rebuilt: all 62 operations are the rebuild's.
const SERVICE_FRAME_OPS: u64 = 62;
/// A frame of the exit under the same service: the tree is rebuilt on each frame there too. The
/// count is measured.
const SERVICE_EXIT_FRAME_OPS: u64 = 169;

/// S3's page on the Poco, with the controls its dialog opens by.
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

    /// Opens or closes the dialog and draws 120 Hz frames until none is drawn; the heap
    /// operations of each drawn frame, and of the one after them, which draws nothing.
    fn play(&mut self, open: bool) -> (Vec<u64>, u64) {
        self.play_with(open, false)
    }

    /// [`Sheets::play`], and with `service` each drawn frame is followed by what a host does
    /// while an accessibility service is active: take the change and build the tree.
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

/// The frames of a motion between its first, which shows the dialog's elements (or the last,
/// which drops them): the ones the motion itself makes.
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
