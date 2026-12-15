use super::*;
use crate::color::Rgba;
use crate::damage::{DamageTracker, FrameFacts};
use crate::geometry::{Rect, Size};
use crate::scene::{Quad, Scene};

/// The surface the damage is computed for; a present's extent in a test may be smaller.
const SURFACE: Size = Size { w: 1080, h: 2400 };

fn facts() -> FrameFacts {
    FrameFacts {
        surface: SURFACE,
        clear: Rgba(0, 0, 0, 255),
        atlas_uploaded: false,
    }
}

/// Squares of 20 by 20 at the given columns, in a row at y = 10.
fn squares(columns: &[f32]) -> Scene {
    squares_at(columns, 10.0)
}

/// Squares of 20 by 20 at the given columns, in a row at `y`.
fn squares_at(columns: &[f32], y: f32) -> Scene {
    let mut scene = Scene::default();
    for &x in columns {
        scene.push_quad(Quad {
            bounds: Rect {
                x,
                y,
                w: 20.0,
                h: 20.0,
            },
            radii: [0.0; 4],
            fill: Rgba(0, 0, 255, 255),
            border_width: 0.0,
            border: Rgba(0, 0, 255, 255),
        });
    }
    scene
}

/// The own damage of the second frame of a tracker.
fn damage_between(before: &Scene, after: &Scene) -> Damage {
    let mut tracker = DamageTracker::new();
    tracker.track(before, facts());
    tracker.commit();
    tracker.track(after, facts())
}

/// `(x, y, w, h)` of each rectangle.
fn boxes(region: &PresentRegion) -> Vec<(i32, i32, u32, u32)> {
    region
        .rects()
        .iter()
        .map(|r| (r.offset.x, r.offset.y, r.extent.width, r.extent.height))
        .collect()
}

const IDENTITY: vk::SurfaceTransformFlagsKHR = vk::SurfaceTransformFlagsKHR::IDENTITY;
const TOP: RegionOrigin = RegionOrigin::TopLeft;
const BOTTOM: RegionOrigin = RegionOrigin::BottomLeft;

/// A signal whose last present and this frame's acquire were plain.
fn plain() -> PresentSignal {
    let mut signal = PresentSignal::default();
    signal.after_acquire(false);
    signal.after_present(Ok(false));
    signal
}

fn target(pre_transform: vk::SurfaceTransformFlagsKHR, signal: PresentSignal) -> PresentTarget {
    PresentTarget {
        extent: (SURFACE.w, SURFACE.h),
        pre_transform,
        signal,
    }
}

/// The frame's own damage when a square moves: a region.
fn moved() -> Option<Damage> {
    Some(damage_between(&squares(&[10.0]), &squares(&[30.0])))
}

#[test]
fn a_plain_present_passes_a_region() {
    let region = select_present_region(true, moved(), Some(&target(IDENTITY, plain())), TOP);
    assert_eq!(region.expect("a region").rects().len(), 2);
}

#[test]
fn a_suboptimal_last_present_passes_no_region() {
    let mut signal = plain();
    signal.after_present(Ok(true));
    assert!(select_present_region(true, moved(), Some(&target(IDENTITY, signal)), TOP).is_none());
    // The next present went through plainly: the region comes back.
    signal.after_present(Ok(false));
    assert!(select_present_region(true, moved(), Some(&target(IDENTITY, signal)), TOP).is_some());
}

#[test]
fn a_suboptimal_acquire_passes_no_region() {
    let mut signal = plain();
    signal.after_acquire(true);
    assert!(select_present_region(true, moved(), Some(&target(IDENTITY, signal)), TOP).is_none());
    signal.after_acquire(false);
    assert!(select_present_region(true, moved(), Some(&target(IDENTITY, signal)), TOP).is_some());
}

#[test]
fn a_failed_present_passes_no_region_after_it() {
    let mut signal = plain();
    signal.after_present(Err(vk::Result::ERROR_OUT_OF_DATE_KHR));
    assert!(select_present_region(true, moved(), Some(&target(IDENTITY, signal)), TOP).is_none());
}

