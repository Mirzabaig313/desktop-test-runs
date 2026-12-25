use std::time::{Duration, Instant};

use ash::vk::{self, Handle};

use super::*;
use crate::clip::PixelRect;
use crate::color::Rgba;
use crate::damage::{Damage, DamageTracker, FrameFacts, hash_calls};
use crate::draw_plan::GlassForm;
use crate::geometry::{Rect, Size};
use crate::pack::{Ring, pack_with};
use crate::renderer_config::{IdentityCheck, RendererConfig, RendererStage, StageChoice};
use crate::scene::{Quad, Scene};
use crate::vulkan::pipelines::AttachmentPlan;
use crate::vulkan::present_region::{
    PresentRegion, PresentSignal, PresentTarget, select_present_region,
};
use crate::vulkan::surface::RegionOrigin;

const SURFACE: (u32, u32) = (1080, 2400);
const FORMAT: vk::Format = vk::Format::R8G8B8A8_SRGB;
const IDENTITY: vk::SurfaceTransformFlagsKHR = vk::SurfaceTransformFlagsKHR::IDENTITY;

fn facts() -> FrameFacts {
    FrameFacts {
        surface: Size {
            w: SURFACE.0,
            h: SURFACE.1,
        },
        clear: Rgba(0, 0, 0, 255),
        atlas_uploaded: false,
    }
}

fn quad(x: f32, y: f32, w: f32, h: f32, fill: Rgba) -> Quad {
    Quad {
        bounds: Rect { x, y, w, h },
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: fill,
    }
}

/// A translucent card across a row, with a square at each end at the given columns: the card
/// never changes, so only the squares are damage and the card shows through the gap between.
fn row(left: f32, right: f32) -> Scene {
    let mut scene = Scene::default();
    scene.push_quad(quad(0.0, 0.0, 400.0, 60.0, Rgba(200, 0, 0, 100)));
    scene.push_quad(quad(left, 10.0, 20.0, 20.0, Rgba(0, 0, 255, 255)));
    scene.push_quad(quad(right, 10.0, 20.0, 20.0, Rgba(0, 0, 255, 255)));
    scene
}

/// The damage of `after` against `before`, the second frame of a tracker.
fn damage_between(before: &Scene, after: &Scene) -> Damage {
    let mut tracker = DamageTracker::new();
    tracker.track(before, facts());
    tracker.commit();
    tracker.track(after, facts())
}

/// Hashes `scene` through the packer, as a submit does, and returns the frame's own damage.
fn hash_frame(partial: &mut PartialRedraw, scene: &Scene) -> Damage {
    hash_frame_with(partial, scene, true, false)
}

/// [`hash_frame`] for a frame that may not be the app's, and may hold an atlas upload.
fn hash_frame_with(
    partial: &mut PartialRedraw,
    scene: &Scene,
    app_frame: bool,
    uploaded: bool,
) -> Damage {
    let base = facts();
    let tracking = partial
        .frame_facts(app_frame, base.surface, base.clear, uploaded)
        .map(|facts| partial.tracking(facts));
    let ring = Ring::new(1 << 16, 2);
    let packed = pack_with(&ring, 0, (scene, GlassForm::Fallback), tracking, |_, _| {});
    packed.damage.unwrap_or(Damage::Full)
}

fn region_box(damage: Damage) -> PixelRect {
    match damage {
        Damage::Region(region) => region.bounds(),
        Damage::Full => panic!("expected a region, got full damage"),
    }
}

fn holds(rect: &PixelRect, (x, y): (u32, u32)) -> bool {
    x >= rect.x && x < rect.x + rect.w && y >= rect.y && y < rect.y + rect.h
}

fn whole_surface() -> PixelRect {
    PixelRect {
        x: 0,
        y: 0,
        w: SURFACE.0,
        h: SURFACE.1,
    }
}

