use std::collections::VecDeque;

use super::*;
use crate::color::Rgba;
use crate::geometry::Rect;
use crate::scene::{Quad, wipes_on_this_thread};

#[derive(Debug, PartialEq, Eq)]
enum Call {
    /// Uploads queued, and how many.
    Queue(usize),
    /// The last scene drawn and presented, with how many uploads that frame applied.
    Present {
        uploads: usize,
    },
    WaitIdle,
    /// The ring and staging wiped.
    WipeMemory,
    /// The scenes wiped, with `keep_last`.
    WipeScenes(bool),
}
use Call::*;

/// The backend as scripted results; records every call. A present applies every waiting
/// upload, as `FrameLoop::draw` does with its pending list.
struct FakeOps {
    calls: Vec<Call>,
    images: u32,
    last_scene: bool,
    pending: Vec<TextureUpload>,
    /// Each present's result in turn; a present past the script reaches the screen.
    presents: VecDeque<Result<bool, RenderError>>,
    idle_fails: bool,
    /// How many calls had been made each time the damage state was forgotten; kept apart from
    /// `calls`, which the tests compare whole.
    damage_wipes: Vec<usize>,
    /// How many calls had been made each time the picture step ran; kept apart, as above.
    picture_steps: Vec<usize>,
    /// The picture step fails (its clear or its wait).
    pictures_fail: bool,
    /// How many calls had been made each time the glass step ran, and how many picture steps; kept apart,
    /// as above.
    glass_steps: Vec<(usize, usize)>,
    /// The glass step fails (its clear or its wait).
    glass_fails: bool,
    /// How many glass steps had run each time the lab's step ran.
    lab_steps: Vec<usize>,
    /// How many calls had been made each time the atlases' step ran, and how many picture steps;
    /// kept apart, as above.
    atlas_steps: Vec<(usize, usize)>,
    /// The atlases' step fails (its clear or its wait).
    atlases_fail: bool,
}

impl FakeOps {
    fn new() -> Self {
        Self {
            calls: Vec::new(),
            images: 3,
            last_scene: true,
            pending: Vec::new(),
            presents: VecDeque::new(),
            idle_fails: false,
            damage_wipes: Vec::new(),
            picture_steps: Vec::new(),
            pictures_fail: false,
            glass_steps: Vec::new(),
            glass_fails: false,
            lab_steps: Vec::new(),
            atlas_steps: Vec::new(),
            atlases_fail: false,
        }
    }

    fn presents(&self) -> usize {
        self.calls
            .iter()
            .filter(|c| matches!(c, Present { .. }))
            .count()
    }
}

impl PurgeOps for FakeOps {
    fn queue_uploads(&mut self, uploads: Vec<TextureUpload>) -> bool {
        self.calls.push(Queue(uploads.len()));
        self.pending.extend(uploads);
        !self.pending.is_empty()
    }

    fn image_count(&self) -> u32 {
        self.images
    }

    fn has_last_scene(&self) -> bool {
        self.last_scene
    }

    fn present_last(&mut self) -> Result<bool, RenderError> {
        let result = self.presents.pop_front().unwrap_or(Ok(true));
        // Applied only by a frame that was submitted: a skipped one keeps them.
        let uploads = if matches!(result, Ok(true)) {
            std::mem::take(&mut self.pending).len()
        } else {
            0
        };
        self.calls.push(Present { uploads });
        result
    }

    fn wait_idle(&mut self) -> Result<(), RenderError> {
        self.calls.push(WaitIdle);
        if self.idle_fails {
            Err(RenderError::Device(-4))
        } else {
            Ok(())
        }
    }

    unsafe fn free_released_pictures(&mut self) -> Result<(), RenderError> {
        self.picture_steps.push(self.calls.len());
        if self.pictures_fail {
            Err(RenderError::Device(-2))
        } else {
            Ok(())
        }
    }

