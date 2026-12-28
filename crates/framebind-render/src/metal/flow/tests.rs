use std::collections::VecDeque;

use super::*;
use crate::backend::WARN_FENCE_TIMEOUT;
use crate::backend::{
    Atlas, MAX_PURGE_PRESENTS, PictureUpload, Purge, TextureSlot, WARN_ACQUIRE_TIMEOUT,
};
use crate::geometry::Size;
use crate::purge::{PurgeOps, run_purge};

#[derive(Debug, PartialEq, Eq)]
enum Call {
    Wait(usize),
    Begin,
    /// The slot and each upload's `Debug` text, which has no pixel bytes.
    Encode {
        slot: usize,
        uploads: Vec<String>,
    },
    Warn(&'static str),
}
use Call::*;

/// A device with scripted results that records every call. When a script runs out, the answer is
/// "ready" or "committed".
struct FakeOps {
    calls: Vec<Call>,
    waits: VecDeque<Result<bool, RenderError>>,
    begins: VecDeque<Result<Option<Begun>, RenderError>>,
    encodes: VecDeque<Result<(), RenderError>>,
}

impl FakeOps {
    fn new() -> Self {
        Self {
            calls: Vec::new(),
            waits: VecDeque::new(),
            begins: VecDeque::new(),
            encodes: VecDeque::new(),
        }
    }

    fn begin_count(&self) -> usize {
        self.calls.iter().filter(|call| **call == Begin).count()
    }

    fn warnings(&self) -> Vec<&'static str> {
        self.calls
            .iter()
            .filter_map(|call| match call {
                Warn(kind) => Some(*kind),
                _ => None,
            })
            .collect()
    }
}

impl MetalOps for FakeOps {
    fn wait_slot(&mut self, slot: usize) -> Result<bool, RenderError> {
        self.calls.push(Wait(slot));
        self.waits.pop_front().unwrap_or(Ok(true))
    }

    fn begin(&mut self) -> Result<Option<Begun>, RenderError> {
        self.calls.push(Begin);
        self.begins.pop_front().unwrap_or(Ok(Some(MATCHING)))
    }

    fn encode_and_commit(
        &mut self,
        slot: usize,
        uploads: &[TextureUpload],
    ) -> Result<FrameStats, RenderError> {
        self.calls.push(Encode {
            slot,
            uploads: texts(uploads),
        });
        self.encodes.pop_front().unwrap_or(Ok(()))?;
        Ok(FrameStats {
            record_and_submit_us: 7,
            ..FrameStats::default()
        })
    }

    fn warn(&mut self, kind: &'static str) {
        self.calls.push(Warn(kind));
    }
}

const MATCHING: Begun = Begun {
    size_differs: false,
};

const DIFFERENT: Begun = Begun { size_differs: true };

fn region(x: u32) -> TextureUpload {
    TextureUpload::region(Atlas::Grey, x, 0, 2, 2, vec![1; 4])
}

/// Each upload as text, a region with its place, which its `Debug` leaves out.
fn texts(uploads: &[TextureUpload]) -> Vec<String> {
    let text = |upload: &TextureUpload| match upload {
        TextureUpload::Region { x, y, .. } | TextureUpload::ColorRegion { x, y, .. } => {
            format!("{upload:?} at {x}, {y}")
        }
        _ => format!("{upload:?}"),
    };
    uploads.iter().map(text).collect()
}

fn is_device(result: Result<FrameStats, RenderError>, code: i32) -> bool {
    matches!(result, Err(RenderError::Device(c)) if c == code)
}

/// The CPU writes the atlases, and the other slot's frame may still read them.
#[test]
fn a_frame_that_writes_an_atlas_waits_for_every_slot_the_oldest_first() {
    let mut flow = MetalLoop::default();
    let mut ops = FakeOps::new();
    let waits = |ops: &mut FakeOps| {
        let calls = std::mem::take(&mut ops.calls);
        let at = calls.iter().position(|call| *call == Begin);
        let (before, after) = calls.split_at(at.unwrap_or(calls.len()));
        assert!(!after.iter().any(|call| matches!(call, Wait(_))));
        let slot = |call: &Call| match call {
            Wait(slot) => Some(*slot),
            _ => None,
        };
        before.iter().filter_map(slot).collect::<Vec<_>>()
    };
    let picture = || {
        TextureUpload::Picture(PictureUpload::Release {
            slot: TextureSlot::new(0),
        })
    };
    let steps = [
        (vec![TextureUpload::Resize(64), region(0)], vec![0, 1]),
        (Vec::new(), vec![1]),
        (vec![picture()], vec![0]),
        (vec![TextureUpload::ColorClear], vec![1, 0]),
    ];
    for (uploads, waited) in steps {
        flow.draw(&mut ops, uploads).unwrap();
        assert_eq!(waits(&mut ops), waited);
    }

    // The other slot is late: the frame is skipped, and its uploads wait.
    ops.waits.extend([Ok(true), Ok(false)]);
    flow.draw(&mut ops, vec![region(4)]).unwrap();
    assert_eq!(ops.calls, [Wait(0), Wait(1), Warn(WARN_FENCE_TIMEOUT)]);
    assert!(flow.stale());
    ops.calls.clear();
    flow.draw(&mut ops, Vec::new()).unwrap();
    assert_eq!(waits(&mut ops), [0, 1]);
}

