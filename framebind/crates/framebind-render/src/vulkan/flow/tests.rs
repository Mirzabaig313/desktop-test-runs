use std::collections::VecDeque;

use super::*;
use crate::alloc_count::heap_ops;
use crate::color::Rgba;
use crate::damage::{Damage, DamageTracker, FrameFacts, hash_calls};
use crate::draw_plan::GlassForm;
use crate::draw_plan::{
    DrawPlan, FrameLayout, PackRequest, PackingAsk, PipelineRef, Step, choose_packing, pack_frame,
    plan_draws,
};
use crate::geometry::{Rect, Size};
use crate::lines::LineRoutes;
use crate::pack::opaque::{FrameOrdering, Run, frame_ordering};
use crate::pack::{Ring, pack_instances, pack_with};
use crate::pipelines::{PipelineSet, RenderPassUse};
use crate::scene::{Batch, Glyph, Kind, Line, Quad, Scene, Shadow, kind_index};
use crate::vulkan::partial::{ImageHistory, PartialRedraw, PassCommands};
use crate::vulkan::present_region::{PresentSignal, PresentTarget, select_present_region};
use crate::vulkan::surface::RegionOrigin;

const PORTRAIT: (u32, u32) = (1080, 2400);
const LANDSCAPE: (u32, u32) = (2400, 1080);
const OUT_OF_DATE: vk::Result = vk::Result::ERROR_OUT_OF_DATE_KHR;

#[derive(Debug, PartialEq, Eq)]
enum Call {
    Recreate,
    SurfaceQuery,
    Wait(usize),
    Acquire(usize),
    Submit {
        frame: usize,
        image: u32,
        uploads: usize,
    },
    Present(u32),
}
use Call::*;

/// A swapchain and surface as scripted results; records every call. Each submit writes
/// `scene`'s instances and batches, as the backend's recording does.
struct FakeOps {
    calls: Vec<Call>,
    swapchain: Option<(u32, u32)>,
    surface: (u32, u32),
    fences: VecDeque<Result<(), vk::Result>>,
    acquires: VecDeque<Result<(u32, bool), vk::Result>>,
    presents: VecDeque<Result<bool, vk::Result>>,
    /// Acquire and present report SUBOPTIMAL once their scripts run out.
    suboptimal: bool,
    /// The surface capability query fails.
    surface_fails: bool,
    submits: VecDeque<Result<(), RenderError>>,
    next_image: u32,
    warnings: Vec<&'static str>,
    /// The frame and image of each abandoned acquire; kept apart from `calls`, which the
    /// loop's other tests compare whole.
    abandoned: Vec<(usize, u32)>,
    scene: Scene,
    ring: Ring,
    ring_bytes: Vec<u8>,
    batches: Vec<Batch>,
    /// With a tracker, a submit packs and hashes in draw order and commits the frame, as the
    /// backend does with the partial redraw stage on; without one it packs as the stage off.
    damage: Option<DamageTracker>,
    /// With a partial redraw state, a submit packs and hashes in draw order, takes the acquired
    /// image's region and records the pass commands, and the loop's hooks commit or fail the
    /// frame, all through the production types of `vulkan::partial`.
    partial: Option<PartialRedraw>,
    /// The frame numbers of the fake swapchain's images; replaced with each new swapchain.
    history: ImageHistory,
    /// The pass commands of each frame submitted with `partial`.
    passes: Vec<PassCommands>,
    /// The own damage of each frame submitted with `partial`.
    own_damage: Vec<Damage>,
    /// How many frames the loop told `partial` were not presented.
    not_presented: usize,
    /// How many rectangles the incremental present of each frame presented with `partial` would
    /// pass (0 for a present with no region).
    present_rects: Vec<usize>,
    /// What the fake swapchain's acquires and presents returned, as `Swapchain::present_signal`.
    signal: PresentSignal,
    /// With `Some(depth_device)`, each submit packs, plans and draws as the backend does with the
    /// opaque path on: `choose_packing`, `pack_frame` into the kept `runs`, the line routes and
    /// `plan_draws` into `sink`, with the damage plan of the frame's layout.
    opaque: Option<bool>,
    runs: Vec<Run>,
    routes: LineRoutes,
    /// What the last opaque submit's plan did, as counts.
    sink: Sink,
    /// The layout of the last opaque submit.
    layout: FrameLayout,
}

/// What a frame's plan did, as counts: no step is kept, so planning a frame allocates nothing.
#[derive(Default)]
struct Sink {
    pass_a: bool,
    binds: usize,
    draws: usize,
}

impl Sink {
    fn take(&mut self, step: Step) {
        match step {
            Step::Bind { pipeline, .. } => {
                self.binds += 1;
                self.pass_a |= pipeline == PipelineRef::Opaque(RenderPassUse::ColourDepth);
            }
            Step::Draw { .. } => self.draws += 1,
            Step::GlyphBase(_) | Step::GlassBase(_) => {}
            Step::Texture(_) => {}
        }
    }
}