    unsafe fn free_glass_images(&mut self) -> Result<(), RenderError> {
        self.glass_steps
            .push((self.calls.len(), self.picture_steps.len()));
        if self.glass_fails {
            Err(RenderError::Device(-1))
        } else {
            Ok(())
        }
    }

    unsafe fn wipe_ring_and_staging(&mut self) {
        self.calls.push(WipeMemory);
    }

    unsafe fn clear_waiting_atlases(&mut self) -> Result<(), RenderError> {
        self.atlas_steps
            .push((self.calls.len(), self.picture_steps.len()));
        if self.atlases_fail {
            Err(RenderError::Device(-3))
        } else {
            Ok(())
        }
    }

    unsafe fn clear_lab_images(&mut self) {
        self.lab_steps.push(self.glass_steps.len());
    }

    fn wipe_scenes(&mut self, keep_last: bool) {
        self.calls.push(WipeScenes(keep_last));
    }

    fn forget_damage(&mut self) {
        self.damage_wipes.push(self.calls.len());
    }
}

fn run(ops: &mut FakeOps, purge: Purge) -> Result<(), RenderError> {
    // SAFETY: the fake's `wait_idle` fails when its script says so and its wipes touch no
    // memory, so no GPU work can be reading what they wipe.
    unsafe { run_purge(ops, purge) }
}

fn clear_upload() -> Vec<TextureUpload> {
    vec![TextureUpload::Clear, TextureUpload::ColorClear]
}

#[test]
fn the_purge_presents_then_waits_then_wipes() {
    let mut ops = FakeOps::new();
    let purge = Purge {
        uploads: clear_upload(),
        presents: MAX_PURGE_PRESENTS,
        ..Purge::default()
    };
    run(&mut ops, purge).expect("no step fails");
    assert_eq!(
        ops.calls,
        [
            Queue(2),
            Present { uploads: 2 },
            Present { uploads: 0 },
            WaitIdle,
            WipeMemory,
            WipeScenes(false)
        ]
    );
}

/// The purge's presents must be full frames, or a region would leave the old, unmasked pixels
/// in the image outside it; and the hashes of the masked frame hold geometry, so they go too.
#[test]
fn a_purge_forgets_damage_around_its_presents() {
    let mut ops = FakeOps::new();
    let purge = Purge {
        uploads: clear_upload(),
        presents: MAX_PURGE_PRESENTS,
        ..Purge::default()
    };
    run(&mut ops, purge).expect("no step fails");
    assert_eq!(ops.damage_wipes, [0, ops.calls.len()]);
}

#[test]
fn a_purge_with_no_scene_still_forgets_damage() {
    let mut ops = FakeOps::new();
    ops.last_scene = false;
    run(&mut ops, Purge::default()).expect("no step fails");
    assert_eq!(ops.damage_wipes.len(), 2);
    assert_eq!(ops.presents(), 0);
}

#[test]
fn a_failed_purge_forgets_damage_too() {
    let mut ops = FakeOps::new();
    ops.idle_fails = true;
    ops.presents.push_back(Err(RenderError::Device(-2)));
    let purge = Purge {
        presents: 1,
        ..Purge::default()
    };
    assert!(run(&mut ops, purge).is_err());
    assert_eq!(
        ops.damage_wipes.len(),
        2,
        "an error leaves no geometry behind"
    );
}

#[test]
fn presents_are_capped_by_images_and_the_maximum() {
    // (asked, images, uploads waiting) -> presents.
    let cases = [
        ((2, 3, false), 2),
        ((5, 3, false), 2),
        ((5, 9, false), MAX_PURGE_PRESENTS),
        ((2, 2, false), 1),
        ((2, 1, false), 0),
        ((2, 0, false), 0),
        ((u32::MAX, 4, true), 2),
    ];
    for ((asked, images, waiting), want) in cases {
        assert_eq!(
            presents_due(asked, images, waiting),
            want,
            "{asked} asked, {images} images"
        );
        let mut ops = FakeOps::new();
        ops.images = images;
        let uploads = if waiting { clear_upload() } else { Vec::new() };
        let purge = Purge {
            uploads,
            presents: asked,
            ..Purge::default()
        };
        run(&mut ops, purge).expect("no step fails");
        assert_eq!(
            ops.presents() as u32,
            want,
            "{asked} asked, {images} images"
        );
    }
}

