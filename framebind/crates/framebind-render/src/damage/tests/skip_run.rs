//! The skip state: a run of whole frames stops being hashed, a probe looks again, and every frame
//! that was not hashed is full damage, as is the frame after it.

use super::*;
use crate::damage::skip::{MAX_SKIPPED_FRAMES, MIN_SKIPPED_FRAMES, MIN_WHOLE_FRAMES_TO_SKIP};

/// A frame of a list: a full-surface pane in `pane` and a 20 px marker on one of four places.
/// Changing the pane changes the whole surface; moving the marker changes two small boxes.
fn scene_of(pane: Rgba, marker: u32) -> Scene {
    let mut scene = Scene::default();
    scene.push_quad(quad(0.0, 0.0, 400.0, 400.0, pane));
    scene.push_quad(quad(100.0 + 20.0 * marker as f32, 100.0, 20.0, 20.0, BLUE));
    scene
}

/// What one frame of a sequence did.
struct Step {
    /// Whether any instance was hashed.
    hashed: bool,
    /// The frame's own damage.
    own: Damage,
}

/// A tracker fed a sequence of frames, each committed.
struct Run {
    tracker: DamageTracker,
    pane: bool,
    marker: u32,
}

impl Run {
    /// A tracker that has drawn its first frame (full damage, by the rules).
    fn new() -> Self {
        let mut run = Self {
            tracker: DamageTracker::new(),
            pane: false,
            marker: 0,
        };
        assert!(run.whole().hashed);
        run
    }

    fn scene(&self) -> Scene {
        scene_of(if self.pane { RED } else { GREEN }, self.marker)
    }

    /// A frame that changes the whole surface.
    fn whole(&mut self) -> Step {
        self.pane = !self.pane;
        self.frame(facts())
    }

    /// A frame that moves the marker only.
    fn small(&mut self) -> Step {
        self.marker = (self.marker + 1) % 4;
        self.frame(facts())
    }

    /// The frame as it is, with `facts`.
    fn frame(&mut self, facts: FrameFacts) -> Step {
        let step = self.begin(facts);
        assert!(self.tracker.commit().is_some());
        step
    }

    /// The frame as it is, tracked and left pending.
    fn begin(&mut self, facts: FrameFacts) -> Step {
        self.begin_scene(&self.scene(), facts)
    }

    /// `scene`, tracked and left pending. Checks that the packer's question
    /// ([`DamageTracker::skips_next`]) agrees with what the tracker then does.
    fn begin_scene(&mut self, scene: &Scene, facts: FrameFacts) -> Step {
        let asked = self.tracker.skips_next(&facts);
        let before = hash_calls();
        let own = self.tracker.track(scene, facts);
        let hashed = hash_calls() > before;
        assert_eq!(asked, !hashed, "skips_next and the frame disagree");
        Step { hashed, own }
    }

    /// Whole frames until a skip run has passed and its probe (two hashed frames, both whole):
    /// how many frames the run skipped.
    fn skipped_run(&mut self) -> u32 {
        let mut skipped = 0;
        while !self.whole().hashed {
            skipped += 1;
            assert!(skipped <= MAX_SKIPPED_FRAMES, "a run past the cap");
        }
        assert!(self.whole().hashed, "the probe's second frame");
        skipped
    }

    /// Two whole frames in a row, which start a skip run.
    fn start_skip_run(&mut self) {
        for _ in 0..MIN_WHOLE_FRAMES_TO_SKIP {
            assert!(self.whole().hashed);
        }
    }
}

#[test]
fn whole_frames_in_a_row_stop_being_hashed() {
    let mut run = Run::new();
    run.start_skip_run();
    for _ in 0..MIN_SKIPPED_FRAMES {
        let step = run.whole();
        assert!(!step.hashed);
        assert_eq!(step.own, Damage::Full);
    }
}

#[test]
fn skipped_frames_are_full_for_every_image() {
    let mut run = Run::new();
    run.start_skip_run();
    let drawn_before = run.tracker.committed();
    run.tracker.track(&run.scene(), facts());
    assert_eq!(run.tracker.frame_damage(), Some(Damage::Full));
    for last in [None, Some(drawn_before), Some(run.tracker.committed())] {
        assert_eq!(run.tracker.region_for_image(last), Damage::Full);
    }
}

#[test]
fn a_small_change_in_a_run_is_full() {
    let mut run = Run::new();
    run.start_skip_run();
    let step = run.small();
    assert!(!step.hashed);
    assert_eq!(step.own, Damage::Full);
}

#[test]
fn the_frame_after_a_skip_is_full_damage() {
    let mut run = Run::new();
    run.start_skip_run();
    let last_hashed = run.scene();
    for _ in 0..MIN_SKIPPED_FRAMES {
        assert!(!run.whole().hashed);
    }
    // The last frame of the run was not hashed and the frame after it is hashed: it has nothing
    // to compare with. It is the scene the last hashed frame drew, which the stale hashes would
    // read as unchanged.
    let probe = run.begin_scene(&last_hashed, facts());
    assert!(probe.hashed);
    assert_eq!(probe.own, Damage::Full);
}

#[test]
fn no_region_is_drawn_against_skipped_frames() {
    let mut run = Run::new();
    run.start_skip_run();
    let before_the_run = run.tracker.committed();
    for _ in 0..MIN_SKIPPED_FRAMES {
        run.whole();
    }
    let first_run_frame = before_the_run + 1;
    let last_run_frame = run.tracker.committed();
    assert_eq!(
        last_run_frame,
        before_the_run + u64::from(MIN_SKIPPED_FRAMES)
    );
    // The probe's baseline frame, small as it is.
    run.begin(facts());
    for last in [before_the_run, first_run_frame, last_run_frame] {
        assert_eq!(run.tracker.region_for_image(Some(last)), Damage::Full);
    }
    run.tracker.commit();
    // The compared probe frame is small, but an image one frame behind still holds the
    // baseline's full damage, and the one that was drawn with the baseline holds a region.
    run.begin(facts());
    assert_eq!(
        run.tracker.region_for_image(Some(last_run_frame)),
        Damage::Full
    );
    assert!(matches!(
        run.tracker.region_for_image(Some(run.tracker.committed())),
        Damage::Region(_)
    ));
}