#[test]
fn a_new_swapchain_resets_the_signal() {
    // A swapchain starts with `PresentSignal::default()`: nothing was presented on it.
    assert!(
        select_present_region(
            true,
            moved(),
            Some(&target(IDENTITY, PresentSignal::default())),
            TOP
        )
        .is_none()
    );
    // The signal of the swapchain before it does not carry over: the new one is the default.
    let before = plain();
    assert!(select_present_region(true, moved(), Some(&target(IDENTITY, before)), TOP).is_some());
    let after = PresentSignal::default();
    assert_ne!(before, after);
    assert!(select_present_region(true, moved(), Some(&target(IDENTITY, after)), TOP).is_none());
}

#[test]
fn a_rotated_pre_transform_passes_no_region() {
    // `VkRectLayerKHR` bounds a rectangle after the pre-transform; the cut to the image's own
    // extent is that bound only under IDENTITY.
    for rotated in [
        vk::SurfaceTransformFlagsKHR::ROTATE_90,
        vk::SurfaceTransformFlagsKHR::ROTATE_180,
        vk::SurfaceTransformFlagsKHR::ROTATE_270,
        vk::SurfaceTransformFlagsKHR::INHERIT,
    ] {
        assert!(
            select_present_region(true, moved(), Some(&target(rotated, plain())), TOP).is_none()
        );
    }
}

#[test]
fn a_device_without_the_extension_passes_no_region() {
    // The damage is a region and everything else allows one: only the device says no.
    assert!(select_present_region(true, moved(), Some(&target(IDENTITY, plain())), TOP).is_some());
    assert!(select_present_region(false, moved(), Some(&target(IDENTITY, plain())), TOP).is_none());
}

#[test]
fn no_swapchain_passes_no_region() {
    assert!(select_present_region(true, moved(), None, TOP).is_none());
}

#[test]
fn a_region_is_listed_rect_for_rect() {
    // One square moves from column 10 to column 30: its old and its new extent are the damage.
    let damage = damage_between(&squares(&[10.0]), &squares(&[30.0]));
    let region = PresentRegion::of(Some(damage), (SURFACE.w, SURFACE.h), TOP).expect("a region");
    assert_eq!(boxes(&region), [(10, 10, 20, 20), (30, 10, 20, 20)]);
    assert!(region.rects().iter().all(|r| r.layer == 0));
}

#[test]
fn a_bottom_origin_flips_rects_near_the_top() {
    let damage = damage_between(&squares(&[10.0]), &squares(&[30.0]));
    let region = PresentRegion::of(Some(damage), (SURFACE.w, SURFACE.h), BOTTOM).expect("a region");
    // y' = 2400 - 10 - 20 = 2370, the extent kept.
    assert_eq!(boxes(&region), [(10, 2370, 20, 20), (30, 2370, 20, 20)]);
}

#[test]
fn a_clipped_rect_flips_after_its_clip() {
    // The image is 40 by 20: both squares (y 10 to 30) lose their lower half to the cut, and the
    // flip is of what is left (y 10 to 20), not of the square.
    let damage = damage_between(&squares(&[10.0]), &squares(&[30.0]));
    let top = PresentRegion::of(Some(damage), (40, 20), TOP).expect("a region");
    assert_eq!(boxes(&top), [(10, 10, 20, 10), (30, 10, 10, 10)]);
    let damage = damage_between(&squares(&[10.0]), &squares(&[30.0]));
    let bottom = PresentRegion::of(Some(damage), (40, 20), BOTTOM).expect("a region");
    assert_eq!(boxes(&bottom), [(10, 0, 20, 10), (30, 0, 10, 10)]);
}

#[test]
fn flipped_rects_on_the_edges_stay_inside() {
    let extent = (SURFACE.w, SURFACE.h);
    let inside = |region: &PresentRegion| {
        region
            .rects()
            .iter()
            .all(|r| r.offset.y >= 0 && r.offset.y as u32 + r.extent.height <= extent.1)
    };
    // A square against the bottom edge (y 2380 to 2400) flips to the top edge.
    let damage = damage_between(&Scene::default(), &squares_at(&[100.0], 2380.0));
    let region = PresentRegion::of(Some(damage), extent, BOTTOM).expect("a region");
    assert_eq!(boxes(&region), [(100, 0, 20, 20)]);
    assert!(inside(&region));
    // A square against the top edge (y 0 to 20) flips to the bottom edge.
    let damage = damage_between(&Scene::default(), &squares_at(&[100.0], 0.0));
    let region = PresentRegion::of(Some(damage), extent, BOTTOM).expect("a region");
    assert_eq!(boxes(&region), [(100, 2380, 20, 20)]);
    assert!(inside(&region));
}