#[test]
fn the_first_present_carries_the_uploads() {
    let mut ops = FakeOps::new();
    let purge = Purge {
        uploads: clear_upload(),
        presents: 2,
        ..Purge::default()
    };
    run(&mut ops, purge).expect("no step fails");
    assert_eq!(
        ops.calls[..3],
        [Queue(2), Present { uploads: 2 }, Present { uploads: 0 }]
    );
    assert!(ops.pending.is_empty());
}

#[test]
fn uploads_with_no_kept_scene_stay_queued() {
    let mut ops = FakeOps::new();
    ops.last_scene = false;
    let purge = Purge {
        uploads: clear_upload(),
        presents: 2,
        ..Purge::default()
    };
    run(&mut ops, purge).expect("no step fails");
    assert_eq!(ops.presents(), 0);
    assert_eq!(ops.pending.len(), 2, "kept for the next draw");
    assert_eq!(
        ops.calls,
        [Queue(2), WaitIdle, WipeMemory, WipeScenes(false)]
    );
}

#[test]
fn a_present_error_stops_the_presents_and_the_wipes_still_run() {
    let mut ops = FakeOps::new();
    ops.presents.push_back(Err(RenderError::SurfaceLost));
    let purge = Purge {
        presents: 2,
        ..Purge::default()
    };
    let result = run(&mut ops, purge);
    assert!(matches!(result, Err(RenderError::SurfaceLost)));
    assert_eq!(
        ops.calls,
        [
            Queue(0),
            Present { uploads: 0 },
            WaitIdle,
            WipeMemory,
            WipeScenes(false)
        ]
    );
}

#[test]
fn a_frame_that_does_not_reach_the_screen_ends_the_presents() {
    let mut ops = FakeOps::new();
    // Skipped: its fence or image did not come in time, so its uploads still wait.
    ops.presents.push_back(Ok(false));
    let purge = Purge {
        uploads: clear_upload(),
        presents: 2,
        ..Purge::default()
    };
    run(&mut ops, purge).expect("a skipped frame is no error");
    assert_eq!(ops.presents(), 1);
    assert_eq!(ops.pending.len(), 2, "kept for the next draw");
    assert!(
        ops.calls
            .ends_with(&[WaitIdle, WipeMemory, WipeScenes(false)])
    );
}

/// A present can wait without limit on a window nobody is shown, so such a purge makes none,
/// also for an atlas clear that waits: the clear runs on its own.
#[test]
fn an_off_screen_purge_presents_nothing() {
    let mut ops = FakeOps::new();
    let purge = Purge {
        uploads: clear_upload(),
        presents: MAX_PURGE_PRESENTS,
        off_screen: true,
        ..Purge::default()
    };
    run(&mut ops, purge).expect("no step fails");
    assert_eq!(
        ops.calls,
        [Queue(2), WaitIdle, WipeMemory, WipeScenes(false)]
    );
    assert_eq!(ops.pending.len(), 2, "the next draw runs the clear again");
    let after_the_wipe = (3, 0);
    assert_eq!(ops.atlas_steps, [after_the_wipe], "before the pictures");
    assert_eq!((ops.picture_steps.len(), ops.glass_steps.len()), (1, 1));
}

#[test]
fn a_purge_that_presents_clears_no_atlas_apart() {
    let mut ops = FakeOps::new();
    let purge = Purge {
        uploads: clear_upload(),
        presents: 1,
        ..Purge::default()
    };
    run(&mut ops, purge).expect("no step fails");
    assert!(ops.atlas_steps.is_empty(), "the present carried the clear");
}