#[test]
fn a_small_probe_ends_the_skip() {
    let mut run = Run::new();
    run.start_skip_run();
    for _ in 0..MIN_SKIPPED_FRAMES {
        assert!(!run.whole().hashed);
    }
    assert!(run.small().hashed, "the probe's first frame");
    let compared = run.small();
    assert!(compared.hashed);
    assert!(matches!(compared.own, Damage::Region(_)));
    for _ in 0..20 {
        let step = run.small();
        assert!(step.hashed, "hashing goes on after a small probe");
        assert!(matches!(step.own, Damage::Region(_)));
    }
}

#[test]
fn whole_probes_double_runs_up_to_the_cap() {
    let mut run = Run::new();
    run.start_skip_run();
    let runs: Vec<u32> = (0..6).map(|_| run.skipped_run()).collect();
    assert_eq!(runs, [4, 8, 16, 32, 32, 32]);
    assert_eq!(MAX_SKIPPED_FRAMES, 32);
    assert_eq!(MIN_SKIPPED_FRAMES, 4);
}

#[test]
fn small_damage_restarts_the_short_run() {
    let mut run = Run::new();
    run.start_skip_run();
    assert_eq!(run.skipped_run(), 4);
    for _ in 0..8 {
        assert!(!run.whole().hashed);
    }
    // The probe is small: hashing goes on, and the next run of whole frames starts at 4.
    assert!(run.small().hashed);
    assert!(run.small().hashed);
    run.start_skip_run();
    assert_eq!(run.skipped_run(), 4);
}

#[test]
fn a_small_frame_breaks_the_streak() {
    let mut run = Run::new();
    assert!(run.whole().hashed);
    assert!(run.small().hashed);
    // One whole frame since the small one: that is one whole frame, not two in a row.
    assert!(run.whole().hashed);
    assert!(run.whole().hashed);
    assert!(
        !run.whole().hashed,
        "the second whole frame in a row starts the run"
    );
}

#[test]
fn small_frames_never_skip() {
    let mut run = Run::new();
    for step in 0..60 {
        let frame = run.small();
        assert!(frame.hashed, "frame {step}");
        assert!(matches!(frame.own, Damage::Region(_)), "frame {step}");
    }
}

#[test]
fn upload_frames_leave_the_streak_alone() {
    let uploading = FrameFacts {
        atlas_uploaded: true,
        ..facts()
    };
    let mut run = Run::new();
    assert!(run.whole().hashed);
    // Full by the rules, which says nothing about what changed.
    assert!(run.frame(uploading).hashed);
    assert!(run.whole().hashed);
    assert!(!run.whole().hashed);

    // Upload frames alone never start a run.
    let mut run = Run::new();
    for _ in 0..10 {
        run.pane = !run.pane;
        assert!(run.frame(uploading).hashed);
    }
}

#[test]
fn a_new_swapchain_ends_the_skip_run() {
    let mut run = Run::new();
    run.start_skip_run();
    assert!(!run.whole().hashed);
    run.tracker.new_swapchain(3);
    assert!(run.whole().hashed);
    assert!(run.whole().hashed);
}

#[test]
fn a_purge_ends_the_skip_run() {
    let mut run = Run::new();
    run.start_skip_run();
    assert!(!run.whole().hashed);
    run.tracker.purge();
    assert!(run.whole().hashed);
    assert!(run.whole().hashed);
}

#[test]
fn a_failed_frame_ends_the_skip_run() {
    let mut run = Run::new();
    run.start_skip_run();
    assert!(!run.begin(facts()).hashed);
    run.tracker.frame_failed();
    let retry = run.begin(facts());
    assert!(retry.hashed);
    assert_eq!(retry.own, Damage::Full);
    run.tracker.commit();
    assert!(run.whole().hashed);
}

#[test]
fn a_new_surface_size_ends_the_skip_run() {
    let mut run = Run::new();
    run.start_skip_run();
    assert!(!run.whole().hashed);
    let larger = FrameFacts {
        surface: Size { w: 500, h: 500 },
        ..facts()
    };
    let resized = run.frame(larger);
    assert!(resized.hashed);
    assert_eq!(resized.own, Damage::Full);
    assert!(run.frame(larger).hashed);
}

#[test]
fn a_skip_run_allocates_nothing() {
    let wholes = [scene_of(RED, 0), scene_of(GREEN, 0)];
    let smalls: Vec<Scene> = (0..4).map(|m| scene_of(GREEN, m)).collect();
    let mut tracker = DamageTracker::new();
    let mut skipped = 0;
    let ops = heap_ops(|| {
        // Whole frames through three skip runs and their probes, then small frames.
        for i in 0..60 {
            let before = hash_calls();
            tracker.track(&wholes[i % 2], facts());
            tracker.region_for_image(Some(tracker.committed()));
            tracker.commit();
            skipped += usize::from(hash_calls() == before);
        }
        for i in 0..8 {
            tracker.track(&smalls[i % 4], facts());
            tracker.commit();
        }
        tracker.new_swapchain(3);
    });
    assert_eq!(ops, 0);
    assert!(skipped >= 40, "{skipped} of 60 frames were skipped");
}