impl FakeOps {
    fn new() -> Self {
        Self {
            calls: Vec::new(),
            swapchain: Some(PORTRAIT),
            surface: PORTRAIT,
            fences: VecDeque::new(),
            acquires: VecDeque::new(),
            presents: VecDeque::new(),
            suboptimal: false,
            surface_fails: false,
            submits: VecDeque::new(),
            next_image: 0,
            warnings: Vec::new(),
            abandoned: Vec::new(),
            scene: Scene::default(),
            ring: Ring::new(1 << 16, FRAMES_IN_FLIGHT),
            ring_bytes: vec![0; 1 << 16],
            batches: Vec::new(),
            damage: None,
            partial: None,
            history: ImageHistory::default(),
            passes: Vec::new(),
            own_damage: Vec::new(),
            not_presented: 0,
            present_rects: Vec::new(),
            signal: PresentSignal::default(),
            opaque: None,
            runs: Vec::new(),
            routes: LineRoutes::new(),
            sink: Sink::default(),
            layout: FrameLayout::Plain,
        }
    }

    /// A fake whose submits take the opaque path (`opaque`), with the partial redraw path too, in
    /// a ring large enough for the split frames of the tests' scenes.
    fn with_opaque(depth_device: bool) -> Self {
        let mut ops = Self::with_partial();
        ops.opaque = Some(depth_device);
        ops.ring = Ring::new(1 << 20, FRAMES_IN_FLIGHT);
        ops.ring_bytes = vec![0; 1 << 20];
        ops
    }

    /// One submit of the opaque path: what `VulkanBackend::write_instances`, `pass_plan` and
    /// `draw_batches` do, through the same functions.
    fn submit_opaque(&mut self, frame: usize, image: u32, depth_device: bool) {
        let surface = Size {
            w: PORTRAIT.0,
            h: PORTRAIT.1,
        };
        let ask = PackingAsk {
            sequence_numbers: true,
            split: true,
            depth: depth_device,
        };
        let scene = &self.scene;
        let packing = choose_packing(ask, || frame_ordering(scene) == FrameOrdering::Depth);
        let bytes = &mut self.ring_bytes;
        let write = |at: u64, data: &[u8]| {
            bytes[at as usize..at as usize + data.len()].copy_from_slice(data);
        };
        let facts = FrameFacts {
            surface,
            clear: Rgba(0, 0, 0, 255),
            atlas_uploaded: false,
        };
        let tracking = self.partial.as_mut().map(|partial| partial.tracking(facts));
        let request = PackRequest {
            ring: &self.ring,
            frame: frame as u32,
            scene,
            glass: GlassForm::Fallback,
            packing,
            surface,
        };
        let packed = pack_frame(request, tracking, write, &mut self.runs);
        self.layout = FrameLayout::of(&packed);
        if let (Some(partial), Some(damage)) = (self.partial.as_ref(), packed.damage) {
            self.own_damage.push(damage);
            let plan = self.layout.pass_plan(partial.plan(&self.history, image));
            self.passes.push(PassCommands::of(plan, PORTRAIT));
        }
        self.scene.batches_into(&mut self.batches);
        let kept_lines = packed.arrays[kind_index(Kind::Line)].1;
        self.routes.fill(&self.scene, surface, kept_lines);
        self.sink = Sink::default();
        let plan = DrawPlan {
            layout: self.layout,
            set: PipelineSet::Clamped,
            atlases: crate::frame::AtlasUse {
                grey: true,
                color: true,
            },
            glass: GlassForm::Fallback,
            counts: packed.arrays.map(|(_, count)| count),
            runs: &self.runs,
            routes: &self.routes,
            textures: crate::draw_plan::PictureTextures {
                pictures: &self.scene.pictures,
                held: crate::backend::SlotSet::new(),
            },
        };
        plan_draws(&plan, &self.batches, &mut |step| self.sink.take(step));
    }

    /// A fake whose submits take the partial redraw path, on a swapchain of three images.
    fn with_partial() -> Self {
        let mut ops = Self::new();
        let mut partial = PartialRedraw::bare();
        ops.history = partial.new_swapchain(3).0;
        ops.partial = Some(partial);
        ops
    }

    fn take_calls(&mut self) -> Vec<Call> {
        std::mem::take(&mut self.calls)
    }

    fn surface_queries(&self) -> usize {
        self.calls.iter().filter(|c| **c == SurfaceQuery).count()
    }
}

impl FrameOps for FakeOps {
    fn recreate_swapchain(&mut self) -> Result<(), RenderError> {
        self.calls.push(Recreate);
        self.swapchain = Some(self.surface);
        if let Some(partial) = self.partial.as_mut() {
            // As the backend does with each swapchain it makes.
            self.history = partial.new_swapchain(3).0;
        }
        // A new swapchain has had no acquire and no present.
        self.signal = PresentSignal::default();
        Ok(())
    }

    fn swapchain_extent(&self) -> Option<(u32, u32)> {
        self.swapchain
    }

    fn surface_extent(&mut self) -> Result<(u32, u32), RenderError> {
        self.calls.push(SurfaceQuery);
        if self.surface_fails {
            return Err(RenderError::SurfaceLost);
        }
        Ok(self.surface)
    }

    fn wait_fence(&mut self, frame: usize) -> Result<(), vk::Result> {
        self.calls.push(Wait(frame));
        self.fences.pop_front().unwrap_or(Ok(()))
    }