/// The next step would use the command buffer the failed clear may still run on.
#[test]
fn a_failed_atlas_clear_ends_the_steps() {
    let mut ops = FakeOps::new();
    ops.atlases_fail = true;
    let purge = Purge {
        off_screen: true,
        ..Purge::default()
    };
    assert!(matches!(run(&mut ops, purge), Err(RenderError::Device(-3))));
    assert!(ops.picture_steps.is_empty() && ops.glass_steps.is_empty());
    assert!(ops.calls.ends_with(&[WipeScenes(false)]));
}

#[test]
fn uploads_and_no_presents_draw_once() {
    let mut ops = FakeOps::new();
    let purge = Purge {
        uploads: clear_upload(),
        presents: 0,
        keep_last: true,
        off_screen: false,
    };
    run(&mut ops, purge).expect("no step fails");
    assert_eq!(ops.calls[..2], [Queue(2), Present { uploads: 2 }]);
    assert_eq!(ops.presents(), 1);
    // Even into a swapchain of one image, whose one image shows the frame already.
    let mut ops = FakeOps::new();
    ops.images = 1;
    let purge = Purge {
        uploads: clear_upload(),
        ..Purge::default()
    };
    run(&mut ops, purge).expect("no step fails");
    assert_eq!(ops.presents(), 1);
}

#[test]
fn no_uploads_and_no_presents_draw_nothing() {
    let mut ops = FakeOps::new();
    run(&mut ops, Purge::default()).expect("no step fails");
    assert_eq!(
        ops.calls,
        [Queue(0), WaitIdle, WipeMemory, WipeScenes(false)]
    );
}

#[test]
fn with_no_swapchain_nothing_is_presented_and_the_uploads_stay_queued() {
    let mut ops = FakeOps::new();
    ops.images = 0;
    let purge = Purge {
        uploads: clear_upload(),
        presents: 2,
        ..Purge::default()
    };
    run(&mut ops, purge).expect("no step fails");
    assert_eq!(ops.presents(), 0);
    assert_eq!(ops.pending.len(), 2);
}

#[test]
fn keep_last_keeps_the_last_scene_and_wipes_the_spare() {
    let mut ops = FakeOps::new();
    let purge = Purge {
        keep_last: true,
        ..Purge::default()
    };
    run(&mut ops, purge).expect("no step fails");
    assert_eq!(
        ops.calls,
        [Queue(0), WaitIdle, WipeMemory, WipeScenes(true)]
    );
}

#[test]
fn without_keep_last_both_scenes_are_wiped() {
    let mut ops = FakeOps::new();
    run(&mut ops, Purge::default()).expect("no step fails");
    assert!(ops.calls.ends_with(&[WipeScenes(false)]));
}

#[test]
fn a_failed_idle_wait_wipes_the_scenes_but_not_what_the_gpu_may_read() {
    let mut ops = FakeOps::new();
    ops.idle_fails = true;
    let result = run(&mut ops, Purge::default());
    assert!(matches!(result, Err(RenderError::Device(-4))));
    assert_eq!(ops.calls, [Queue(0), WaitIdle, WipeScenes(false)]);
}

#[test]
fn a_present_error_is_reported_before_a_failed_idle_wait() {
    let mut ops = FakeOps::new();
    ops.idle_fails = true;
    ops.presents.push_back(Err(RenderError::SurfaceLost));
    let purge = Purge {
        presents: 2,
        ..Purge::default()
    };
    assert!(matches!(
        run(&mut ops, purge),
        Err(RenderError::SurfaceLost)
    ));
}

#[test]
fn the_steps_that_submit_run_in_turn_after_the_wipe() {
    let mut ops = FakeOps::new();
    run(&mut ops, Purge::default()).expect("no step fails");
    assert_eq!(
        ops.calls,
        [Queue(0), WaitIdle, WipeMemory, WipeScenes(false)]
    );
    assert_eq!(
        ops.glass_steps,
        [(3, 1)],
        "once, after the wipe and the pictures"
    );
    assert_eq!(ops.lab_steps, [1], "once, after the glass");
}