#[test]
fn frames_alternate_between_two_slots() {
    let mut flow = MetalLoop::default();
    let mut ops = FakeOps::new();
    for _ in 0..3 {
        let stats = flow.draw(&mut ops, Vec::new()).unwrap();
        assert_eq!(stats.record_and_submit_us, 7);
    }
    let slots: Vec<usize> = ops
        .calls
        .iter()
        .filter_map(|call| match call {
            Encode { slot, .. } => Some(*slot),
            _ => None,
        })
        .collect();
    assert_eq!(slots, [0, 1, 0]);
    assert_eq!(flow.committed(), 3);
}

#[test]
fn a_late_slot_skips_and_keeps_uploads() {
    let mut flow = MetalLoop::default();
    let mut ops = FakeOps::new();
    ops.waits.push_back(Ok(false));
    let stats = flow.draw(&mut ops, vec![region(0)]).unwrap();
    assert_eq!(stats, FrameStats::default());
    assert_eq!(ops.calls, [Wait(0), Warn(WARN_FENCE_TIMEOUT)]);
    assert_eq!(flow.committed(), 0);
    flow.draw(&mut ops, Vec::new()).unwrap();
    assert_eq!(ops.calls[2..5], [Wait(0), Wait(1), Begin]);
    assert!(matches!(ops.calls[5], Encode { slot: 0, .. }));
    assert_eq!(flow.committed(), 1);
}

#[test]
fn kept_uploads_draw_with_the_next_frame() {
    let mut flow = MetalLoop::default();
    let mut ops = FakeOps::new();
    ops.waits.push_back(Ok(false));
    let late = vec![TextureUpload::Resize(64), region(0)];
    flow.draw(&mut ops, late).unwrap();
    flow.draw(&mut ops, vec![region(2)]).unwrap();
    let expected = texts(&[TextureUpload::Resize(64), region(0), region(2)]);
    assert_eq!(
        ops.calls[5],
        Encode {
            slot: 0,
            uploads: expected
        }
    );
    flow.draw(&mut ops, Vec::new()).unwrap();
    assert_eq!(
        ops.calls[8],
        Encode {
            slot: 1,
            uploads: Vec::new()
        }
    );
}

#[test]
fn an_error_poisons_every_later_frame() {
    let mut flow = MetalLoop::default();
    let mut ops = FakeOps::new();
    ops.encodes.push_back(Err(RenderError::Device(-7)));
    assert!(is_device(flow.draw(&mut ops, Vec::new()), -7));
    let calls = ops.calls.len();
    for _ in 0..2 {
        assert!(is_device(flow.draw(&mut ops, vec![region(0)]), -7));
    }
    assert_eq!(ops.calls.len(), calls);
    assert_eq!(flow.committed(), 0);
}

#[test]
fn a_wait_error_poisons_every_later_frame() {
    let mut flow = MetalLoop::default();
    let mut ops = FakeOps::new();
    ops.waits.push_back(Err(RenderError::Device(-7)));
    assert!(is_device(flow.draw(&mut ops, Vec::new()), -7));
    let calls = ops.calls.len();
    for _ in 0..2 {
        assert!(is_device(flow.draw(&mut ops, Vec::new()), -7));
    }
    assert_eq!(ops.calls.len(), calls);
}

#[test]
fn a_failed_slot_counts_as_idle() {
    assert!(slot_idle(&Ok(true)));
    assert!(slot_idle(&Err(RenderError::Device(3))));
    assert!(!slot_idle(&Ok(false)));
}

