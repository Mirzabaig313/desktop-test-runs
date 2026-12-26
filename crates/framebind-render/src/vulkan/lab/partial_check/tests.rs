use ash::vk;

use super::*;
use crate::clip::PixelRect;
use crate::damage::MAX_DAMAGE_FRAMES;
use crate::vulkan::partial::PassCommands;
use crate::vulkan::select::choose_image_usage;

/// The check's own images on a device (`vulkan/headless/mod.rs`): a clear that failed ends the clears.
#[cfg(target_os = "linux")]
mod device {
    use super::*;
    use crate::geometry::Size;
    use crate::glass_scenes::{PAGE, atlas_uploads, every_kind_scene};
    use crate::renderer_config::{RendererConfig, RendererStage, StageChoice};
    use crate::vulkan::headless::{self, Headless};

    /// Makes the check draw into images of its own, as on a swapchain that cannot be copied, and draws a
    /// frame: one of them holds it, and both atlases hold pixels.
    fn draw_into_own_images(gpu: &mut Headless) {
        let backend = gpu.backend_mut();
        backend.swapchain.as_mut().expect("one").transfer_src = false;
        // SAFETY: nothing was submitted since the harness waited for the device, or since the backend began.
        unsafe { backend.remake_check_images() };
        gpu.draw(every_kind_scene(), atlas_uploads(), PAGE);
        assert_eq!(held(gpu), 1, "the image of the frame");
    }

    /// How many of the check's images hold a frame.
    fn held(gpu: &Headless) -> usize {
        let check = gpu.backend().lab.as_ref().and_then(|l| l.partial.as_ref());
        check.expect("a check").images_holding_pixels().count()
    }

    fn checked() -> Option<Headless> {
        let config = RendererConfig::new()
            .with_lab_override(true)
            .with_stage(RendererStage::PartialRedraw, StageChoice::On)
            .with_identity_check(IdentityCheck::Partial);
        let mut gpu = Headless::new(Size { w: 64, h: 64 }, &config)?;
        draw_into_own_images(&mut gpu);
        Some(gpu)
    }

    #[test]
    fn a_drop_submits_nothing_after_a_failed_atlas_clear() {
        let Some(mut gpu) = checked() else {
            return;
        };
        headless::fail_waits(true);
        gpu.end();
        headless::fail_waits(false);
        assert_eq!(headless::begun_after_a_failure(), Some(0));
    }

    #[test]
    fn a_stranded_lab_waits_when_the_labs_clear_failed() {
        let Some(mut gpu) = checked() else {
            return;
        };
        let backend = gpu.backend_mut();
        backend.stranded_lab = backend.lab.take();
        // SAFETY: the device is idle since the frame was read, and nothing records.
        unsafe { backend.start_lab_features(0, Some(IdentityCheck::Partial)) };
        draw_into_own_images(&mut gpu);
        headless::fail_waits(true);
        // SAFETY: as above.
        let cleared = unsafe { gpu.backend_mut().clear_check_images_now() };
        headless::fail_waits(false);
        assert!(cleared.is_err());
        assert_eq!(headless::begun_after_a_failure(), Some(0));
    }
}

const SURFACE: (u32, u32) = (1080, 2400);
const TRANSFER_SRC: u32 = vk::ImageUsageFlags::TRANSFER_SRC.as_raw();
const COLOUR: u32 = vk::ImageUsageFlags::COLOR_ATTACHMENT.as_raw();

#[test]
fn identity_partial_asks_for_transfer_usage() {
    // The partial check copies the presented image, so the swapchain is asked to be made with
    // `TRANSFER_SRC`; the surface still decides whether it gets it.
    assert!(wants_transfer_src(false, Some(IdentityCheck::Partial)));
    let usage = choose_image_usage(
        wants_transfer_src(false, Some(IdentityCheck::Partial)),
        COLOUR | TRANSFER_SRC,
    );
    assert!(usage.transfer_src);
    assert_eq!(usage.flags, COLOUR | TRANSFER_SRC);
    // The other checks and no check leave the swapchain as it always was.
    for check in [
        None,
        Some(IdentityCheck::Coordinates),
        Some(IdentityCheck::SelfCheck),
        Some(IdentityCheck::Clamp),
    ] {
        assert!(!wants_transfer_src(false, check), "{check:?}");
    }
    let plain = choose_image_usage(wants_transfer_src(false, None), COLOUR | TRANSFER_SRC);
    assert_eq!(plain.flags, COLOUR);
    // The retention check's byte mode asks too, with or without the partial check.
    assert!(wants_transfer_src(true, None));
    assert!(wants_transfer_src(true, Some(IdentityCheck::Partial)));
}