#[test]
fn full_damage_records_the_clear_pass() {
    let commands = PassCommands::of(PassPlan::of(Damage::Full), SURFACE);
    assert!(!commands.load, "full damage uses the pass that clears");
    assert_eq!(commands.barrier, None, "the clear pass needs no barrier");
    assert_eq!(commands.area, whole_surface());
    assert_eq!(commands.scissor, whole_surface());
    assert_eq!(
        commands.clear, None,
        "the pass clears by its load operation"
    );
}

#[test]
fn a_region_records_load_with_its_scissor() {
    let damage = damage_between(&row(10.0, 360.0), &row(30.0, 340.0));
    let bounds = region_box(damage);
    let commands = PassCommands::of(PassPlan::of(damage), SURFACE);
    assert!(commands.load);
    assert_eq!(commands.area, bounds, "the render area is the box");
    assert_eq!(commands.scissor, bounds, "the scissor is the box");
    assert_ne!(commands.scissor, whole_surface());
}

#[test]
fn the_load_pass_keeps_the_production_dependency() {
    // The LOAD pass is made from the plan the module names, and render pass compatibility needs
    // identical subpass dependencies, so it must carry the production pass's, field by field.
    let load = load_attachment(FORMAT).dependency();
    let production = AttachmentPlan::colour(FORMAT, vk::ImageLayout::PRESENT_SRC_KHR).dependency();
    assert_eq!(load.src_subpass, production.src_subpass);
    assert_eq!(load.dst_subpass, production.dst_subpass);
    assert_eq!(load.src_stage_mask, production.src_stage_mask);
    assert_eq!(load.dst_stage_mask, production.dst_stage_mask);
    assert_eq!(load.src_access_mask, production.src_access_mask);
    assert_eq!(load.dst_access_mask, production.dst_access_mask);
    assert_eq!(load.dependency_flags, production.dependency_flags);
    // The read is not in the dependency: the barrier before the pass grants it.
    assert_eq!(
        load.dst_access_mask,
        vk::AccessFlags::COLOR_ATTACHMENT_WRITE
    );
}

#[test]
fn the_load_pass_begins_in_the_barriers_layout() {
    let load = load_attachment(FORMAT);
    assert_eq!(load.load_op, vk::AttachmentLoadOp::LOAD);
    assert_eq!(load.final_layout, vk::ImageLayout::PRESENT_SRC_KHR);
    let damage = damage_between(&row(10.0, 360.0), &row(30.0, 340.0));
    let (_, to) = PassCommands::of(PassPlan::of(damage), SURFACE)
        .barrier
        .expect("a load pass starts with a barrier");
    assert_eq!(
        load.initial_layout,
        to.layout(),
        "a LOAD from UNDEFINED would make the kept pixels undefined"
    );
    assert_ne!(load.initial_layout, vk::ImageLayout::UNDEFINED);
}

#[test]
fn the_barrier_before_load_grants_colour_reads() {
    let damage = damage_between(&row(10.0, 360.0), &row(30.0, 340.0));
    let commands = PassCommands::of(PassPlan::of(damage), SURFACE);
    let (from, to) = commands.barrier.expect("a load pass starts with a barrier");
    // The acquired image holds `PRESENT_SRC_KHR`, and the submit waits for the acquire
    // semaphore at the colour attachment output stage, which is where the barrier starts.
    assert_eq!(from.layout(), vk::ImageLayout::PRESENT_SRC_KHR);
    assert_eq!(
        from.stage(),
        vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
    );
    assert_eq!(from.access(), vk::AccessFlags::empty());
    assert_eq!(to.layout(), vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL);
    assert_eq!(to.stage(), vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT);
    assert_eq!(
        to.access(),
        vk::AccessFlags::COLOR_ATTACHMENT_READ | vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
        "the load reads the colour the image holds"
    );
}