#[test]
fn an_open_buffer_never_lets_a_texture_go() {
    // The event has signalled, so the slot may be used, but what its buffer cleared may not be
    // freed.
    assert!(matches!(slot_ready(true, BufferState::Pending), Ok(true)));
    assert!(matches!(slot_ended(BufferState::Pending), Ok(false)));
    assert!(matches!(slot_ended(BufferState::Completed), Ok(true)));
    assert!(matches!(
        slot_ended(BufferState::Failed(NOT_PERMITTED)),
        Err(RenderError::SurfaceLost)
    ));
}

#[test]
fn a_failed_buffer_wins_over_a_late_signal() {
    assert!(matches!(
        slot_ready(false, BufferState::Failed(3)),
        Err(RenderError::Device(3))
    ));
    assert!(matches!(
        slot_ready(true, BufferState::Failed(3)),
        Err(RenderError::Device(3))
    ));
    assert!(matches!(
        slot_ready(false, BufferState::Completed),
        Ok(true)
    ));
    assert!(matches!(slot_ready(true, BufferState::Pending), Ok(true)));
    assert!(matches!(slot_ready(false, BufferState::Pending), Ok(false)));
}

const AREA: Size = Size { w: 800, h: 600 };

#[test]
fn a_late_drawable_skips_and_keeps_uploads() {
    let mut flow = MetalLoop::default();
    let mut ops = FakeOps::new();
    ops.begins.push_back(Ok(None));
    let stats = flow.draw(&mut ops, vec![region(0)]).unwrap();
    assert_eq!(stats, FrameStats::default());
    assert_eq!(
        ops.calls,
        [Wait(0), Wait(1), Begin, Warn(WARN_ACQUIRE_TIMEOUT)],
        "no encode, one warning"
    );
    assert_eq!(flow.committed(), 0);
    // The skipped frame did not use up the slot.
    flow.draw(&mut ops, vec![region(2)]).unwrap();
    let expected = texts(&[region(0), region(2)]);
    assert_eq!(
        ops.calls[7],
        Encode {
            slot: 0,
            uploads: expected
        }
    );
    assert_eq!(ops.warnings(), [WARN_ACQUIRE_TIMEOUT]);
}

#[test]
fn a_size_without_area_asks_no_drawable() {
    let mut flow = MetalLoop::default();
    let mut ops = FakeOps::new();
    flow.set_size(Size { w: 0, h: 600 });
    let stats = flow.draw(&mut ops, vec![region(0)]).unwrap();
    assert_eq!(stats, FrameStats::default());
    assert_eq!(ops.begin_count(), 0);
    assert!(ops.warnings().is_empty());
    assert!(!flow.stale());
    flow.set_size(AREA);
    flow.draw(&mut ops, Vec::new()).unwrap();
    assert_eq!(ops.begin_count(), 1);
    assert!(
        matches!(&ops.calls[ops.calls.len() - 1], Encode { uploads, .. } if uploads.len() == 1)
    );
}

#[test]
fn a_stale_drawable_still_presents() {
    let mut flow = MetalLoop::default();
    let mut ops = FakeOps::new();
    flow.set_size(AREA);
    ops.begins.push_back(Ok(Some(DIFFERENT)));
    flow.draw(&mut ops, Vec::new()).unwrap();
    assert!(matches!(ops.calls[2], Encode { .. }), "the frame encodes");
    assert_eq!(flow.committed(), 1, "and commits");
    assert!(flow.stale());
    flow.draw(&mut ops, Vec::new()).unwrap();
    assert!(!flow.stale());
}

#[test]
fn a_skipped_frame_leaves_stale_set() {
    let mut flow = MetalLoop::default();
    let mut ops = FakeOps::new();
    flow.set_size(AREA);
    assert!(!flow.stale());
    ops.waits.push_back(Ok(false));
    flow.draw(&mut ops, Vec::new()).unwrap();
    assert!(flow.stale(), "a late slot");
    flow.draw(&mut ops, Vec::new()).unwrap();
    assert!(!flow.stale(), "a committed frame clears it");
    ops.begins.push_back(Ok(None));
    flow.draw(&mut ops, Vec::new()).unwrap();
    assert!(flow.stale(), "a late drawable");
    flow.set_size(Size { w: 0, h: 0 });
    assert!(!flow.stale());
}

#[test]
fn redraw_without_a_kept_scene_draws_nothing() {
    let mut flow = MetalLoop::default();
    let mut ops = FakeOps::new();
    flow.set_size(AREA);
    ops.begins.push_back(Ok(Some(DIFFERENT)));
    flow.draw(&mut ops, Vec::new()).unwrap();
    assert!(flow.stale());
    let calls = ops.calls.len();
    let stats = flow.redraw(&mut ops, false).unwrap();
    assert_eq!(stats, FrameStats::default());
    assert_eq!(ops.calls.len(), calls);
    assert_eq!(flow.committed(), 1);
}