#[test]
fn without_transfer_usage_the_fallback_rotates() {
    // A surface that does not allow `TRANSFER_SRC` gives a swapchain without it, however much
    // the check asked, and the check then reads the backend's own rotation.
    let asked = wants_transfer_src(false, Some(IdentityCheck::Partial));
    let without = choose_image_usage(asked, COLOUR);
    assert!(!without.transfer_src);
    assert_eq!(check_source(without.transfer_src), CheckSource::Rotation);
    let with = choose_image_usage(asked, COLOUR | TRANSFER_SRC);
    assert_eq!(check_source(with.transfer_src), CheckSource::Swapchain);
}

#[test]
fn the_rotation_is_bounded() {
    // The architecture table says 8, and past the damage history every frame is full damage.
    assert_eq!(MAX_ROTATION_IMAGES, 8);
    assert_eq!(MAX_ROTATION_IMAGES, MAX_DAMAGE_FRAMES);
    assert!(!rotation_fits(0));
    for images in 1..=MAX_ROTATION_IMAGES {
        assert!(rotation_fits(images), "{images}");
    }
    assert!(!rotation_fits(MAX_ROTATION_IMAGES + 1));
    assert!(!rotation_fits(usize::MAX));
}

const NOTHING: IdentityNeeds = IdentityNeeds {
    partial_redraw: false,
    opaque_path: false,
};

#[test]
fn the_check_needs_the_stage() {
    let on = IdentityNeeds {
        partial_redraw: true,
        ..NOTHING
    };
    assert!(identity_available(IdentityCheck::Partial, on));
    assert!(!identity_available(IdentityCheck::Partial, NOTHING));
    // The other checks need nothing of it.
    for check in [
        IdentityCheck::Coordinates,
        IdentityCheck::SelfCheck,
        IdentityCheck::Clamp,
    ] {
        assert!(identity_available(check, NOTHING), "{check:?}");
    }
}

#[test]
fn identity_opaque_follows_the_path() {
    let path = IdentityNeeds {
        opaque_path: true,
        ..NOTHING
    };
    assert!(identity_available(IdentityCheck::Opaque, path));
    // Without the path the backend counts `IdentityUnavailable` and draws without the check, and
    // partial redraw does not stand in for it.
    assert!(!identity_available(IdentityCheck::Opaque, NOTHING));
    let partial_only = IdentityNeeds {
        partial_redraw: true,
        ..NOTHING
    };
    assert!(!identity_available(IdentityCheck::Opaque, partial_only));
    // The path does not stand in for partial redraw either.
    assert!(!identity_available(IdentityCheck::Partial, path));
}

#[test]
fn the_copy_leaves_the_image_presentable() {
    // The frame's lab pass ends in `COLOR_ATTACHMENT_OPTIMAL`, so the first barrier starts from
    // the layout the pass left and puts the image where the copy reads it.
    assert_eq!(
        BEFORE_FRAME_COPY.0.layout(),
        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL
    );
    assert_eq!(
        BEFORE_FRAME_COPY.1.layout(),
        vk::ImageLayout::TRANSFER_SRC_OPTIMAL
    );
    // The copy ends in `PRESENT_SRC_KHR`, and the barrier before the present names the stage the
    // present's semaphore is signalled after. The second barrier starts where the first ended.
    assert_eq!(AFTER_FRAME_COPY.0, BEFORE_FRAME_COPY.1);
    assert_eq!(
        AFTER_FRAME_COPY.1.layout(),
        vk::ImageLayout::PRESENT_SRC_KHR
    );
    // The writes of the pass are made available to the transfer read.
    assert_eq!(
        BEFORE_FRAME_COPY.0.access(),
        vk::AccessFlags::COLOR_ATTACHMENT_WRITE
    );
    assert_eq!(BEFORE_FRAME_COPY.1.access(), vk::AccessFlags::TRANSFER_READ);
}