#[test]
fn the_clear_covers_the_gap_in_the_box() {
    // Two squares at the ends of a row hop in step: the damage is two groups of rectangles
    // with a strip of the translucent card between them, inside the box.
    let damage = damage_between(&row(10.0, 360.0), &row(30.0, 340.0));
    let Damage::Region(region) = damage else {
        panic!("a hop is a region");
    };
    let gap = (200, 20);
    assert!(
        region.rects().iter().all(|rect| !holds(rect, gap)),
        "the gap is in no rectangle"
    );
    let commands = PassCommands::of(PassPlan::of(damage), SURFACE);
    let clear = commands.clear.expect("a load pass clears");
    assert!(holds(&commands.area, gap), "the gap is in the box");
    assert!(holds(&clear, gap), "the clear covers the gap too");
    assert_eq!(clear, commands.area, "the clear is the render area");
    // Every pixel of the box is cleared: the draws cover the whole box and blend over it.
    assert_eq!(clear, region.bounds());
}

#[test]
fn an_empty_region_loads_one_pixel() {
    // Nothing changed since the image was drawn: a render area of no pixels is not allowed, so
    // the pass loads one pixel and changes none.
    let scene = row(10.0, 360.0);
    let damage = damage_between(&scene, &scene);
    assert_eq!(region_box(damage), PixelRect::EMPTY);
    let commands = PassCommands::of(PassPlan::of(damage), SURFACE);
    let one = PixelRect {
        x: 0,
        y: 0,
        w: 1,
        h: 1,
    };
    assert!(commands.load);
    assert_eq!((commands.area, commands.scissor), (one, one));
    assert_eq!(
        commands.clear, None,
        "clearing the pixel would need the batches"
    );
    assert!(commands.barrier.is_some(), "the load still reads the image");
}

#[test]
fn an_empty_region_draws_no_batch() {
    // The image already shows this frame, so no batch is recorded: a one-pixel pass that
    // cleared and drew nothing else would leave that pixel in the clear colour.
    let scene = row(10.0, 360.0);
    let empty = PassCommands::of(PassPlan::of(damage_between(&scene, &scene)), SURFACE);
    assert!(!empty.draws);
    let moved = damage_between(&row(10.0, 360.0), &row(30.0, 340.0));
    assert!(PassCommands::of(PassPlan::of(moved), SURFACE).draws);
    assert!(PassCommands::of(PassPlan::Clear, SURFACE).draws);
    assert!(!PassCommands::held().draws);
}

#[test]
fn a_load_plan_without_a_load_pass_clears() {
    let production = vk::RenderPass::from_raw(1);
    let load = vk::RenderPass::from_raw(2);
    let hold = vk::RenderPass::from_raw(3);
    let moved = PassPlan::of(damage_between(&row(10.0, 360.0), &row(30.0, 340.0)));
    let handles = |hold, load| PassHandles {
        hold,
        production,
        load,
    };
    // With a loading pass, a region loads with it.
    let (pass, commands) = choose_pass(moved, SURFACE, handles(None, Some(load)));
    assert_eq!((pass, commands.load), (load, true));
    // Without one the same plan is the production pass's clear, with its commands.
    let (pass, commands) = choose_pass(moved, SURFACE, handles(None, None));
    assert_eq!(
        (pass, commands.load, commands.barrier),
        (production, false, None)
    );
    assert_eq!(commands.area, whole_surface());
    // A box past the surface is a clear with the production pass, not a load.
    let (pass, commands) = choose_pass(moved, (100, 100), handles(None, Some(load)));
    assert_eq!((pass, commands.load), (production, false));
    // The look check's held frame keeps its own pass.
    let (pass, commands) = choose_pass(PassPlan::Clear, SURFACE, handles(Some(hold), None));
    assert_eq!((pass, commands), (hold, PassCommands::held()));
}