    unsafe fn acquire(&mut self, frame: usize) -> Result<(u32, bool), vk::Result> {
        self.calls.push(Acquire(frame));
        let image = self.next_image;
        let result = self.acquires.pop_front().unwrap_or_else(|| {
            self.next_image = (image + 1) % 3;
            Ok((image, self.suboptimal))
        });
        if let Ok((_, suboptimal)) = result {
            self.signal.after_acquire(suboptimal);
        }
        result
    }

    unsafe fn submit(
        &mut self,
        frame: usize,
        image: u32,
        uploads: &[TextureUpload],
    ) -> Result<FrameStats, RenderError> {
        self.calls.push(Submit {
            frame,
            image,
            uploads: uploads.len(),
        });
        let bytes = &mut self.ring_bytes;
        let write = |at: u64, data: &[u8]| {
            bytes[at as usize..at as usize + data.len()].copy_from_slice(data);
        };
        if let Some(depth_device) = self.opaque {
            self.submit_opaque(frame, image, depth_device);
        } else if let Some(partial) = self.partial.as_mut() {
            let facts = FrameFacts {
                surface: Size {
                    w: PORTRAIT.0,
                    h: PORTRAIT.1,
                },
                clear: Rgba(0, 0, 0, 255),
                atlas_uploaded: false,
            };
            let tracking = Some(partial.tracking(facts));
            let packed = pack_with(
                &self.ring,
                frame as u32,
                (&self.scene, GlassForm::Fallback),
                tracking,
                write,
            );
            self.own_damage
                .push(packed.damage.expect("a tracker was given"));
            let plan = partial.plan(&self.history, image);
            self.passes.push(PassCommands::of(plan, PORTRAIT));
        } else if let Some(tracker) = self.damage.as_mut() {
            let facts = FrameFacts {
                surface: Size {
                    w: PORTRAIT.0,
                    h: PORTRAIT.1,
                },
                clear: Rgba(0, 0, 0, 255),
                atlas_uploaded: false,
            };
            pack_with(
                &self.ring,
                frame as u32,
                (&self.scene, GlassForm::Fallback),
                Some((&mut *tracker, facts)),
                write,
            );
            // The image's region is read before the frame joins the history.
            let last = Some(tracker.committed()).filter(|&n| n > 0);
            let _region = tracker.region_for_image(last);
            tracker.commit();
        } else {
            pack_instances(
                &self.ring,
                frame as u32,
                &self.scene,
                GlassForm::Fallback,
                write,
            );
        }
        self.scene.batches_into(&mut self.batches);
        self.submits.pop_front().unwrap_or(Ok(()))?;
        Ok(FrameStats {
            record_and_submit_us: 7,
            ..FrameStats::default()
        })
    }

    unsafe fn present(&mut self, image: u32) -> Result<bool, vk::Result> {
        self.calls.push(Present(image));
        if let Some(partial) = self.partial.as_ref() {
            // As `Draw::present`: before the loop's `commit_frame` hook, so the frame is pending.
            let target = PresentTarget {
                extent: PORTRAIT,
                pre_transform: vk::SurfaceTransformFlagsKHR::IDENTITY,
                signal: self.signal,
            };
            let rects = select_present_region(
                true,
                partial.frame_damage(),
                Some(&target),
                RegionOrigin::TopLeft,
            )
            .map_or(0, |r| r.rects().len());
            self.present_rects.push(rects);
        }
        let result = self.presents.pop_front().unwrap_or(Ok(self.suboptimal));
        self.signal.after_present(result);
        result
    }

    fn commit_frame(&mut self, image: u32) {
        if let Some(partial) = self.partial.as_mut() {
            partial.commit(&mut self.history, image);
        }
    }

    fn fail_frame(&mut self) {
        self.not_presented += 1;
        if let Some(partial) = self.partial.as_mut() {
            partial.fail();
        }
    }

    unsafe fn abandon(&mut self, frame: usize, image: u32) {
        self.abandoned.push((frame, image));
    }

    fn warn(&mut self, kind: &'static str) {
        self.warnings.push(kind);
    }
}

fn region() -> TextureUpload {
    TextureUpload::Region {
        x: 0,
        y: 0,
        w: 1,
        h: 1,
        data: vec![1],
    }
}

fn drawn(frame: usize, image: u32, uploads: usize) -> [Call; 4] {
    [
        Wait(frame),
        Acquire(frame),
        Submit {
            frame,
            image,
            uploads,
        },
        Present(image),
    ]
}

fn stale(flow: &FrameLoop, ops: &FakeOps) -> bool {
    let (w, h) = PORTRAIT;
    flow.stale(ops.swapchain, Size { w, h })
}

#[test]
fn frames_in_flight_take_turns() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::new());
    for _ in 0..3 {
        let stats = flow.draw(&mut ops).expect("drawn");
        assert_eq!(stats.record_and_submit_us, 7);
    }
    let calls = ops.take_calls();
    assert_eq!(calls[..4], drawn(0, 0, 0));
    assert_eq!(calls[4..8], drawn(1, 1, 0));
    assert_eq!(calls[8..], drawn(0, 2, 0));
    assert!(!stale(&flow, &ops));
}