#[test]
fn redraw_when_not_stale_draws_nothing() {
    let mut flow = MetalLoop::default();
    let mut ops = FakeOps::new();
    flow.set_size(AREA);
    flow.draw(&mut ops, Vec::new()).unwrap();
    assert!(!flow.stale());
    let calls = ops.calls.len();
    flow.redraw(&mut ops, true).unwrap();
    assert_eq!(ops.calls.len(), calls);
    ops.begins.push_back(Ok(Some(DIFFERENT)));
    flow.draw(&mut ops, Vec::new()).unwrap();
    assert!(flow.stale());
    let stats = flow.redraw(&mut ops, true).unwrap();
    assert_eq!(stats.record_and_submit_us, 7);
    assert!(!flow.stale());
    assert_eq!(flow.committed(), 3);
}

#[test]
fn not_permitted_is_surface_lost() {
    assert!(matches!(
        slot_ready(true, BufferState::Failed(NOT_PERMITTED)),
        Err(RenderError::SurfaceLost)
    ));
    assert!(matches!(
        slot_ready(false, BufferState::Failed(NOT_PERMITTED)),
        Err(RenderError::SurfaceLost)
    ));
    assert!(matches!(
        slot_ready(false, BufferState::Failed(NOT_PERMITTED + 1)),
        Err(RenderError::Device(code)) if code == NOT_PERMITTED + 1
    ));
    let mut flow = MetalLoop::default();
    let mut ops = FakeOps::new();
    ops.waits
        .push_back(slot_ready(true, BufferState::Failed(NOT_PERMITTED)));
    assert!(matches!(
        flow.draw(&mut ops, Vec::new()),
        Err(RenderError::SurfaceLost)
    ));
    let calls = ops.calls.len();
    assert!(matches!(
        flow.draw(&mut ops, Vec::new()),
        Err(RenderError::SurfaceLost)
    ));
    assert_eq!(ops.calls.len(), calls);
}

#[test]
fn every_error_poisons_the_loop() {
    for original in [RenderError::Device(-3), RenderError::SurfaceLost] {
        // From the wait, from `begin` and from the encode.
        for stage in 0..3 {
            let mut flow = MetalLoop::default();
            let mut ops = FakeOps::new();
            let error = copy_of(&original);
            let again = copy_of(&original);
            match stage {
                0 => ops.waits.push_back(Err(error)),
                1 => ops.begins.push_back(Err(error)),
                _ => ops.encodes.push_back(Err(error)),
            }
            assert!(flow.draw(&mut ops, Vec::new()).is_err());
            let calls = ops.calls.len();
            let second = flow.draw(&mut ops, Vec::new()).unwrap_err();
            assert_eq!(format!("{second:?}"), format!("{again:?}"));
            assert!(flow.redraw(&mut ops, true).is_err());
            assert_eq!(ops.calls.len(), calls);
        }
    }
}

/// A purge's backend with scripted device calls, around a real `MetalLoop`.
struct FakePurge {
    flow: MetalLoop,
    ops: FakeOps,
    scene_kept: bool,
    wait: Result<(), RenderError>,
    steps: Vec<&'static str>,
}

impl FakePurge {
    fn new() -> Self {
        let mut flow = MetalLoop::default();
        flow.set_size(AREA);
        Self {
            flow,
            ops: FakeOps::new(),
            scene_kept: true,
            wait: Ok(()),
            steps: Vec::new(),
        }
    }
}

impl PurgeOps for FakePurge {
    fn queue_uploads(&mut self, uploads: Vec<TextureUpload>) -> bool {
        self.flow.queue(uploads)
    }

    fn image_count(&self) -> u32 {
        self.flow.purge_image_count()
    }

    fn has_last_scene(&self) -> bool {
        self.scene_kept
    }

    fn present_last(&mut self) -> Result<bool, RenderError> {
        let before = self.flow.committed();
        self.flow.draw(&mut self.ops, Vec::new())?;
        Ok(self.flow.committed_since(before))
    }

    fn wait_idle(&mut self) -> Result<(), RenderError> {
        self.steps.push("wait");
        std::mem::replace(&mut self.wait, Ok(()))
    }

    unsafe fn free_released_pictures(&mut self) -> Result<(), RenderError> {
        Ok(())
    }