#[test]
fn a_box_outside_the_surface_is_a_clear() {
    // The region comes from a surface the swapchain no longer has: the render area would reach
    // past the framebuffer, so the frame is drawn in full.
    let damage = damage_between(&row(10.0, 360.0), &row(30.0, 340.0));
    let commands = PassCommands::of(PassPlan::of(damage), (100, 100));
    assert!(!commands.load);
    assert_eq!(commands.barrier, None);
    assert_eq!(commands.clear, None);
    assert_eq!(
        (commands.area.w, commands.area.h),
        (100, 100),
        "the clear pass covers the surface it was given"
    );
}

#[test]
fn a_new_swapchain_resets_every_image() {
    let mut partial = PartialRedraw::bare();
    let (mut history, short) = partial.new_swapchain(3);
    assert!(!short);
    // Three frames, one for each image, then a fourth that takes the first image again.
    for (image, step) in [0.0_f32, 1.0, 2.0, 3.0].into_iter().enumerate() {
        hash_frame(&mut partial, &row(10.0 + step, 360.0));
        assert!(matches!(
            partial.plan(&history, (image % 3) as u32),
            PassPlan::Clear | PassPlan::Load(_)
        ));
        partial.commit(&mut history, (image % 3) as u32);
    }
    assert!((0..3).all(|image| history.last_drawn(image).is_some()));
    // A new swapchain: its images start again, and the tracker forgets the frames.
    let (history, short) = partial.new_swapchain(3);
    assert!(!short);
    assert!((0..3).all(|image| history.last_drawn(image).is_none()));
    let own = hash_frame(&mut partial, &row(14.0, 360.0));
    assert_eq!(own, Damage::Full, "the first frame of a swapchain is full");
    for image in 0..3 {
        assert_eq!(partial.plan(&history, image), PassPlan::Clear);
    }
}

#[test]
fn an_image_takes_the_region_since_its_frame() {
    let mut partial = PartialRedraw::bare();
    let (mut history, _) = partial.new_swapchain(2);
    for (frame, left) in [10.0_f32, 30.0, 50.0, 70.0].into_iter().enumerate() {
        let image = (frame % 2) as u32;
        hash_frame(&mut partial, &row(left, 360.0));
        let plan = partial.plan(&history, image);
        // The first two frames meet images never drawn; the others redraw a region.
        assert_eq!(plan == PassPlan::Clear, frame < 2, "frame {frame}");
        partial.commit(&mut history, image);
    }
}

#[test]
fn an_untracked_frame_resets_its_image() {
    // A frame that did not come from the app (the retention check's marker) draws into the
    // image without the tracker: the image must not keep the frame number it had.
    let mut partial = PartialRedraw::bare();
    let (mut history, _) = partial.new_swapchain(2);
    hash_frame(&mut partial, &row(10.0, 360.0));
    partial.commit(&mut history, 0);
    assert!(history.last_drawn(0).is_some());
    partial.fail();
    partial.commit(&mut history, 0);
    assert_eq!(history.last_drawn(0), None);
    let own = hash_frame(&mut partial, &row(10.0, 360.0));
    assert_eq!(
        own,
        Damage::Full,
        "the next frame is full after an untracked one"
    );
}

#[test]
fn a_marker_frame_is_untracked() {
    // The retention check's frames are not the app's: no facts, so nothing is hashed, and the
    // frame after one is full damage.
    let mut partial = PartialRedraw::bare();
    let (mut history, _) = partial.new_swapchain(2);
    hash_frame(&mut partial, &row(10.0, 360.0));
    partial.commit(&mut history, 0);
    let base = facts();
    assert_eq!(
        partial.frame_facts(false, base.surface, base.clear, false),
        None
    );
    partial.commit(&mut history, 1);
    assert_eq!(history.last_drawn(1), None, "the marker's image is unknown");
    let next = hash_frame(&mut partial, &row(10.0, 360.0));
    assert_eq!(next, Damage::Full);
    // An app frame gets its facts, whatever came before.
    assert_eq!(
        partial.frame_facts(true, base.surface, base.clear, false),
        Some(base)
    );
}