#[test]
fn the_two_copies_read_two_images() {
    use ash::vk::Handle;

    let shown = vk::Image::from_raw(7);
    let offscreen = vk::Image::from_raw(9);
    let plan = copy_plan(shown, offscreen);
    // The backend's image goes to the first buffer and the full redraw's to the second: the two
    // sources differ, and each buffer index is used once. Two copies of one image would compare
    // it with itself.
    assert_eq!(plan, [(shown, 0), (offscreen, 1)]);
    assert_ne!(plan[0].0, plan[1].0);
    assert_ne!(plan[0].1, plan[1].1);
    // The image the first copy reads is the one `Shown` names, for either source.
    assert_eq!(Shown::Swapchain(shown).image(), shown);
    let rotation = Shown::Rotation {
        image: shown,
        framebuffer: vk::Framebuffer::null(),
        depth: None,
    };
    assert_eq!(rotation.image(), shown);
}

#[test]
fn only_an_armed_swapchain_frame_swaps_its_pass() {
    assert!(swaps_frame_pass(true, CheckSource::Swapchain));
    // Not armed: the frame keeps the production pass.
    assert!(!swaps_frame_pass(false, CheckSource::Swapchain));
    // The rotation source draws its own images and leaves the frame's pass alone.
    assert!(!swaps_frame_pass(true, CheckSource::Rotation));
    assert!(!swaps_frame_pass(false, CheckSource::Rotation));
}

#[test]
fn a_rotation_draws_by_layout_and_depth_half() {
    use ash::vk::Handle;
    let half = LabPass {
        render_pass: vk::RenderPass::from_raw(1),
        framebuffer: vk::Framebuffer::from_raw(2),
        with_depth: true,
    };
    // A depth frame takes the depth half's pass, and has no draw without one.
    assert_eq!(
        rotation_draw_of(FrameLayout::Depth, Some(half)),
        Some(RotationDraw::DepthPass(half))
    );
    assert_eq!(rotation_draw_of(FrameLayout::Depth, None), None);
    // A colour frame is drawn by its plan whatever the image has.
    for layout in [FrameLayout::Plain, FrameLayout::Runs] {
        for depth in [Some(half), None] {
            assert_eq!(
                rotation_draw_of(layout, depth),
                Some(RotationDraw::Plan),
                "{layout:?}"
            );
        }
    }
}

#[test]
fn a_depth_frame_needs_the_rotation_depth_half() {
    use ash::vk::Handle;
    let image = vk::Image::from_raw(7);
    let rotation = |depth| Shown::Rotation {
        image,
        framebuffer: vk::Framebuffer::null(),
        depth,
    };
    let half = Some(LabPass {
        render_pass: vk::RenderPass::from_raw(1),
        framebuffer: vk::Framebuffer::from_raw(2),
        with_depth: true,
    });
    // With a depth half the check draws every layout; without one it cannot draw a depth frame.
    for layout in [FrameLayout::Plain, FrameLayout::Runs, FrameLayout::Depth] {
        assert!(rotation(half).can_draw(layout), "{layout:?}");
        assert!(Shown::Swapchain(image).can_draw(layout), "{layout:?}");
    }
    assert!(!rotation(None).can_draw(FrameLayout::Depth));
    assert!(rotation(None).can_draw(FrameLayout::Plain));
    assert!(rotation(None).can_draw(FrameLayout::Runs));
}

#[test]
fn a_current_swapchain_is_not_made_again() {
    // A new check has seen no swapchain, so the backend makes one for it at start. Once a
    // swapchain was made with the check there (`retain=1` makes it at start too), another would
    // only repeat it and count `IdentityRotation` twice.
    let mut check = PartialCheck::new();
    assert!(!check.swapchain_is_current());
    check.current = true;
    assert!(check.swapchain_is_current());
}