#[test]
fn a_failed_step_is_returned_and_ends_the_gpu_steps() {
    for (pictures_fail, code) in [(true, -2), (false, -1)] {
        let mut ops = FakeOps::new();
        (ops.pictures_fail, ops.glass_fails) = (pictures_fail, true);
        let result = run(&mut ops, Purge::default());
        let returned = matches!(result, Err(RenderError::Device(c)) if c == code);
        assert!(returned, "{result:?}");
        // The clear that failed may still run and reads neither the ring nor staging: they are wiped, and
        // no later step submits.
        assert_eq!(
            ops.calls,
            [Queue(0), WaitIdle, WipeMemory, WipeScenes(false)]
        );
        assert_eq!(ops.lab_steps, []);
        assert_eq!(ops.damage_wipes.len(), 2);
    }
}

#[test]
fn no_glass_step_after_a_step_that_failed() {
    let mut ops = FakeOps::new();
    ops.idle_fails = true;
    assert!(run(&mut ops, Purge::default()).is_err());
    assert_eq!(ops.glass_steps, [], "the device is not idle");
    let mut ops = FakeOps::new();
    (ops.pictures_fail, ops.glass_fails) = (true, true);
    let result = run(&mut ops, Purge::default());
    assert!(matches!(result, Err(RenderError::Device(-2))));
    assert_eq!(ops.glass_steps, [], "the pictures' clear may still run");
}

fn shown_scene() -> Scene {
    let mut s = Scene::default();
    s.push_quad(Quad {
        bounds: Rect {
            x: 0.0,
            y: 0.0,
            w: 4.0,
            h: 4.0,
        },
        radii: [0.0; 4],
        fill: Rgba(1, 2, 3, 255),
        border_width: 0.0,
        border: Rgba(1, 2, 3, 255),
    });
    s
}

#[test]
fn kept_scenes_are_wiped_before_they_drop() {
    let mut kept = Kept::default();
    kept.keep(shown_scene(), Rgba(0, 0, 0, 255));
    kept.keep(shown_scene(), Rgba(0, 0, 0, 255));
    let before = wipes_on_this_thread();
    kept.wipe_scenes(true);
    assert!(kept.spare.is_none());
    assert!(kept.last.is_some(), "the last scene stays for a redraw");
    assert_eq!(wipes_on_this_thread() - before, 1, "the spare");
    kept.wipe_scenes(false);
    assert!(kept.last.is_none());
    assert_eq!(wipes_on_this_thread() - before, 2, "then the last one");
    // Nothing kept: nothing to wipe.
    kept.wipe_scenes(false);
    assert_eq!(wipes_on_this_thread() - before, 2);
}

#[test]
fn without_keep_last_the_spare_and_the_last_scene_are_wiped_at_once() {
    let mut kept = Kept::default();
    kept.keep(shown_scene(), Rgba(0, 0, 0, 255));
    kept.keep(shown_scene(), Rgba(0, 0, 0, 255));
    let before = wipes_on_this_thread();
    kept.wipe_scenes(false);
    assert!(kept.spare.is_none() && kept.last.is_none());
    assert_eq!(wipes_on_this_thread() - before, 2);
}

#[test]
fn a_spare_nobody_took_is_wiped_when_the_next_draw_replaces_it() {
    let mut kept = Kept::default();
    kept.keep(shown_scene(), Rgba(0, 0, 0, 255));
    kept.keep(shown_scene(), Rgba(0, 0, 0, 255));
    let before = wipes_on_this_thread();
    // The render thread takes the spare after a draw: nothing to wipe at the next keep.
    let taken = kept.spare.take();
    kept.keep(shown_scene(), Rgba(0, 0, 0, 255));
    assert_eq!(
        wipes_on_this_thread() - before,
        0,
        "the steady path wipes nothing"
    );
    drop(taken);
    // Not taken this time: the next keep replaces it, wiped.
    kept.keep(shown_scene(), Rgba(0, 0, 0, 255));
    assert_eq!(wipes_on_this_thread() - before, 1);
    assert!(kept.spare.is_some(), "the newer scene is the spare");
}