#[test]
fn an_atlas_upload_makes_the_frame_full() {
    let mut partial = PartialRedraw::bare();
    let (mut history, _) = partial.new_swapchain(2);
    hash_frame(&mut partial, &row(10.0, 360.0));
    partial.commit(&mut history, 0);
    let unchanged = hash_frame_with(&mut partial, &row(10.0, 360.0), true, false);
    assert!(matches!(unchanged, Damage::Region(_)));
    partial.commit(&mut history, 1);
    // The same scene with an upload: a glyph's pixels changed under bytes that did not.
    let uploaded = hash_frame_with(&mut partial, &row(10.0, 360.0), true, true);
    assert_eq!(uploaded, Damage::Full);
}

#[test]
fn a_purge_makes_the_next_frame_full() {
    let mut partial = PartialRedraw::bare();
    let (mut history, _) = partial.new_swapchain(2);
    for image in [0, 1] {
        hash_frame(&mut partial, &row(10.0, 360.0));
        partial.commit(&mut history, image);
    }
    let unchanged = hash_frame(&mut partial, &row(10.0, 360.0));
    assert!(
        matches!(unchanged, Damage::Region(_)),
        "no purge, no change"
    );
    partial.commit(&mut history, 0);
    partial.purge();
    let after = hash_frame(&mut partial, &row(10.0, 360.0));
    assert_eq!(after, Damage::Full);
    assert_eq!(partial.plan(&history, 1), PassPlan::Clear);
}

#[test]
fn an_unknown_image_has_no_frame() {
    let history = ImageHistory::new(2);
    assert_eq!(history.last_drawn(2), None);
    let mut history = history;
    history.set(7, Some(3));
    assert_eq!(history.last_drawn(7), None, "no image 7 to keep a number");
}

/// The region a present of the frame just hashed passes, to a swapchain of this surface made with
/// the `IDENTITY` pre-transform whose last present and acquire were plain.
fn present_of(partial: &PartialRedraw) -> Option<PresentRegion> {
    let mut signal = PresentSignal::default();
    signal.after_acquire(false);
    signal.after_present(Ok(false));
    let target = PresentTarget {
        extent: SURFACE,
        pre_transform: IDENTITY,
        signal,
    };
    select_present_region(
        true,
        partial.frame_damage(),
        Some(&target),
        RegionOrigin::TopLeft,
    )
}

/// `(x, y, w, h)` of each rectangle of `damage`.
fn rect_boxes(damage: Damage) -> Vec<(u32, u32, u32, u32)> {
    match damage {
        Damage::Region(region) => region
            .rects()
            .iter()
            .map(|r| (r.x, r.y, r.w, r.h))
            .collect(),
        Damage::Full => panic!("expected a region, got full damage"),
    }
}

#[test]
fn the_region_lists_this_frames_rects() {
    let mut partial = PartialRedraw::bare();
    let (mut history, _) = partial.new_swapchain(3);
    // Each frame moves one square: the left one, then the right one, then the left one again.
    let frames = [
        row(10.0, 360.0),
        row(30.0, 360.0),
        row(30.0, 340.0),
        row(50.0, 340.0),
    ];
    let mut own = Damage::Full;
    for (frame, scene) in frames.iter().enumerate() {
        own = hash_frame(&mut partial, scene);
        if frame < frames.len() - 1 {
            partial.commit(&mut history, (frame % 3) as u32);
        }
    }
    // The last frame moved the left square from 30 to 50, and nothing else.
    let boxes: Vec<(i32, i32, u32, u32)> = present_of(&partial)
        .expect("a region")
        .rects()
        .iter()
        .map(|r| (r.offset.x, r.offset.y, r.extent.width, r.extent.height))
        .collect();
    let own_boxes: Vec<(i32, i32, u32, u32)> = rect_boxes(own)
        .into_iter()
        .map(|(x, y, w, h)| (x as i32, y as i32, w, h))
        .collect();
    assert_eq!(boxes, own_boxes);
    assert_eq!(boxes, [(30, 10, 20, 20), (50, 10, 20, 20)]);
    // The image behind it (image 0, drawn with frame 1) redraws the union of three frames,
    // which is more than this frame changed: the present must not pass that.
    let union = partial.plan(&history, 0);
    let PassPlan::Load(region) = union else {
        panic!("image 0 takes a region");
    };
    assert!(region.rects().len() > own_boxes.len());
}