#[test]
fn a_frame_without_its_copy_is_still_presentable() {
    // With the swapchain source the frame's pass ended in `COLOR_ATTACHMENT_OPTIMAL`. When no copy
    // was recorded for it, nothing else moves the image to `PRESENT_SRC_KHR`, so a barrier does,
    // and the frame joins no history.
    assert!(leaves_pass_layout(CheckSource::Swapchain, false));
    assert!(!leaves_pass_layout(CheckSource::Swapchain, true));
    // The rotation source leaves the frame's own pass as it was.
    assert!(!leaves_pass_layout(CheckSource::Rotation, false));
    assert!(!leaves_pass_layout(CheckSource::Rotation, true));
    assert_eq!(
        AFTER_PASS_UNCOPIED.0.layout(),
        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL
    );
    assert_eq!(
        AFTER_PASS_UNCOPIED.1.layout(),
        vk::ImageLayout::PRESENT_SRC_KHR
    );
    assert_eq!(
        AFTER_PASS_UNCOPIED.0.access(),
        vk::AccessFlags::COLOR_ATTACHMENT_WRITE
    );
}

#[test]
fn a_rotation_image_is_left_ready_to_load() {
    // The pass that loads begins in `COLOR_ATTACHMENT_OPTIMAL`, which is where the copy's second
    // barrier leaves the rotation image, with the read and write access the load needs.
    let load = AttachmentPlan::colour_loaded(vk::Format::R8G8B8A8_SRGB);
    assert_eq!(AFTER_ROTATION_COPY.1.layout(), load.initial_layout);
    assert_eq!(AFTER_ROTATION_COPY.0, BEFORE_FRAME_COPY.1);
    assert!(
        AFTER_ROTATION_COPY
            .1
            .access()
            .contains(vk::AccessFlags::COLOR_ATTACHMENT_READ)
    );
}

#[test]
fn the_rotation_follows_the_swapchains_plan() {
    use crate::damage::{Damage, DamageTracker, FrameFacts};
    use crate::geometry::{Rect, Size};
    use crate::scene::{Quad, Scene};

    let quad_at = |x: f32| {
        let mut scene = Scene::default();
        scene.push_quad(Quad {
            bounds: Rect {
                x,
                y: 10.0,
                w: 20.0,
                h: 20.0,
            },
            radii: [0.0; 4],
            fill: crate::color::Rgba(0, 0, 255, 255),
            border_width: 0.0,
            border: crate::color::Rgba(0, 0, 255, 255),
        });
        scene
    };
    let facts = FrameFacts {
        surface: Size {
            w: SURFACE.0,
            h: SURFACE.1,
        },
        clear: crate::color::Rgba(0, 0, 0, 255),
        atlas_uploaded: false,
    };
    let mut tracker = DamageTracker::new();
    tracker.track(&quad_at(10.0), facts);
    tracker.commit();
    let Damage::Region(region) = tracker.track(&quad_at(60.0), facts) else {
        panic!("a moved square is a region");
    };
    let plan = PassPlan::of(Damage::Region(region));
    let handles = PassHandles {
        hold: None,
        production: vk::RenderPass::null(),
        load: Some(vk::RenderPass::null()),
    };
    // The same commands as the swapchain's, so the rotation image redraws what its swapchain
    // image does; only the barrier from `PRESENT_SRC_KHR` is gone, since a rotation image never
    // was presented.
    let (_, commands) = rotation_commands(plan, SURFACE, handles);
    let swapchains = PassCommands::of(plan, SURFACE);
    assert!(swapchains.barrier.is_some());
    assert_eq!(commands.barrier, None);
    assert_eq!(
        PassCommands {
            barrier: None,
            ..swapchains
        },
        commands
    );
    assert!(commands.load, "a region loads");
    assert_eq!(commands.scissor, region.bounds());
    // A full redraw clears, whatever the rotation image held.
    let (_, full) = rotation_commands(PassPlan::Clear, SURFACE, handles);
    assert!(!full.load);
    assert_eq!(full.barrier, None);
    assert_eq!(
        full.area,
        PixelRect {
            x: 0,
            y: 0,
            w: SURFACE.0,
            h: SURFACE.1
        }
    );
}