    unsafe fn free_glass_images(&mut self) -> Result<(), RenderError> {
        Ok(())
    }

    unsafe fn wipe_ring_and_staging(&mut self) {
        self.steps.push("wipe buffers");
    }

    fn wipe_scenes(&mut self, keep_last: bool) {
        self.steps
            .push(if keep_last { "keep" } else { "wipe scenes" });
    }

    fn forget_damage(&mut self) {}
}

fn purge_of(presents: u32, uploads: Vec<TextureUpload>) -> Purge {
    Purge {
        uploads,
        presents,
        ..Default::default()
    }
}

fn run(side: &mut FakePurge, purge: Purge) -> Result<(), RenderError> {
    // SAFETY: the fake has no GPU.
    unsafe { run_purge(side, purge) }
}

#[test]
fn the_purge_presents_at_most_one_frame() {
    const {
        assert!(
            MAX_PURGE_PRESENTS >= MAX_DRAWABLES,
            "the drawable cap binds"
        )
    };
    for asked in [1, 2, 5, u32::MAX] {
        let mut side = FakePurge::new();
        run(&mut side, purge_of(asked, Vec::new())).unwrap();
        assert_eq!(side.flow.committed(), 1, "asked {asked}");
    }
    // With uploads waiting it presents once, so the atlas clear reaches the GPU.
    let mut side = FakePurge::new();
    run(&mut side, purge_of(0, Vec::new())).unwrap();
    assert_eq!(side.flow.committed(), 0);
    let mut side = FakePurge::new();
    run(&mut side, purge_of(0, vec![TextureUpload::Clear])).unwrap();
    assert_eq!(side.flow.committed(), 1);
    let mut side = FakePurge::new();
    side.flow.set_size(Size { w: 0, h: 0 });
    run(&mut side, purge_of(0, vec![TextureUpload::Clear])).unwrap();
    assert_eq!(side.ops.begin_count(), 0);
    let mut side = FakePurge::new();
    side.scene_kept = false;
    run(&mut side, purge_of(2, Vec::new())).unwrap();
    assert!(side.ops.calls.is_empty());
}

#[test]
fn a_late_drawable_ends_the_purge_presents() {
    let mut side = FakePurge::new();
    side.ops.begins.push_back(Ok(None));
    run(&mut side, purge_of(2, vec![TextureUpload::Clear])).unwrap();
    assert_eq!(side.ops.begin_count(), 1);
    assert_eq!(side.flow.committed(), 0);
    side.flow.draw(&mut side.ops, Vec::new()).unwrap();
    let last = &side.ops.calls[side.ops.calls.len() - 1];
    assert!(matches!(last, Encode { uploads, .. } if uploads.len() == 1));
}

#[test]
fn the_purge_wipes_buffers_only_after_a_good_wait() {
    let mut side = FakePurge::new();
    run(&mut side, purge_of(1, Vec::new())).unwrap();
    assert_eq!(side.steps, ["wait", "wipe buffers", "wipe scenes"]);
    // The GPU may still read the buffers, so only the scenes are wiped.
    let mut side = FakePurge::new();
    side.wait = Err(RenderError::Device(-9));
    let error = run(&mut side, purge_of(1, Vec::new())).unwrap_err();
    assert!(matches!(error, RenderError::Device(-9)));
    assert_eq!(side.steps, ["wait", "wipe scenes"]);
    let mut side = FakePurge::new();
    let purge = Purge {
        keep_last: true,
        ..Default::default()
    };
    run(&mut side, purge).unwrap();
    assert_eq!(side.steps, ["wait", "wipe buffers", "keep"]);
}

#[test]
fn a_purge_counts_the_drawables_unless_there_is_no_area() {
    let mut flow = MetalLoop::default();
    assert_eq!(flow.purge_image_count(), MAX_DRAWABLES, "before any size");
    flow.set_size(AREA);
    assert_eq!(flow.purge_image_count(), MAX_DRAWABLES);
    flow.set_size(Size { w: 800, h: 0 });
    assert_eq!(flow.purge_image_count(), 0);
}

#[test]
fn only_a_committed_frame_reaches_the_screen() {
    let mut flow = MetalLoop::default();
    let mut ops = FakeOps::new();
    ops.begins.push_back(Ok(None));
    let before = flow.committed();
    flow.draw(&mut ops, Vec::new()).unwrap();
    assert!(!flow.committed_since(before), "a late drawable");
    flow.draw(&mut ops, Vec::new()).unwrap();
    assert!(flow.committed_since(before));
    assert!(!flow.committed_since(flow.committed()));
}