#[test]
fn a_frame_that_failed_passes_no_region() {
    let mut partial = PartialRedraw::bare();
    let (mut history, _) = partial.new_swapchain(2);
    hash_frame(&mut partial, &row(10.0, 360.0));
    partial.commit(&mut history, 0);
    hash_frame(&mut partial, &row(30.0, 360.0));
    assert!(present_of(&partial).is_some());
    // The frame was not presented: no damage is pending, and the next frame is full damage.
    partial.fail();
    assert!(present_of(&partial).is_none());
    hash_frame(&mut partial, &row(50.0, 360.0));
    assert!(present_of(&partial).is_none());
}

const STAGE: RendererStage = RendererStage::PartialRedraw;

/// A config with the stage chosen as `choice`, and the lab override allowed or not.
fn config(choice: StageChoice, lab_override: bool) -> RendererConfig {
    RendererConfig::new()
        .with_stage(STAGE, choice)
        .with_lab_override(lab_override)
}

#[test]
fn the_choice_needs_the_stage_and_the_override() {
    assert!(!partial_redraw_choice(&RendererConfig::new()));
    // The override alone, or a stage left at its state, turns nothing on.
    assert!(!partial_redraw_choice(
        &RendererConfig::new().with_lab_override(true)
    ));
    assert!(!partial_redraw_choice(&config(StageChoice::Default, true)));
    assert!(!partial_redraw_choice(&config(StageChoice::Off, true)));
    // The stage on without the override is ignored: whether a device keeps its images is asked
    // in the lab first.
    assert!(!partial_redraw_choice(&config(StageChoice::On, false)));
    assert!(partial_redraw_choice(&config(StageChoice::On, true)));
    // The other stages do not turn it on, and it needs none of them.
    let others = RendererConfig::new()
        .with_stage(RendererStage::PositionCoordinates, StageChoice::On)
        .with_stage(RendererStage::ClampedClip, StageChoice::On)
        .with_lab_override(true);
    assert!(!partial_redraw_choice(&others));
    assert!(partial_redraw_choice(
        &others.with_stage(STAGE, StageChoice::On)
    ));
}

#[test]
fn incremental_present_stays_off_without_the_key() {
    // The extension is enabled only when its own key says so: a wrong region leaves stale
    // pixels, and the region's coordinates are not confirmed on a device. The stage, the
    // override and a partial check do not turn it on.
    for config in [
        RendererConfig::new(),
        config(StageChoice::On, true),
        config(StageChoice::On, false),
        config(StageChoice::Off, true),
        config(StageChoice::On, true).with_identity_check(IdentityCheck::Partial),
        config(StageChoice::On, true).with_incremental_present(false),
    ] {
        assert!(!incremental_present_choice(&config), "{config:?}");
    }
    // It is its own choice: the stage turns the pass that loads on, and nothing else.
    assert!(partial_redraw_choice(&config(StageChoice::On, true)));
}

#[test]
fn incremental_present_needs_key_stage_and_override() {
    let asked = |choice, lab_override| config(choice, lab_override).with_incremental_present(true);
    assert!(incremental_present_choice(&asked(StageChoice::On, true)));
    // Any one of the three missing leaves it off.
    assert!(!incremental_present_choice(&asked(StageChoice::On, false)));
    assert!(!incremental_present_choice(&asked(StageChoice::Off, true)));
    assert!(!incremental_present_choice(&asked(
        StageChoice::Default,
        true
    )));
    assert!(!incremental_present_choice(
        &RendererConfig::new().with_incremental_present(true)
    ));
    assert!(!incremental_present_choice(
        &RendererConfig::new()
            .with_lab_override(true)
            .with_incremental_present(true)
    ));
}