#[test]
fn the_verdict_compares_the_two_images() {
    let presented = [10, 20, 30, 255, 1, 2, 3, 4];
    // The same frame: the check passes with no pixel differing.
    let same = partial_verdict((&presented, &presented), 2, 2).expect("equal sizes");
    assert!(
        same.line().contains("differing=0 pixels=2 pass=1"),
        "{}",
        same.line()
    );
    // A pixel the full redraw has and the presented image lacks: stale, and the check fails with
    // a count of one. The two images are different values, so comparing one with itself would
    // pass.
    let mut full = presented;
    full[5] = 200;
    let stale = partial_verdict((&presented, &full), 2, 2).expect("equal sizes");
    assert_eq!(
        stale.line(),
        "identity stage=partial differing=1 pixels=2 pass=0"
    );
    // One level off is a difference too: the check is byte for byte.
    full[5] = presented[5];
    full[0] = presented[0] + 1;
    let off_by_one = partial_verdict((&presented, &full), 2, 2).expect("equal sizes");
    assert!(off_by_one.line().ends_with("differing=1 pixels=2 pass=0"));
}

#[test]
fn images_of_different_sizes_are_refused() {
    assert!(partial_verdict((&[0; 8], &[0; 4]), 1, 2).is_err());
    assert!(partial_verdict((&[], &[0; 4]), 1, 1).is_err());
}

#[test]
fn the_verdict_line_is_counts_only() {
    let presented = [9, 9, 9, 9, 8, 8, 8, 8];
    let mut full = presented;
    full[6] = 0;
    let line = partial_verdict((&presented, &full), 2, 2)
        .expect("equal sizes")
        .line();
    // Fixed keys, and a number for every value but the stage's name: no pixel, hash or position.
    for token in line.split(' ').skip(2) {
        let (key, value) = token.split_once('=').expect("key=value");
        assert!(key.bytes().all(|b| b.is_ascii_lowercase()), "{key}");
        assert!(
            !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()),
            "{token}"
        );
    }
    assert!(line.starts_with("identity stage=partial "), "{line}");
}

#[test]
fn a_new_check_keeps_nothing() {
    let check = PartialCheck::new();
    assert_eq!(check.source, CheckSource::Swapchain);
    assert!(check.pending.is_none());
    assert!(check.rotation.is_empty());
    assert!(check.rotation.capacity() >= MAX_ROTATION_IMAGES);
    assert!(!check.is_armed_for(0));
    assert_eq!(check.images_holding_pixels().count(), 0);
    assert_eq!(check.load_pass, vk::RenderPass::null());
}

#[test]
fn a_frame_is_armed_until_it_is_submitted() {
    let mut check = PartialCheck::new();
    check.pending = Some(PendingFrame {
        target: bare_image(false).target,
        buffers: ReadbackBuffers {
            first: crate::vulkan::device::HostBuffer::null(),
            second: crate::vulkan::device::HostBuffer::null(),
            third: None,
        },
        frame: 1,
        recorded: false,
        submitted: false,
        image: 0,
        role: RotationRole::Check,
    });
    assert!(check.is_armed_for(1));
    // Another frame slot is not the one the commands were recorded for.
    assert!(!check.is_armed_for(0));
    if let Some(pending) = check.pending.as_mut() {
        pending.submitted = true;
    }
    assert!(
        !check.is_armed_for(1),
        "a submitted frame is finished, not armed"
    );
}

#[test]
fn only_the_partial_identity_makes_the_check() {
    let lab = |check| Lab::bare(0, check);
    assert!(lab(Some(IdentityCheck::Partial)).partial.is_some());
    for other in [
        None,
        Some(IdentityCheck::Coordinates),
        Some(IdentityCheck::SelfCheck),
        Some(IdentityCheck::Clamp),
    ] {
        assert!(lab(other).partial.is_none(), "{other:?}");
    }
    let mut with = lab(Some(IdentityCheck::Partial));
    assert!(!with.holds_rotation_pixels());
    if let Some(check) = with.partial.as_mut() {
        check.rotation.push(bare_image(true));
    }
    assert!(with.holds_rotation_pixels());
}

/// A rotation image with no Vulkan object behind it.
fn bare_image(holds_pixels: bool) -> RotationImage {
    RotationImage {
        target: Target {
            image: vk::Image::null(),
            memory: vk::DeviceMemory::null(),
            view: vk::ImageView::null(),
            framebuffer: vk::Framebuffer::null(),
            depth: None,
        },
        holds_pixels,
    }
}