#[test]
fn no_swapchain_is_created_before_drawing() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::new());
    ops.swapchain = None;
    flow.draw(&mut ops).expect("drawn");
    assert_eq!(ops.calls[0], Recreate);
    assert_eq!(ops.calls[1..], drawn(0, 0, 0));
}

#[test]
fn fence_timeout_skips_the_frame_and_keeps_its_uploads() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::new());
    flow.pending.push(region());
    ops.fences.push_back(Err(vk::Result::TIMEOUT));
    let stats = flow.draw(&mut ops).expect("skipped, not failed");
    assert_eq!(stats, FrameStats::default());
    // Nothing acquired, so the frame's semaphore and fence are as they were.
    assert_eq!(ops.take_calls(), [Wait(0)]);
    assert_eq!(ops.warnings, [WARN_FENCE_TIMEOUT]);
    assert_eq!(flow.pending, [region()]);
    // The next frame uses the same frame in flight and records the kept upload, whose
    // byte is wiped once recorded.
    let wiped = crate::backend::wiped_by(|| {
        flow.draw(&mut ops).expect("drawn");
    });
    assert_eq!(ops.take_calls(), drawn(0, 0, 1));
    assert!(flow.pending.is_empty());
    assert_eq!(wiped, 1);
}

#[test]
fn fence_errors_fail_the_frame() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::new());
    flow.pending.push(region());
    ops.fences.push_back(Err(vk::Result::ERROR_DEVICE_LOST));
    assert!(matches!(flow.draw(&mut ops), Err(RenderError::Device(-4))));
    assert_eq!(flow.pending, [region()]);
}

#[test]
fn acquire_timeout_skips_the_frame_and_keeps_its_uploads() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::new());
    flow.pending.push(region());
    ops.acquires.push_back(Err(vk::Result::NOT_READY));
    assert_eq!(flow.draw(&mut ops).expect("skipped"), FrameStats::default());
    assert_eq!(ops.take_calls(), [Wait(0), Acquire(0)]);
    assert_eq!(ops.warnings, [WARN_ACQUIRE_TIMEOUT]);
    assert_eq!(flow.pending, [region()]);
    flow.draw(&mut ops).expect("drawn");
    assert_eq!(ops.take_calls(), drawn(0, 0, 1));
}

#[test]
fn acquire_out_of_date_recreates_and_retries_once() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::new());
    ops.acquires.push_back(Err(OUT_OF_DATE));
    flow.draw(&mut ops).expect("drawn after one retry");
    assert_eq!(
        ops.take_calls(),
        [
            Wait(0),
            Acquire(0),
            Recreate,
            Acquire(0),
            Submit {
                frame: 0,
                image: 0,
                uploads: 0
            },
            Present(0),
        ]
    );

    // Out of date again after the recreate: the frame fails, its uploads stay.
    flow.pending.push(region());
    ops.acquires.extend([Err(OUT_OF_DATE), Err(OUT_OF_DATE)]);
    assert!(matches!(flow.draw(&mut ops), Err(RenderError::OutOfDate)));
    assert_eq!(
        ops.take_calls(),
        [Wait(1), Acquire(1), Recreate, Acquire(1)]
    );
    assert_eq!(flow.pending, [region()]);
    // Nothing reached the screen: the frame is stale, and the next draw (or a redraw)
    // starts with a fresh swapchain.
    assert!(flow.recreate);
    assert!(stale(&flow, &ops));
    flow.redraw(&mut ops).expect("drawn");
    let calls = ops.take_calls();
    assert_eq!(calls[0], Recreate);
    assert_eq!(calls[1..], drawn(1, 1, 1));
    assert!(!stale(&flow, &ops));
}

#[test]
fn present_out_of_date_recreates_before_the_next_frame() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::new());
    ops.presents.push_back(Err(OUT_OF_DATE));
    flow.draw(&mut ops)
        .expect("submitted; only the present failed");
    assert!(
        stale(&flow, &ops),
        "the frame went to an outdated swapchain"
    );
    ops.take_calls();
    flow.draw(&mut ops).expect("drawn");
    assert_eq!(ops.calls[0], Recreate);
    assert_eq!(ops.calls[1..], drawn(1, 1, 0));
    assert!(!stale(&flow, &ops));
}

#[test]
fn present_errors_fail_the_frame() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::new());
    ops.presents
        .push_back(Err(vk::Result::ERROR_SURFACE_LOST_KHR));
    assert!(matches!(flow.draw(&mut ops), Err(RenderError::SurfaceLost)));
}

/// O-M15: Android 10+ reports SUBOPTIMAL on every acquire and present while the
/// pre-transform differs from the window's transform hint (in landscape). The surface is
/// asked once per swapchain whether its size changed, not twice per frame.
#[test]
fn suboptimal_at_the_same_size_is_checked_once_per_swapchain() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::new());
    ops.suboptimal = true;
    for _ in 0..5 {
        flow.draw(&mut ops).expect("drawn");
    }
    assert_eq!(ops.surface_queries(), 1);
    assert!(!ops.calls.contains(&Recreate));
    assert!(!stale(&flow, &ops));
    // A new swapchain (here after a resize) is checked again.
    flow.replaced();
    ops.calls.clear();
    for _ in 0..5 {
        flow.draw(&mut ops).expect("drawn");
    }
    assert_eq!(ops.surface_queries(), 1);
}