#[test]
fn an_unmet_need_of_incremental_present_is_counted() {
    let asked = |choice, lab_override| config(choice, lab_override).with_incremental_present(true);
    // The key and the override without the stage: counted, and the choice is off.
    for choice in [StageChoice::Default, StageChoice::Off] {
        assert!(incremental_present_needs_partial_redraw(&asked(
            choice, true
        )));
        assert!(!incremental_present_choice(&asked(choice, true)));
    }
    // The need is met, or the key is not read, or there is no key: nothing to count.
    assert!(!incremental_present_needs_partial_redraw(&asked(
        StageChoice::On,
        true
    )));
    assert!(!incremental_present_needs_partial_redraw(&asked(
        StageChoice::Off,
        false
    )));
    assert!(!incremental_present_needs_partial_redraw(&config(
        StageChoice::Off,
        true
    )));
    assert!(!incremental_present_needs_partial_redraw(
        &RendererConfig::new()
    ));
}

#[test]
fn damage_pixels_count_what_the_pass_covers() {
    let surface = u64::from(SURFACE.0) * u64::from(SURFACE.1);
    assert_eq!(
        PassCommands::of(PassPlan::Clear, SURFACE).redrawn_pixels(),
        surface
    );
    // A moved square: the pass covers the box of the changed region, not the surface.
    let moved = damage_between(&row(10.0, 360.0), &row(40.0, 360.0));
    let bounds = region_box(moved);
    assert!(bounds.w > 0 && u64::from(bounds.w) * u64::from(bounds.h) < surface);
    assert_eq!(
        PassCommands::of(PassPlan::of(moved), SURFACE).redrawn_pixels(),
        u64::from(bounds.w) * u64::from(bounds.h)
    );
    // A frame that kept the image as it was, and the look check's held frame, redraw nothing.
    let same = row(10.0, 360.0);
    let nothing = damage_between(&same, &same);
    assert_eq!(
        PassCommands::of(PassPlan::of(nothing), SURFACE).redrawn_pixels(),
        0
    );
    assert_eq!(PassCommands::held().redrawn_pixels(), 0);
}

#[test]
fn damage_pixels_is_none_without_the_path() {
    assert_eq!(damage_pixels_of(None), None);
    let mut partial = PartialRedraw::bare();
    // On and no frame yet: the number is 0, not unknown.
    assert_eq!(damage_pixels_of(Some(&partial)), Some(0));
    partial.note_redrawn(&PassCommands::of(PassPlan::Clear, SURFACE));
    assert_eq!(
        damage_pixels_of(Some(&partial)),
        Some(u64::from(SURFACE.0) * u64::from(SURFACE.1))
    );
    partial.note_redrawn(&PassCommands::held());
    assert_eq!(damage_pixels_of(Some(&partial)), Some(0));
}

/// A screen-sized pane in `pane` and a small marker at column `marker`: changing the pane
/// changes the whole surface, moving the marker two small boxes.
fn list_scene(pane: Rgba, marker: f32) -> Scene {
    let mut scene = Scene::default();
    scene.push_quad(quad(0.0, 0.0, SURFACE.0 as f32, SURFACE.1 as f32, pane));
    scene.push_quad(quad(marker, 100.0, 20.0, 20.0, Rgba(0, 0, 255, 255)));
    scene
}

const PANE_A: Rgba = Rgba(200, 0, 0, 255);
const PANE_B: Rgba = Rgba(0, 200, 0, 255);

/// One frame starting at `now`: the frame start is noted, the scene packed and committed.
/// Gives whether any instance was hashed, and the frame's own damage.
fn frame_at(partial: &mut PartialRedraw, scene: &Scene, now: Instant) -> (bool, Damage) {
    partial.note_frame_start(now);
    let before = hash_calls();
    let damage = hash_frame(partial, scene);
    partial.tracker.commit();
    (hash_calls() > before, damage)
}