#[test]
fn only_images_that_hold_a_frame_are_cleared() {
    use ash::vk::Handle;

    let mut check = PartialCheck::new();
    let mut image = |raw: u64, holds: bool| {
        let mut made = bare_image(holds);
        made.target.image = vk::Image::from_raw(raw);
        check.rotation.push(made);
    };
    image(1, true);
    image(2, false);
    image(3, true);
    let cleared: Vec<u64> = check.images_holding_pixels().map(Handle::as_raw).collect();
    assert_eq!(cleared, [1, 3]);
    // A recorded frame marks its image; a frame that was not recorded marks none.
    check.note_recorded(true, 1);
    assert_eq!(check.images_holding_pixels().count(), 3);
    let mut fresh = PartialCheck::new();
    fresh.rotation.push(bare_image(false));
    fresh.note_recorded(false, 0);
    assert_eq!(fresh.images_holding_pixels().count(), 0);
    // An index the rotation does not have changes nothing.
    fresh.note_recorded(true, 7);
    assert_eq!(fresh.images_holding_pixels().count(), 0);
}

/// A check on the rotation source, as a swapchain without `TRANSFER_SRC` makes it.
fn rotation_check() -> PartialCheck {
    let mut check = PartialCheck::new();
    check.source = CheckSource::Rotation;
    check
}

#[test]
fn a_skipped_app_frame_marks_its_image_stale() {
    let mut check = rotation_check();
    assert_eq!(check.role_for(2), RotationRole::Check);
    // An app frame the check failed to record into the rotation.
    check.note_rotation_frame(true, false, 2);
    assert_eq!(check.role_for(2), RotationRole::Refresh);
    // The other images keep following their history.
    for other in [0, 1, 3, 7] {
        assert_eq!(check.role_for(other), RotationRole::Check, "{other}");
    }
}

#[test]
fn only_an_unrecorded_app_frame_misses_the_rotation() {
    assert!(misses_rotation(true, false));
    assert!(!misses_rotation(true, true));
    // A frame that is not the app's leaves its image unknown, so the next frame redraws in full.
    assert!(!misses_rotation(false, false));
    assert!(!misses_rotation(false, true));
    let mut check = rotation_check();
    check.note_rotation_frame(false, false, 1);
    check.note_rotation_frame(true, true, 3);
    assert_eq!(check.role_for(1), RotationRole::Check);
    assert_eq!(check.role_for(3), RotationRole::Check);
    // The swapchain source keeps no rotation, so nothing is stale.
    let mut swapchain = PartialCheck::new();
    swapchain.note_rotation_frame(true, false, 1);
    assert_eq!(swapchain.role_for(1), RotationRole::Check);
}

#[test]
fn a_refresh_frame_redraws_in_full_and_compares_nothing() {
    let region = PassPlan::Load(crate::damage::Region::EMPTY);
    assert_eq!(RotationRole::Check.plan(region), region);
    assert!(RotationRole::Check.compares());
    assert_eq!(RotationRole::Refresh.plan(region), PassPlan::Clear);
    assert!(!RotationRole::Refresh.compares());
    // A refresh clears whatever the frame's own plan is, a full redraw included.
    assert_eq!(RotationRole::Refresh.plan(PassPlan::Clear), PassPlan::Clear);
}

#[test]
fn a_refreshed_image_is_checked_again() {
    let mut check = rotation_check();
    check.note_rotation_frame(true, false, 4);
    check.note_rotation_frame(true, false, 5);
    assert_eq!(check.role_for(4), RotationRole::Refresh);
    check.note_refreshed(4);
    assert_eq!(check.role_for(4), RotationRole::Check);
    assert_eq!(check.role_for(5), RotationRole::Refresh);
    // An index past the bound is never stale, and marking it changes nothing.
    check.note_rotation_frame(true, false, 8);
    check.note_rotation_frame(true, false, u32::MAX);
    assert_eq!(check.role_for(8), RotationRole::Check);
    assert_eq!(check.role_for(u32::MAX), RotationRole::Check);
}

#[test]
fn a_new_rotation_starts_with_no_stale_image() {
    let mut check = rotation_check();
    check.note_rotation_frame(true, false, 0);
    check.note_rotation_frame(true, false, 6);
    check.set_rotation(vec![bare_image(false), bare_image(false)]);
    assert_eq!(check.rotation.len(), 2);
    for image in 0..MAX_ROTATION_IMAGES as u32 {
        assert_eq!(check.role_for(image), RotationRole::Check, "{image}");
    }
}