#[test]
fn suboptimal_at_a_new_size_recreates_before_the_next_frame() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::new());
    ops.surface = LANDSCAPE;
    ops.acquires.push_back(Ok((0, true)));
    flow.draw(&mut ops).expect("this frame is drawn anyway");
    assert_eq!(ops.surface_queries(), 1);
    assert!(flow.recreate);
    ops.take_calls();
    flow.draw(&mut ops).expect("drawn");
    assert_eq!(ops.calls[0], Recreate);
    assert_eq!(ops.swapchain, Some(LANDSCAPE));
}

#[test]
fn suboptimal_present_at_a_new_size_recreates_too() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::new());
    ops.surface = LANDSCAPE;
    ops.presents.push_back(Ok(true));
    flow.draw(&mut ops).expect("drawn");
    assert!(flow.recreate);
}

/// The host reports a window drawn once its frame was presented, so only a present that
/// went through counts: never a skipped frame, a failed submit or an outdated present.
#[test]
fn only_presented_frames_are_counted() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::new());
    assert_eq!(flow.presented(), 0);
    flow.draw(&mut ops).expect("drawn");
    assert_eq!(flow.presented(), 1);
    // Suboptimal still shows the frame.
    ops.presents.push_back(Ok(true));
    flow.draw(&mut ops).expect("drawn");
    assert_eq!(flow.presented(), 2);
    ops.fences.push_back(Err(vk::Result::TIMEOUT));
    flow.draw(&mut ops).expect("skipped at the fence");
    ops.acquires.push_back(Err(vk::Result::NOT_READY));
    flow.draw(&mut ops).expect("skipped at the acquire");
    ops.presents.push_back(Err(OUT_OF_DATE));
    flow.draw(&mut ops).expect("present out of date");
    assert_eq!(flow.presented(), 2);
    // A redraw that presents counts like a draw.
    flow.redraw(&mut ops)
        .expect("redrawn after the outdated present");
    assert_eq!(flow.presented(), 3);
    ops.submits.push_back(Err(RenderError::Device(-2)));
    assert!(flow.draw(&mut ops).is_err());
    assert_eq!(flow.presented(), 3);
}

/// A skipped frame is not on screen; an app that draws only on change sends no other
/// frame, so it counts as stale and is drawn again.
#[test]
fn a_skipped_frame_is_stale_until_drawn() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::new());
    ops.fences.push_back(Err(vk::Result::TIMEOUT));
    flow.draw(&mut ops).expect("skipped");
    assert!(stale(&flow, &ops));
    ops.take_calls();
    flow.redraw(&mut ops).expect("drawn");
    // Nothing about the swapchain changed, so it is kept.
    assert_eq!(ops.take_calls(), drawn(0, 0, 0));
    assert!(!stale(&flow, &ops));
}

#[test]
fn a_skipped_frame_without_a_surface_is_not_stale() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::new());
    ops.fences.push_back(Err(vk::Result::TIMEOUT));
    flow.draw(&mut ops).expect("skipped");
    // The surface lost its area (the window is going away): nothing could be shown.
    ops.swapchain = None;
    assert!(!stale(&flow, &ops));
}

/// O-M15: the memo lasts one swapchain; a present that finds the swapchain out of date
/// replaces it, and the new one is checked again.
#[test]
fn suboptimal_is_checked_again_after_present_out_of_date() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::new());
    ops.suboptimal = true;
    flow.draw(&mut ops).expect("drawn");
    assert_eq!(ops.surface_queries(), 1);
    ops.presents.push_back(Err(OUT_OF_DATE));
    flow.draw(&mut ops).expect("drawn; only the present failed");
    assert_eq!(ops.surface_queries(), 1, "still the same swapchain");
    flow.draw(&mut ops).expect("drawn");
    assert!(ops.calls.contains(&Recreate));
    assert_eq!(ops.surface_queries(), 2);
}

/// The image is acquired by then, so the frame must go on: a failed size check only
/// schedules a recreate.
#[test]
fn a_failed_size_check_after_acquire_still_draws_the_frame() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::new());
    ops.surface_fails = true;
    ops.acquires.push_back(Ok((0, true)));
    flow.draw(&mut ops).expect("drawn");
    assert_eq!(
        ops.take_calls()[1..],
        [
            Acquire(0),
            SurfaceQuery,
            Submit {
                frame: 0,
                image: 0,
                uploads: 0
            },
            Present(0),
        ]
    );
    assert!(flow.recreate);
    // The same after the present.
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::new());
    ops.surface_fails = true;
    ops.presents.push_back(Ok(true));
    flow.draw(&mut ops).expect("drawn");
    assert!(flow.recreate);
}

/// A submit that fails after the acquire leaves the frame's semaphore signalled (and
/// maybe its fence reset): drawing with it again would be invalid, so later draws fail.
#[test]
fn an_error_after_acquire_poisons_the_loop() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::new());
    ops.submits.push_back(Err(RenderError::Device(-2)));
    assert!(matches!(flow.draw(&mut ops), Err(RenderError::Device(-2))));
    ops.take_calls();
    for _ in 0..2 {
        assert!(matches!(flow.draw(&mut ops), Err(RenderError::Device(_))));
        assert!(matches!(flow.redraw(&mut ops), Err(RenderError::Device(_))));
    }
    assert!(
        ops.calls.is_empty(),
        "no Vulkan call after the error: {:?}",
        ops.calls
    );
}