#[test]
fn the_selected_region_follows_the_given_origin() {
    let selected = |origin| {
        select_present_region(true, moved(), Some(&target(IDENTITY, plain())), origin)
            .expect("a region")
    };
    assert_eq!(boxes(&selected(TOP)), [(10, 10, 20, 20), (30, 10, 20, 20)]);
    // y' = 2400 - 10 - 20 = 2370, the extent kept.
    assert_eq!(
        boxes(&selected(BOTTOM)),
        [(10, 2370, 20, 20), (30, 2370, 20, 20)]
    );
}

#[test]
fn listing_a_flipped_region_allocates_nothing() {
    let damage = damage_between(&squares(&[10.0]), &squares(&[30.0]));
    let ops = crate::alloc_count::heap_ops(|| {
        let region = PresentRegion::of(Some(damage), (SURFACE.w, SURFACE.h), BOTTOM);
        assert_eq!(region.map(|r| r.rects().len()), Some(2));
    });
    assert_eq!(ops, 0);
}

#[test]
fn rects_are_clipped_to_the_image() {
    // Two squares move: the first lies across the right edge of a 40 by 100 image, the second
    // wholly outside it.
    let damage = damage_between(&squares(&[10.0, 500.0]), &squares(&[30.0, 520.0]));
    let extent = (40, 100);
    let region = PresentRegion::of(Some(damage), extent, TOP).expect("a region");
    assert_eq!(boxes(&region), [(10, 10, 20, 20), (30, 10, 10, 20)]);
    // The valid usage of `VkRectLayerKHR`: the offset and the extent stay inside the image.
    for r in region.rects() {
        assert!(r.offset.x >= 0 && r.offset.y >= 0);
        assert!(r.offset.x as u32 + r.extent.width <= extent.0);
        assert!(r.offset.y as u32 + r.extent.height <= extent.1);
        assert!(r.extent.width > 0 && r.extent.height > 0);
    }
}

#[test]
fn damage_wholly_outside_the_image_passes_no_region() {
    // Every rectangle is clipped away: zero rectangles would read as the whole image.
    let damage = damage_between(&squares(&[500.0]), &squares(&[520.0]));
    assert!(PresentRegion::of(Some(damage), (40, 100), TOP).is_none());
    let damage = damage_between(&squares(&[500.0]), &squares(&[520.0]));
    assert!(PresentRegion::of(Some(damage), (40, 100), BOTTOM).is_none());
}

#[test]
fn full_damage_passes_no_region() {
    let extent = (SURFACE.w, SURFACE.h);
    for origin in [TOP, BOTTOM] {
        assert!(PresentRegion::of(Some(Damage::Full), extent, origin).is_none());
        // A frame with no damage record (the path is off, or the frame was not hashed) passes
        // none.
        assert!(PresentRegion::of(None, extent, origin).is_none());
        // The first frame of a tracker is full damage.
        let mut tracker = DamageTracker::new();
        let first = tracker.track(&squares(&[10.0]), facts());
        assert!(PresentRegion::of(Some(first), extent, origin).is_none());
    }
}

#[test]
fn an_unchanged_frame_passes_no_region() {
    // A region with no pixel: a list of none would mean the entire image changed.
    let damage = damage_between(&squares(&[10.0]), &squares(&[10.0]));
    assert!(matches!(damage, Damage::Region(_)));
    assert!(PresentRegion::of(Some(damage), (SURFACE.w, SURFACE.h), TOP).is_none());
}

#[test]
fn a_region_holds_at_most_the_damage_bound() {
    // Nine squares all move: the damage merges to its bound, and so does the present's list.
    let columns: Vec<f32> = (0..9).map(|i| 40.0 * i as f32).collect();
    let moved: Vec<f32> = columns.iter().map(|x| x + 10.0).collect();
    let damage = damage_between(&squares(&columns), &squares(&moved));
    let region = PresentRegion::of(Some(damage), (SURFACE.w, SURFACE.h), TOP).expect("a region");
    assert_eq!(region.rects().len(), MAX_DAMAGE_RECTS);
}