#[test]
fn a_first_present_that_reaches_the_screen_then_an_error_ends_the_presents() {
    let mut ops = FakeOps::new();
    ops.presents.push_back(Ok(true));
    ops.presents.push_back(Err(RenderError::OutOfDate));
    let purge = Purge {
        uploads: clear_upload(),
        presents: 2,
        ..Purge::default()
    };
    assert!(matches!(run(&mut ops, purge), Err(RenderError::OutOfDate)));
    assert_eq!(
        ops.calls,
        [
            Queue(2),
            Present { uploads: 2 },
            Present { uploads: 0 },
            WaitIdle,
            WipeMemory,
            WipeScenes(false),
        ]
    );
}

#[test]
fn a_purges_debug_shows_counts_and_never_upload_bytes() {
    let purge = Purge {
        uploads: vec![TextureUpload::region(
            crate::backend::Atlas::Grey,
            0,
            0,
            2,
            1,
            vec![201, 202],
        )],
        presents: 2,
        keep_last: true,
        off_screen: false,
    };
    let shown = format!("{purge:?}");
    assert_eq!(
        shown,
        "Purge { uploads: 1, presents: 2, keep_last: true, off_screen: false }"
    );
    assert!(!shown.contains("201"));
}

#[test]
fn the_scene_before_the_last_becomes_the_spare_emptied() {
    use crate::geometry::Rect;
    use crate::scene::Quad;
    let scene = |n: usize| {
        let mut s = Scene::default();
        for i in 0..n {
            s.push_quad(Quad {
                bounds: Rect {
                    x: i as f32,
                    y: 0.0,
                    w: 1.0,
                    h: 1.0,
                },
                radii: [0.0; 4],
                fill: Rgba(1, 2, 3, 255),
                border_width: 0.0,
                border: Rgba(1, 2, 3, 255),
            });
        }
        s
    };
    let mut kept = Kept::default();
    kept.keep(scene(100), Rgba(1, 0, 0, 255));
    assert!(
        kept.spare.is_none(),
        "the only scene is still needed for redraws"
    );
    kept.keep(scene(1), Rgba(2, 0, 0, 255));
    let spare = kept.spare.take().expect("the first scene comes back");
    assert!(spare.is_empty());
    let quads = crate::scene::Kind::Quad.index();
    assert!(spare.capacities()[quads] >= 100, "its memory is kept");
    let (last, clear) = kept.last.as_ref().expect("the newest scene stays");
    assert_eq!(
        (last.instance_counts()[quads], *clear),
        (1, Rgba(2, 0, 0, 255))
    );
}

#[test]
fn the_picture_step_runs_after_the_wait_alone() {
    // After a wait that succeeded, once the ring and staging are wiped.
    let mut ops = FakeOps::new();
    run(&mut ops, Purge::default()).expect("no step fails");
    assert_eq!(ops.picture_steps.len(), 1);
    assert_eq!(
        ops.calls[..ops.picture_steps[0]],
        [Queue(0), WaitIdle, WipeMemory]
    );
    // A failed wait: no picture step, no wipe.
    let mut ops = FakeOps::new();
    ops.idle_fails = true;
    assert!(run(&mut ops, Purge::default()).is_err());
    assert!(ops.picture_steps.is_empty());
    assert!(!ops.calls.contains(&WipeMemory));
}

#[test]
fn a_failed_picture_step_is_the_purges_error() {
    // The device may not be idle after it, but its clear reads neither the ring nor staging: they are wiped.
    let mut ops = FakeOps::new();
    ops.pictures_fail = true;
    assert!(matches!(
        run(&mut ops, Purge::default()),
        Err(RenderError::Device(-2))
    ));
    assert_eq!(ops.picture_steps.len(), 1);
    assert!(ops.calls.contains(&WipeMemory));
    assert!(ops.calls.contains(&WipeScenes(false)));
}