/// The acquired image of a frame whose submit failed is never presented, so the loop hands it
/// back before it poisons itself; a frame that was submitted hands nothing back.
#[test]
fn a_failed_submit_abandons_its_image() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::new());
    flow.draw(&mut ops).expect("drawn");
    assert!(ops.abandoned.is_empty());
    ops.submits.push_back(Err(RenderError::Device(-2)));
    assert!(flow.draw(&mut ops).is_err());
    // The second frame slot, and the image the fake handed out for it.
    assert_eq!(ops.abandoned, [(1, 1)]);
    // The poisoned loop acquires nothing more, so it abandons nothing more.
    assert!(flow.draw(&mut ops).is_err());
    assert_eq!(ops.abandoned.len(), 1);
}

/// O-M17: a stale frame is redrawn every 16 ms for a while; while the surface still
/// reports the swapchain's size, rebuilding the swapchain gains nothing.
#[test]
fn redraw_recreates_only_when_the_size_differs_or_a_recreate_is_pending() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::new());
    flow.draw(&mut ops).expect("drawn");
    ops.take_calls();

    // The surface still has the swapchain's size: nothing would change.
    flow.redraw(&mut ops).expect("nothing to do");
    assert_eq!(ops.take_calls(), [SurfaceQuery]);

    // The surface reports its new size now.
    ops.surface = LANDSCAPE;
    flow.redraw(&mut ops).expect("redrawn");
    let calls = ops.take_calls();
    assert_eq!(calls[..2], [SurfaceQuery, Recreate]);
    assert_eq!(calls[2..], drawn(1, 1, 0));

    // A recreate already pending needs no query.
    ops.presents.push_back(Err(OUT_OF_DATE));
    flow.draw(&mut ops).expect("drawn");
    ops.take_calls();
    flow.redraw(&mut ops).expect("redrawn");
    let calls = ops.take_calls();
    assert_eq!(calls[0], Recreate);
    assert_eq!(calls[1..], drawn(1, 0, 0));
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

/// A screenful of cards: shadow, card, a line of text, and a quad over the text (a new
/// layer per card).
fn cards() -> Scene {
    cards_in(Rgba(10, 20, 30, 255))
}

/// [`cards`] in the colour `ink`, under a glass bar whose fallback is that colour.
fn cards_in(ink: Rgba) -> Scene {
    let mut s = Scene::default();
    for row in 0..20 {
        let y = row as f32 * 100.0;
        s.push_shadow(Shadow {
            bounds: rect(10.0, y + 2.0, 300.0, 80.0),
            radius: 8.0,
            blur: 4.0,
            color: ink,
        });
        let quad = |bounds| Quad {
            bounds,
            radii: [8.0; 4],
            fill: ink,
            border_width: 0.0,
            border: ink,
        };
        s.push_quad(quad(rect(10.0, y, 300.0, 80.0)));
        for g in 0..12 {
            s.push_glyph(Glyph {
                bounds: rect(20.0 + g as f32 * 9.0, y + 10.0, 8.0, 12.0),
                uv: rect(0.0, 0.0, 8.0, 12.0),
                color: ink,
            });
        }
        s.push_quad(quad(rect(20.0, y + 10.0, 40.0, 12.0)));
    }
    let bar = rect(10.0, 40.0, 300.0, 60.0);
    s.push_glass(crate::scene::Glass {
        fallback: ink,
        ..crate::test_support::glass_at(bar)
    });
    s
}

/// O-M16: once the reused buffers have grown, a frame of an unchanged scene touches the
/// heap neither for its instances nor for its batches.
#[test]
fn steady_frames_allocate_nothing() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::new());
    ops.scene = cards();
    ops.calls.reserve(1000);
    for _ in 0..3 {
        flow.draw(&mut ops).expect("warm-up frame");
    }
    assert!(ops.batches.len() > 20, "{} batches", ops.batches.len());
    let ops_count = heap_ops(|| {
        for _ in 0..10 {
            flow.draw(&mut ops).expect("steady frame");
        }
    });
    assert_eq!(ops_count, 0, "heap operations in 10 steady frames");
}

/// The partial redraw stage packs in draw order and hashes every instance; once the reused
/// buffers have grown, that costs no heap operation either, on frames that change.
#[test]
fn steady_frames_with_damage_allocate_nothing() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::new());
    let mut other = cards_in(Rgba(200, 100, 50, 255));
    ops.scene = cards();
    ops.damage = Some(DamageTracker::new());
    ops.calls.reserve(1000);
    for _ in 0..3 {
        flow.draw(&mut ops).expect("warm-up frame");
        std::mem::swap(&mut ops.scene, &mut other);
    }
    let instances: usize = ops.scene.instance_counts().iter().sum();
    let hashed = hash_calls();
    let ops_count = heap_ops(|| {
        for _ in 0..10 {
            flow.draw(&mut ops).expect("steady frame");
            std::mem::swap(&mut ops.scene, &mut other);
        }
    });
    assert_eq!(ops_count, 0, "heap operations in 10 frames with damage");
    assert_eq!(
        hash_calls() - hashed,
        10 * instances,
        "every instance of every frame is hashed"
    );
}