const FRAME_STEP: Duration = Duration::from_millis(8);
const REST: Duration = Duration::from_millis(600);

/// Frames that change the whole surface until the next one is not hashed; returns the time of
/// the last frame.
fn start_skip_run(partial: &mut PartialRedraw, start: Instant) -> Instant {
    let mut now = start;
    for pane in [PANE_A, PANE_B, PANE_A] {
        assert!(frame_at(partial, &list_scene(pane, 0.0), now).0);
        now += FRAME_STEP;
    }
    now - FRAME_STEP
}

#[test]
fn the_first_frame_follows_no_rest() {
    let mut idle = IdleGap::default();
    assert!(!idle.frame_follows_rest(Instant::now()));
}

#[test]
fn a_gap_of_the_bound_is_a_rest() {
    let start = Instant::now();
    let bound = Duration::from_nanos(MIN_IDLE_GAP_NS as u64);
    let mut idle = IdleGap::default();
    idle.frame_follows_rest(start);
    assert!(!idle.frame_follows_rest(start + bound - Duration::from_nanos(1)));
    // Measured from the frame before: small steps never add up to a rest.
    let mut now = start;
    for _ in 0..20 {
        now += bound - Duration::from_nanos(1);
        assert!(!idle.frame_follows_rest(now));
    }
    assert!(idle.frame_follows_rest(now + bound));
}

#[test]
fn a_rest_ends_a_skip_run() {
    let mut partial = PartialRedraw::bare();
    let start = Instant::now();
    let last = start_skip_run(&mut partial, start);
    let (hashed, damage) = frame_at(&mut partial, &list_scene(PANE_A, 300.0), last + REST);
    assert!(hashed, "the first frame after a rest is hashed");
    assert!(matches!(damage, Damage::Region(_)), "{damage:?}");
}

#[test]
fn a_rest_inside_a_run_ends_it() {
    let mut partial = PartialRedraw::bare();
    let mut now = start_skip_run(&mut partial, Instant::now());
    for _ in 0..2 {
        now += FRAME_STEP;
        assert!(!frame_at(&mut partial, &list_scene(PANE_B, 0.0), now).0);
    }
    now += REST;
    // Hashed, with nothing to compare against (the frame before was not hashed).
    let (hashed, damage) = frame_at(&mut partial, &list_scene(PANE_B, 100.0), now);
    assert!(hashed);
    assert_eq!(damage, Damage::Full);
    // The next one is compared: a small change is a region again.
    now += REST;
    let (hashed, damage) = frame_at(&mut partial, &list_scene(PANE_B, 200.0), now);
    assert!(hashed);
    assert!(matches!(damage, Damage::Region(_)), "{damage:?}");
}

#[test]
fn frames_without_a_rest_keep_the_run() {
    let mut partial = PartialRedraw::bare();
    let mut now = start_skip_run(&mut partial, Instant::now());
    for step in 0..4 {
        now += FRAME_STEP;
        let (hashed, damage) = frame_at(&mut partial, &list_scene(PANE_A, 20.0 * step as f32), now);
        assert!(!hashed, "frame {step} is inside the run");
        assert_eq!(damage, Damage::Full);
    }
}

#[test]
fn ending_a_skip_run_allocates_nothing() {
    let scenes = [list_scene(PANE_A, 0.0), list_scene(PANE_B, 0.0)];
    let mut partial = PartialRedraw::bare();
    let mut now = Instant::now();
    let ops = crate::alloc_count::heap_ops(|| {
        for _ in 0..3 {
            for i in 0..8 {
                partial.note_frame_start(now);
                partial.tracker.track(&scenes[i % 2], facts());
                partial.tracker.commit();
                now += if i == 7 { REST } else { FRAME_STEP };
            }
        }
    });
    assert_eq!(ops, 0);
}