/// A card that never changes and a square at column `x`: each step moves only the square.
fn hopper(x: f32) -> Scene {
    let mut s = Scene::default();
    let quad = |bounds, fill| Quad {
        bounds,
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: fill,
    };
    s.push_quad(quad(rect(0.0, 0.0, 400.0, 60.0), Rgba(200, 0, 0, 100)));
    s.push_quad(quad(rect(x, 10.0, 20.0, 20.0), Rgba(0, 0, 255, 255)));
    s
}

/// The frames after the first cycle of images redraw a region with the LOAD pass, and the
/// first cycle clears: the loop's hooks give each image the number of its presented frame.
#[test]
fn presented_frames_give_their_images_a_number() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::with_partial());
    for step in 0..5 {
        ops.scene = hopper(step as f32 * 30.0);
        flow.draw(&mut ops).expect("drawn");
    }
    let loads: Vec<bool> = ops.passes.iter().map(|pass| pass.load).collect();
    assert_eq!(loads, [false, false, false, true, true]);
    // Frame numbers start at 1; images 0, 1, 2, 0, 1 took frames 1 to 5.
    let numbers: Vec<_> = (0..3).map(|image| ops.history.last_drawn(image)).collect();
    assert_eq!(numbers, [Some(4), Some(5), Some(3)]);
}

#[test]
fn a_failed_present_commits_no_frame() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::with_partial());
    for step in 0..5 {
        ops.scene = hopper(step as f32 * 30.0);
        flow.draw(&mut ops).expect("drawn");
    }
    assert!(ops.passes.last().is_some_and(|pass| pass.load));
    let committed = ops.partial.as_ref().map(PartialRedraw::committed);
    assert_eq!(ops.not_presented, 0);
    // This frame's present finds the swapchain out of date: it never reached the screen.
    ops.presents.push_back(Err(OUT_OF_DATE));
    ops.scene = hopper(200.0);
    flow.draw(&mut ops)
        .expect("submitted; only the present failed");
    assert_eq!(ops.not_presented, 1, "the loop reports the failed frame");
    assert_eq!(
        ops.partial.as_ref().map(PartialRedraw::committed),
        committed,
        "a frame that was not presented joins no history"
    );
    // The frame after it is full damage, and every image redraws in full for a while after it,
    // whatever the history says.
    for step in 0..3 {
        ops.scene = hopper(230.0 + step as f32 * 30.0);
        flow.draw(&mut ops).expect("drawn");
    }
    assert_eq!(ops.own_damage[ops.own_damage.len() - 3], Damage::Full);
    assert!(
        ops.passes[ops.passes.len() - 3..]
            .iter()
            .all(|pass| !pass.load)
    );
}

#[test]
fn a_failed_submit_is_not_presented() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::with_partial());
    for step in 0..4 {
        ops.scene = hopper(step as f32 * 30.0);
        flow.draw(&mut ops).expect("drawn");
    }
    let committed = ops.partial.as_ref().map(PartialRedraw::committed);
    ops.submits.push_back(Err(RenderError::Device(-2)));
    ops.scene = hopper(200.0);
    assert!(flow.draw(&mut ops).is_err());
    assert_eq!(ops.not_presented, 1);
    assert_eq!(
        ops.partial.as_ref().map(PartialRedraw::committed),
        committed
    );
}

#[test]
fn a_skipped_frame_is_neither_presented_nor_failed() {
    // A skipped frame hashed nothing, so it has nothing to commit or fail.
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::with_partial());
    ops.fences.push_back(Err(vk::Result::TIMEOUT));
    flow.draw(&mut ops).expect("skipped");
    ops.acquires.push_back(Err(vk::Result::NOT_READY));
    flow.draw(&mut ops).expect("skipped");
    assert_eq!(ops.not_presented, 0);
    assert!(ops.passes.is_empty());
}

/// The path that records the LOAD pass costs no heap operation per frame either: the plan, the
/// region and the history are plain values.
#[test]
fn steady_partial_frames_allocate_nothing() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::with_partial());
    ops.calls.reserve(1000);
    ops.passes.reserve(1000);
    ops.own_damage.reserve(1000);
    ops.present_rects.reserve(1000);
    ops.scene = hopper(0.0);
    let mut other = hopper(30.0);
    for _ in 0..8 {
        flow.draw(&mut ops).expect("warm-up frame");
        std::mem::swap(&mut ops.scene, &mut other);
    }
    let ops_count = heap_ops(|| {
        for _ in 0..10 {
            flow.draw(&mut ops).expect("steady frame");
            std::mem::swap(&mut ops.scene, &mut other);
        }
    });
    assert_eq!(ops_count, 0, "heap operations in 10 frames with a region");
    assert!(
        ops.passes[ops.passes.len() - 10..]
            .iter()
            .all(|pass| pass.load)
    );
    // The incremental present's region is built inside the same measured frames.
    assert!(
        ops.present_rects[ops.present_rects.len() - 10..]
            .iter()
            .all(|&rects| rects > 0),
        "every steady frame presented a region"
    );
}

/// [`cards`] with two lines on it, so a steady frame routes lines too.
fn lined_cards(ink: Rgba) -> Scene {
    let mut s = cards_in(ink);
    for y in [150.0, 450.0] {
        s.push_line(Line {
            from: [10.0, y],
            to: [300.0, y],
            width: 2.0,
            color: ink,
        });
    }
    s
}

/// The opaque path's frames cost no heap operation once the reused buffers (the runs, the
/// batches, the line routes, the damage tracker) have grown: packing split in depth mode, the
/// runs, the routes and the plan of pass A and pass B, with the region plan, in 10 frames.
#[test]
fn steady_frames_with_depth_allocate_nothing() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::with_opaque(true));
    ops.calls.reserve(1000);
    ops.passes.reserve(1000);
    ops.own_damage.reserve(1000);
    ops.present_rects.reserve(1000);
    ops.scene = lined_cards(Rgba(10, 20, 30, 255));
    let mut other = lined_cards(Rgba(200, 100, 50, 255));
    for _ in 0..6 {
        flow.draw(&mut ops).expect("warm-up frame");
        std::mem::swap(&mut ops.scene, &mut other);
    }
    assert_eq!(
        ops.layout,
        FrameLayout::Depth,
        "the frames are depth frames"
    );
    assert!(ops.sink.pass_a, "pass A drew the interiors");
    assert!(ops.sink.draws > 20, "{} draws", ops.sink.draws);
    let ops_count = heap_ops(|| {
        for _ in 0..10 {
            flow.draw(&mut ops).expect("steady frame");
            std::mem::swap(&mut ops.scene, &mut other);
        }
    });
    assert_eq!(ops_count, 0, "heap operations in 10 depth frames");
}

/// A depth frame redraws the whole surface whatever its image's damage says; the same frames
/// drawn in runs redraw the region, and both hash as the plain frames do.
#[test]
fn depth_frames_redraw_the_whole_surface() {
    let mut damage = Vec::new();
    let mut loads = Vec::new();
    for opaque in [None, Some(true), Some(false)] {
        let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::with_opaque(true));
        ops.opaque = opaque;
        for step in 0..6 {
            ops.scene = hopper(step as f32 * 30.0);
            flow.draw(&mut ops).expect("drawn");
        }
        let expected = match opaque {
            None => FrameLayout::Plain,
            Some(true) => FrameLayout::Depth,
            Some(false) => FrameLayout::Runs,
        };
        if opaque.is_some() {
            assert_eq!(ops.layout, expected);
        }
        loads.push(ops.passes.iter().map(|pass| pass.load).collect::<Vec<_>>());
        damage.push(ops.own_damage);
    }
    // The first cycle of images clears; after it the plain and the runs frames load a region.
    assert_eq!(loads[0], [false, false, false, true, true, true]);
    assert_eq!(loads[2], loads[0], "runs frames redraw the region");
    assert_eq!(loads[1], [false; 6], "depth frames redraw the surface");
    assert_eq!(damage[1], damage[0], "a depth frame hashes as a plain one");
    assert_eq!(damage[2], damage[0]);
}

/// The present of each frame sees the frame's own region: none for the first frame, which is
/// full damage, then the old and the new place of the square.
#[test]
fn a_present_sees_the_frames_own_region() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::with_partial());
    for step in 0..5 {
        ops.scene = hopper(step as f32 * 30.0);
        flow.draw(&mut ops).expect("drawn");
    }
    assert_eq!(ops.present_rects, [0, 2, 2, 2, 2]);
    // A frame whose present failed leaves the next frame without a region: it is full damage.
    ops.presents.push_back(Err(OUT_OF_DATE));
    ops.scene = hopper(200.0);
    flow.draw(&mut ops)
        .expect("submitted; only the present failed");
    ops.scene = hopper(230.0);
    flow.draw(&mut ops).expect("drawn");
    assert_eq!(ops.present_rects[5..], [2, 0]);
}

/// A present that returned `SUBOPTIMAL` (the sign of a rotated window) holds back the region of
/// the next present only; a plain one after it gives the region back.
#[test]
fn a_suboptimal_present_withholds_the_next_region() {
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::with_partial());
    ops.presents.extend([Ok(false), Ok(false), Ok(true)]);
    for step in 0..6 {
        ops.scene = hopper(step as f32 * 30.0);
        flow.draw(&mut ops).expect("drawn");
    }
    assert_eq!(ops.present_rects, [0, 2, 2, 0, 2, 2]);
}

/// With every acquire and present `SUBOPTIMAL`, no present carries a region.
#[test]
fn a_rotated_window_passes_no_region() {
    // Steady rotated frames: every present returns `SUBOPTIMAL` (the documented signal), while
    // each acquire is plain.
    let (mut flow, mut ops) = (FrameLoop::default(), FakeOps::with_partial());
    ops.suboptimal = false;
    ops.presents.extend([Ok(true); 5]);
    for step in 0..5 {
        ops.scene = hopper(step as f32 * 30.0);
        flow.draw(&mut ops).expect("drawn");
    }
    assert_eq!(ops.present_rects, [0; 5]);
}
