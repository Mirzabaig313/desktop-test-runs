use super::*;
use crate::alloc_count::heap_ops;
use crate::picture_plan::PictureStamps;
use crate::scene::{ColorGlyph, Glyph, Line, NO_CLIP, Quad, Shadow};
use crate::test_support::{lens_of, rect};
use crate::testing::reference::{Image, ReferenceAtlases, render};

mod picture;
mod saturation;
mod skip_run;
mod timing;

const SURFACE: Size = Size { w: 400, h: 400 };
const CLEAR: Rgba = Rgba(10, 20, 30, 255);
const RED: Rgba = Rgba(255, 0, 0, 255);
const BLUE: Rgba = Rgba(0, 0, 255, 255);
const GREEN: Rgba = Rgba(0, 255, 0, 255);

fn facts() -> FrameFacts {
    FrameFacts {
        surface: SURFACE,
        clear: CLEAR,
        atlas_uploaded: false,
    }
}

fn px(x: u32, y: u32, w: u32, h: u32) -> PixelRect {
    PixelRect { x, y, w, h }
}

fn quad(x: f32, y: f32, w: f32, h: f32, fill: Rgba) -> Quad {
    Quad {
        bounds: rect(x, y, w, h),
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    }
}

/// A scene of 20 px squares, one for each `(x, y, fill)`, in this order.
fn squares(items: &[(f32, f32, Rgba)]) -> Scene {
    let mut scene = Scene::default();
    for &(x, y, fill) in items {
        scene.push_quad(quad(x, y, 20.0, 20.0, fill));
    }
    scene
}

/// The rectangles of a damage that is a region; a test that expects a region calls this.
fn rects(damage: Damage) -> Vec<PixelRect> {
    match damage {
        Damage::Region(region) => region.rects().to_vec(),
        Damage::Full => panic!("expected a region, got full damage"),
    }
}

/// One whole frame: tracked and committed. Returns the frame's own damage.
fn frame(tracker: &mut DamageTracker, scene: &Scene) -> Damage {
    let damage = tracker.track(scene, facts());
    assert!(tracker.commit().is_some());
    damage
}

fn warmed(scene: &Scene) -> DamageTracker {
    let mut tracker = DamageTracker::new();
    assert_eq!(frame(&mut tracker, scene), Damage::Full);
    tracker
}

#[test]
fn the_first_frame_is_full_damage() {
    let mut tracker = DamageTracker::new();
    let scene = squares(&[(10.0, 10.0, RED)]);
    assert_eq!(tracker.track(&scene, facts()), Damage::Full);
}

#[test]
fn an_unchanged_frame_has_no_damage() {
    let scene = squares(&[(10.0, 10.0, RED), (100.0, 100.0, BLUE)]);
    let mut tracker = warmed(&scene);
    assert_eq!(frame(&mut tracker, &scene), Damage::Region(Region::EMPTY));
}

#[test]
fn a_moved_instance_damages_old_and_new() {
    let mut tracker = warmed(&squares(&[(10.0, 10.0, RED), (100.0, 100.0, BLUE)]));
    let moved = squares(&[(10.0, 10.0, RED), (150.0, 100.0, BLUE)]);
    let damage = frame(&mut tracker, &moved);
    assert_eq!(rects(damage), [px(100, 100, 20, 20), px(150, 100, 20, 20)]);
}

#[test]
fn a_changed_colour_damages_its_extent() {
    let mut tracker = warmed(&squares(&[(10.0, 10.0, RED), (100.0, 100.0, BLUE)]));
    let recoloured = squares(&[(10.0, 10.0, RED), (100.0, 100.0, GREEN)]);
    assert_eq!(
        rects(frame(&mut tracker, &recoloured)),
        [px(100, 100, 20, 20)]
    );
}

#[test]
fn a_changed_darken_damages_its_extent() {
    // The same squares, one pushed under a darken: its instance bytes differ, so its hash does.
    let mut tracker = warmed(&squares(&[(10.0, 10.0, RED), (100.0, 100.0, BLUE)]));
    let mut darker = Scene::default();
    darker.push_quad(quad(10.0, 10.0, 20.0, 20.0, RED));
    darker.set_darken(0.3);
    darker.push_quad(quad(100.0, 100.0, 20.0, 20.0, BLUE));
    assert_eq!(rects(frame(&mut tracker, &darker)), [px(100, 100, 20, 20)]);
}

#[test]
fn an_inserted_row_is_full_damage() {
    let before = squares(&[(10.0, 10.0, RED), (10.0, 60.0, RED), (10.0, 110.0, RED)]);
    let mut tracker = warmed(&before);
    let inserted = squares(&[
        (10.0, 10.0, RED),
        (10.0, 35.0, BLUE),
        (10.0, 60.0, RED),
        (10.0, 110.0, RED),
    ]);
    assert_eq!(frame(&mut tracker, &inserted), Damage::Full);
}

#[test]
fn an_appended_instance_damages_only_itself() {
    let mut tracker = warmed(&squares(&[(10.0, 10.0, RED)]));
    let appended = squares(&[(10.0, 10.0, RED), (200.0, 200.0, BLUE)]);
    assert_eq!(
        rects(frame(&mut tracker, &appended)),
        [px(200, 200, 20, 20)]
    );
}

#[test]
fn a_removed_tail_damages_its_old_extent() {
    let mut tracker = warmed(&squares(&[(10.0, 10.0, RED), (200.0, 200.0, BLUE)]));
    let trimmed = squares(&[(10.0, 10.0, RED)]);
    assert_eq!(rects(frame(&mut tracker, &trimmed)), [px(200, 200, 20, 20)]);
}

#[test]
fn a_reordered_overlap_is_damaged() {
    let glyph = || Glyph {
        bounds: rect(10.0, 10.0, 30.0, 30.0),
        uv: rect(0.0, 0.0, 8.0, 8.0),
        color: BLUE,
    };
    let mut quad_then_glyph = Scene::default();
    quad_then_glyph.push_quad(quad(20.0, 20.0, 40.0, 40.0, RED));
    quad_then_glyph.push_glyph(glyph());
    let mut tracker = warmed(&quad_then_glyph);

    // The glyph first, then the quad over it: the same instances per kind, a new layer, and
    // the quad now draws over the glyph.
    let mut glyph_then_quad = Scene::default();
    glyph_then_quad.push_glyph(glyph());
    glyph_then_quad.push_quad(quad(20.0, 20.0, 40.0, 40.0, RED));
    assert_eq!(
        quad_then_glyph.instance_counts(),
        glyph_then_quad.instance_counts()
    );
    let damage = frame(&mut tracker, &glyph_then_quad);
    assert_eq!(rects(damage), [px(20, 20, 40, 40), px(10, 10, 30, 30)]);
}

#[test]
fn an_atlas_upload_is_full_damage() {
    let scene = squares(&[(10.0, 10.0, RED)]);
    let mut tracker = warmed(&scene);
    let uploading = FrameFacts {
        atlas_uploaded: true,
        ..facts()
    };
    assert_eq!(tracker.track(&scene, uploading), Damage::Full);
    assert!(tracker.commit().is_some());
    assert_eq!(frame(&mut tracker, &scene), Damage::Region(Region::EMPTY));
}

#[test]
fn a_new_clear_colour_is_full_damage() {
    let scene = squares(&[(10.0, 10.0, RED)]);
    let mut tracker = warmed(&scene);
    let other = FrameFacts {
        clear: Rgba(11, 20, 30, 255),
        ..facts()
    };
    assert_eq!(tracker.track(&scene, other), Damage::Full);
    assert!(tracker.commit().is_some());
    assert_eq!(tracker.track(&scene, other), Damage::Region(Region::EMPTY));
}

#[test]
fn a_resize_or_swapchain_is_full_damage() {
    let scene = squares(&[(10.0, 10.0, RED)]);
    let mut tracker = warmed(&scene);
    let resized = FrameFacts {
        surface: Size { w: 400, h: 401 },
        ..facts()
    };
    assert_eq!(tracker.track(&scene, resized), Damage::Full);
    assert!(tracker.commit().is_some());
    assert_eq!(
        tracker.track(&scene, resized),
        Damage::Region(Region::EMPTY)
    );
    assert!(tracker.commit().is_some());

    assert!(!tracker.new_swapchain(3));
    assert_eq!(tracker.track(&scene, resized), Damage::Full);
}

#[test]
fn a_purge_is_full_damage() {
    let scene = squares(&[(10.0, 10.0, RED)]);
    let mut tracker = warmed(&scene);
    tracker.purge();
    assert_eq!(frame(&mut tracker, &scene), Damage::Full);
}

#[test]
fn a_purge_wipes_the_hashes() {
    let mut tracker = warmed(&squares(&[(10.0, 10.0, RED)]));
    assert!(tracker.holds_geometry());
    tracker.purge();
    assert!(!tracker.holds_geometry());

    let mut again = warmed(&squares(&[(10.0, 10.0, RED)]));
    assert!(!again.new_swapchain(3));
    assert!(!again.holds_geometry());
}

#[test]
fn too_many_instances_is_full_damage() {
    let mut big = Scene::default();
    for i in 0..=MAX_DAMAGE_INSTANCES {
        big.push_quad(quad((i % 300) as f32, 0.0, 1.0, 1.0, RED));
    }
    let small = squares(&[(10.0, 10.0, RED)]);
    let mut tracker = warmed(&small);
    assert_eq!(frame(&mut tracker, &big), Damage::Full);
    // The same frame again is full damage too: the last instance has no stored hash, so a
    // change in it would go unseen.
    assert_eq!(frame(&mut tracker, &big), Damage::Full);
    // Its hashes were not stored, so the frame after it has nothing to compare with.
    assert_eq!(frame(&mut tracker, &small), Damage::Full);
    assert_eq!(frame(&mut tracker, &small), Damage::Region(Region::EMPTY));

    let mut limit = Scene::default();
    for i in 0..MAX_DAMAGE_INSTANCES {
        limit.push_quad(quad((i % 300) as f32, 0.0, 1.0, 1.0, RED));
    }
    assert_eq!(frame(&mut tracker, &limit), Damage::Full);
    assert_eq!(frame(&mut tracker, &limit), Damage::Region(Region::EMPTY));
}

#[test]
fn a_large_region_becomes_full_damage() {
    let corner = |x: f32, y: f32| {
        let mut scene = Scene::default();
        scene.push_quad(quad(x, y, 10.0, 10.0, RED));
        scene
    };
    // The bounds of this frame's change are 400 by 200 px: exactly half the surface.
    let mut tracker = warmed(&corner(0.0, 0.0));
    let tracked = tracker.track(&corner(390.0, 190.0), facts());
    assert_eq!(rects(tracked), [px(0, 0, 10, 10), px(390, 190, 10, 10)]);
    assert!(matches!(
        tracker.region_for_image(Some(1)),
        Damage::Region(_)
    ));
    assert!(tracker.commit().is_some());

    // One row more and the bounds pass half.
    let mut tracker = warmed(&corner(0.0, 0.0));
    tracker.track(&corner(390.0, 191.0), facts());
    assert_eq!(tracker.region_for_image(Some(1)), Damage::Full);
}

#[test]
fn a_failed_frame_keeps_the_old_history() {
    let first = squares(&[(10.0, 10.0, RED)]);
    let second = squares(&[(10.0, 10.0, BLUE)]);
    let third = squares(&[(10.0, 10.0, GREEN)]);
    let mut tracker = warmed(&first);
    frame(&mut tracker, &second);
    assert_eq!(tracker.committed(), 2);

    // Hashed, then the present failed.
    tracker.track(&third, facts());
    tracker.frame_failed();
    assert_eq!(tracker.committed(), 2);
    assert_eq!(tracker.commit(), None);

    // The retry is the same scene. Its hashes must not already hold it, or it would read as
    // unchanged and leave the failed frame's change undrawn.
    assert_eq!(tracker.track(&third, facts()), Damage::Full);
    assert_eq!(tracker.commit(), Some(3));
    let fourth = squares(&[(10.0, 10.0, RED)]);
    tracker.track(&fourth, facts());
    assert_eq!(tracker.region_for_image(Some(2)), Damage::Full);
    assert_eq!(
        rects(tracker.region_for_image(Some(3))),
        [px(10, 10, 20, 20)]
    );
}

#[test]
fn a_dropped_tracker_wipes_itself() {
    let tracker = warmed(&squares(&[(10.0, 10.0, RED)]));
    let before = forgets();
    drop(tracker);
    assert_eq!(forgets(), before + 1);
}

#[test]
fn the_kind_tag_is_part_of_the_hash() {
    // The same 64 bytes as a shadow and then as a glyph: both structs are that size.
    let bytes = [1.0_f32; 16];
    let reach = Some(Bounds::covered(rect(10.0, 10.0, 20.0, 20.0)));
    let mut tracker = DamageTracker::new();
    let mut first = tracker.begin(facts(), 1);
    first.instance(Kind::Shadow, &bytes, NO_CLIP, reach);
    first.finish();
    assert!(tracker.commit().is_some());
    let mut second = tracker.begin(facts(), 1);
    second.instance(Kind::Glyph, &bytes, NO_CLIP, reach);
    assert_eq!(rects(second.finish()), [px(10, 10, 20, 20)]);
}

#[test]
fn an_unsupported_surface_is_full_damage() {
    let scene = squares(&[(10.0, 10.0, RED)]);
    let side = |w, h| FrameFacts {
        surface: Size { w, h },
        ..facts()
    };
    let largest = side(MAX_DAMAGE_SURFACE_PX, MAX_DAMAGE_SURFACE_PX);
    let mut tracker = DamageTracker::new();
    assert_eq!(tracker.track(&scene, largest), Damage::Full);
    assert!(tracker.commit().is_some());
    assert_eq!(
        tracker.track(&scene, largest),
        Damage::Region(Region::EMPTY)
    );
    assert!(tracker.commit().is_some());

    for unsupported in [
        side(0, 400),
        side(400, 0),
        side(MAX_DAMAGE_SURFACE_PX + 1, 400),
        side(400, MAX_DAMAGE_SURFACE_PX + 1),
    ] {
        let mut tracker = warmed(&scene);
        assert_eq!(tracker.track(&scene, unsupported), Damage::Full);
        assert!(tracker.commit().is_some());
        // Nothing was stored for it, so the next frame has nothing to compare with.
        assert_eq!(tracker.track(&scene, unsupported), Damage::Full);
    }
}

#[test]
fn an_unfinished_frame_is_not_trusted() {
    let scene = squares(&[(10.0, 10.0, RED)]);
    let mut tracker = warmed(&scene);
    // Hashed, then neither committed nor failed: it may never have been drawn.
    tracker.track(&squares(&[(10.0, 10.0, BLUE)]), facts());
    assert_eq!(tracker.track(&scene, facts()), Damage::Full);
}

#[test]
fn too_many_images_warn_once() {
    let scene = squares(&[(10.0, 10.0, RED)]);
    let mut tracker = DamageTracker::new();
    assert!(tracker.new_swapchain(MAX_DAMAGE_FRAMES + 1));
    for _ in 0..3 {
        tracker.track(&scene, facts());
        // Nothing changed after the first frame, and still every image takes everything.
        assert_eq!(
            tracker.region_for_image(Some(tracker.committed())),
            Damage::Full
        );
        tracker.commit();
    }
    assert!(!tracker.new_swapchain(MAX_DAMAGE_FRAMES));
    assert_eq!(frame(&mut tracker, &scene), Damage::Full);
    tracker.track(&scene, facts());
    assert_eq!(
        tracker.region_for_image(Some(tracker.committed())),
        Damage::Region(Region::EMPTY)
    );
}

#[test]
fn a_ninth_rect_merges_into_the_nearest() {
    let row = |fill| {
        let items: Vec<_> = (0..9).map(|i| (40.0 * i as f32, 0.0, fill)).collect();
        squares(&items)
    };
    let mut tracker = warmed(&row(RED));
    let damage = rects(frame(&mut tracker, &row(BLUE)));
    assert_eq!(damage.len(), MAX_DAMAGE_RECTS);
    for (i, r) in damage.iter().take(7).enumerate() {
        assert_eq!(*r, px(40 * i as u32, 0, 20, 20));
    }
    // The ninth square, at 320, joined the eighth, at 280: the smallest growth.
    assert_eq!(damage[7], px(280, 0, 60, 20));
}

#[test]
fn an_old_image_takes_full_damage() {
    let scenes = [
        squares(&[(10.0, 10.0, RED)]),
        squares(&[(10.0, 10.0, BLUE)]),
    ];
    let mut tracker = warmed(&scenes[0]);
    for i in 1..10 {
        frame(&mut tracker, &scenes[i % 2]);
    }
    assert_eq!(tracker.committed(), 10);
    tracker.track(&scenes[0], facts());
    assert_eq!(tracker.region_for_image(None), Damage::Full);
    // Frames 4 to 10 and this one: eight frames, the most the history holds.
    assert!(matches!(
        tracker.region_for_image(Some(3)),
        Damage::Region(_)
    ));
    // One frame further back (frame 3 is not in it) and the image takes everything.
    assert_eq!(tracker.region_for_image(Some(2)), Damage::Full);
    // An image cannot hold a frame that was never committed.
    assert_eq!(tracker.region_for_image(Some(11)), Damage::Full);
}

#[test]
fn an_image_takes_every_frame_since() {
    let three = |a, b, c| squares(&[(10.0, 10.0, a), (100.0, 10.0, b), (200.0, 10.0, c)]);
    let mut tracker = warmed(&three(RED, RED, RED));
    frame(&mut tracker, &three(BLUE, RED, RED));
    frame(&mut tracker, &three(BLUE, BLUE, RED));
    tracker.track(&three(BLUE, BLUE, BLUE), facts());
    let (first, second, third) = (px(10, 10, 20, 20), px(100, 10, 20, 20), px(200, 10, 20, 20));
    // Frames 2, 3 and this one, each a different square, since the image drew frame 1.
    assert_eq!(
        rects(tracker.region_for_image(Some(1))),
        [first, second, third]
    );
    assert_eq!(rects(tracker.region_for_image(Some(2))), [second, third]);
    assert_eq!(rects(tracker.region_for_image(Some(3))), [third]);
}

#[test]
fn the_frame_damage_is_this_frames_own_change() {
    let three = |a, b, c| squares(&[(10.0, 10.0, a), (100.0, 10.0, b), (200.0, 10.0, c)]);
    let mut tracker = DamageTracker::new();
    assert_eq!(tracker.frame_damage(), None, "no frame is pending");
    tracker.track(&three(RED, RED, RED), facts());
    assert_eq!(
        tracker.frame_damage(),
        Some(Damage::Full),
        "the first frame"
    );
    tracker.commit();
    assert_eq!(tracker.frame_damage(), None, "a committed frame is history");
    frame(&mut tracker, &three(BLUE, RED, RED));
    let own = tracker.track(&three(BLUE, BLUE, RED), facts());
    // The frame's own change is the second square; the image that drew frame 1 redraws two.
    assert_eq!(tracker.frame_damage(), Some(own));
    assert_eq!(rects(own), [px(100, 10, 20, 20)]);
    assert_eq!(
        rects(tracker.region_for_image(Some(1))),
        [px(10, 10, 20, 20), px(100, 10, 20, 20)]
    );
    // A frame that fails leaves no damage to pass.
    tracker.frame_failed();
    assert_eq!(tracker.frame_damage(), None);
}

/// `damage` with `more` in it.
fn grown_by(damage: Damage, more: PixelRect) -> Damage {
    let Damage::Region(mut region) = damage else {
        return Damage::Full;
    };
    region.add(more);
    Damage::Region(region)
}

#[test]
fn growth_joins_the_frames_history() {
    let scenes = [RED, BLUE, GREEN].map(|fill| squares(&[(10.0, 10.0, fill)]));
    let mut tracker = warmed(&scenes[0]);
    let (square, bar) = (px(10, 10, 20, 20), px(0, 300, 100, 40));
    tracker.track(&scenes[1], facts());
    tracker.grow_pending(|damage| grown_by(damage, bar));
    // What an incremental present passes, and what an image that holds the frame before redraws.
    let grown = Some(vec![square, bar]);
    assert_eq!(tracker.frame_damage().map(rects), grown);
    assert_eq!(Some(rects(tracker.region_for_image(Some(1)))), grown);
    tracker.commit();
    // An image two frames behind takes the growth of the frame it missed.
    tracker.track(&scenes[2], facts());
    assert_eq!(rects(tracker.region_for_image(Some(1))), [square, bar]);
    assert_eq!(rects(tracker.region_for_image(Some(2))), [square]);
    // A region grown past the bound is the whole surface.
    tracker.grow_pending(|damage| grown_by(damage, px(0, 0, 400, 201)));
    assert_eq!(tracker.region_for_image(Some(2)), Damage::Full);
    // With no frame pending there is nothing to grow.
    tracker.commit();
    tracker.grow_pending(|_| panic!("no frame is pending"));
}

#[test]
fn damage_allocates_nothing() {
    let all_kinds = |nudge: f32| {
        let mut scene = Scene::default();
        scene.push_shadow(Shadow {
            bounds: rect(40.0 + nudge, 40.0, 50.0, 30.0),
            radius: 6.0,
            blur: 4.0,
            color: Rgba(0, 0, 0, 90),
        });
        scene.push_quad(quad(30.0, 30.0 + nudge, 80.0, 60.0, RED));
        scene.push_line(Line {
            from: [10.0, 10.0],
            to: [300.0 + nudge, 120.0],
            width: 3.0,
            color: BLUE,
        });
        scene.push_glyph(Glyph {
            bounds: rect(50.0, 50.0, 12.0, 14.0),
            uv: rect(0.0, 0.0, 8.0, 8.0),
            color: GREEN,
        });
        scene.push_color_glyph(ColorGlyph {
            bounds: rect(70.0, 70.0, 14.0, 14.0),
            uv: rect(0.0, 0.0, 8.0, 8.0),
            opacity: 200,
        });
        scene
    };
    let scenes = [all_kinds(0.0), all_kinds(1.0)];
    let nine = |fill| {
        let items: Vec<_> = (0..9).map(|i| (40.0 * i as f32, 0.0, fill)).collect();
        squares(&items)
    };
    let nines = [nine(RED), nine(BLUE)];
    let mut tracker = DamageTracker::new();
    let (mut regions, mut merged, mut unions) = (0, 0, 0);
    // A first frame, a changed one, a failed one and the retry, then frames of nine changing
    // squares (the ninth rectangle merges) and images several frames behind, all counted
    // together.
    let ops = heap_ops(|| {
        for i in 0..4 {
            let damage = tracker.track(&scenes[i % 2], facts());
            let image = tracker.region_for_image(Some(tracker.committed()));
            regions += [damage, image]
                .iter()
                .filter(|d| **d != Damage::Full)
                .count();
            if i == 2 {
                tracker.frame_failed();
            } else {
                tracker.commit();
            }
        }
        for i in 0..6 {
            let damage = tracker.track(&nines[i % 2], facts());
            let image = tracker.region_for_image(Some(tracker.committed().saturating_sub(3)));
            if let Damage::Region(region) = damage {
                merged += usize::from(region.rects().len() == MAX_DAMAGE_RECTS);
            }
            if let Damage::Region(region) = image {
                unions += usize::from(!region.rects().is_empty());
            }
            tracker.commit();
        }
    });
    assert_eq!(ops, 0);
    // Frames 2 and 3 gave regions (two each); the first and the retry gave full damage.
    assert_eq!(regions, 4);
    // The first nine-square frame is full damage (the count changed); the five after it
    // merge their ninth rectangle. An image three frames behind has a union of regions only
    // once the full frame is more than three frames back.
    assert_eq!(merged, 5);
    assert_eq!(unions, 2);
    assert_eq!(tracker.committed(), 9);
}

/// The pixels where `image` differs from `background`.
fn changed_pixels(image: &Image, background: &Image) -> Vec<(u32, u32)> {
    let all = (0..SURFACE.h).flat_map(|y| (0..SURFACE.w).map(move |x| (x, y)));
    all.filter(|&(x, y)| image.pixel(x, y) != background.pixel(x, y))
        .collect()
}

/// For a scene that draws a single instance: every pixel the reference renderer changes
/// lies in the damage the tracker gives for that frame over an empty one.
fn assert_damage_holds_every_drawn_pixel(scene: &Scene) {
    let mut tracker = warmed(&Scene::default());
    let region = rects(frame(&mut tracker, scene));
    assert_eq!(region.len(), 1, "one instance, one rectangle");
    let atlases = ReferenceAtlases::new();
    let empty = render(&Scene::default(), CLEAR, SURFACE, &atlases).image;
    let drawn = render(scene, CLEAR, SURFACE, &atlases).image;
    let changed = changed_pixels(&drawn, &empty);
    assert!(!changed.is_empty(), "the scene drew nothing: an empty test");
    let extent = region[0];
    for (x, y) in changed {
        assert!(
            extent.columns().contains(&x) && extent.rows().contains(&y),
            "pixel ({x}, {y}) changed outside {extent:?}"
        );
    }
}

#[test]
fn a_rounded_bordered_quad_is_inside_its_damage() {
    let mut scene = Scene::default();
    scene.push_quad(Quad {
        radii: [12.0, 3.0, 9.0, 0.0],
        border_width: 2.5,
        border: BLUE,
        ..quad(33.3, 41.7, 70.4, 52.9, RED)
    });
    assert_damage_holds_every_drawn_pixel(&scene);
}

#[test]
fn a_blurred_shadow_is_inside_its_damage() {
    let mut scene = Scene::default();
    scene.push_shadow(Shadow {
        bounds: rect(120.5, 100.25, 60.0, 40.0),
        radius: 10.0,
        blur: 7.5,
        color: Rgba(0, 0, 0, 200),
    });
    assert_damage_holds_every_drawn_pixel(&scene);
}

#[test]
fn a_diagonal_line_is_inside_its_damage() {
    for width in [0.4, 1.0, 3.7, 12.0] {
        let mut scene = Scene::default();
        scene.push_line(Line {
            from: [60.3, 80.7],
            to: [310.2, 255.9],
            width,
            color: RED,
        });
        assert_damage_holds_every_drawn_pixel(&scene);
    }
    let mut dot = Scene::default();
    dot.push_line(Line {
        from: [90.0, 90.0],
        to: [90.0, 90.0],
        width: 9.0,
        color: BLUE,
    });
    assert_damage_holds_every_drawn_pixel(&dot);
}

#[test]
fn a_fractionally_clipped_quad_is_inside_its_damage() {
    let mut scene = Scene::default();
    scene.push_clip(rect(50.5, 60.25, 80.4, 70.6));
    scene.push_quad(quad(20.0, 20.0, 300.0, 300.0, RED));
    assert_damage_holds_every_drawn_pixel(&scene);
}

#[test]
fn extents_snap_out_to_whole_pixels() {
    let mut tracker = warmed(&Scene::default());
    let mut scene = Scene::default();
    scene.push_quad(quad(10.5, 10.5, 20.2, 20.2, RED));
    assert_eq!(rects(frame(&mut tracker, &scene)), [px(10, 10, 21, 21)]);
}

#[test]
fn a_clip_cuts_the_extent() {
    let mut tracker = warmed(&Scene::default());
    let mut scene = Scene::default();
    scene.push_clip(rect(0.0, 0.0, 100.0, 100.0));
    scene.push_quad(quad(80.0, 80.0, 100.0, 100.0, RED));
    assert_eq!(rects(frame(&mut tracker, &scene)), [px(80, 80, 20, 20)]);
}

#[test]
fn an_instance_outside_its_clip_has_no_extent() {
    // Pushed straight into the list: the scene itself drops an instance outside its clip.
    let mut tracker = warmed(&Scene::default());
    let mut hidden = Scene::default();
    hidden.quads.push(crate::scene::Clipped {
        item: quad(300.0, 300.0, 50.0, 50.0, RED),
        clip: rect(0.0, 0.0, 100.0, 100.0),
        darken: 0,
    });
    assert!(rects(frame(&mut tracker, &hidden)).is_empty());
}

#[test]
fn a_nan_extent_is_the_whole_surface() {
    let mut tracker = warmed(&Scene::default());
    let mut scene = Scene::default();
    scene.quads.push(crate::scene::Clipped {
        item: quad(f32::NAN, 10.0, 20.0, 20.0, RED),
        clip: NO_CLIP,
        darken: 0,
    });
    // The whole surface is past the percent rule, so the frame's own damage is full damage.
    assert_eq!(frame(&mut tracker, &scene), Damage::Full);
    // And the stored extent is the whole surface, which the damage alone does not show.
    assert_eq!(unpack(tracker.extents[0]), px(0, 0, 400, 400));
}

#[test]
fn glass_damages_as_its_fallback_quad() {
    // The walk is given the quad a glass surface is drawn as: a frame that holds one is a region
    // from its second frame, of the pixels that quad changes.
    let page = |bounds: Rect, change: fn(&mut crate::scene::Glass)| {
        let mut scene = squares(&[(0.0, 0.0, RED)]);
        let mut glass = crate::test_support::glass_at(bounds);
        change(&mut glass);
        scene.push_glass(glass);
        scene
    };
    let bar = rect(100.0, 100.0, 80.0, 40.0);
    let still = page(bar, |_| {});
    let mut tracker = DamageTracker::new();
    assert_eq!(frame(&mut tracker, &still), Damage::Full);
    assert_eq!(rects(frame(&mut tracker, &still)), []);
    // Its tone is not drawn; its fallback fill is.
    let tinted = page(bar, |g| g.tone = [0.5, 0.5, 0.0, 1.0]);
    assert_eq!(rects(frame(&mut tracker, &tinted)), []);
    let filled = page(bar, |g| g.fallback = BLUE);
    let was = px(100, 100, 80, 40);
    assert_eq!(rects(frame(&mut tracker, &filled)), [was]);
    let moved = page(rect(200.0, 100.0, 80.0, 40.0), |g| g.fallback = BLUE);
    let damage = rects(frame(&mut tracker, &moved));
    assert_eq!(damage, [was, px(200, 100, 80, 40)]);
}

#[test]
fn the_switch_to_fallbacks_damages_every_surface() {
    use crate::draw_plan::glass::{BackdropKeys, GlassPlan};
    let mut scene = squares(&[(0.0, 0.0, RED)]);
    for y in [100.0, 200.0] {
        scene.push_glass(crate::test_support::glass_at(rect(100.0, y, 80.0, 40.0)));
    }
    let mut plan = GlassPlan::new();
    plan.make(
        (&scene, &PictureStamps::ALL),
        facts(),
        &mut BackdropKeys::new(),
    );
    let mut tracker = DamageTracker::new();
    let mut damage_as = |form: GlassForm| {
        let total = scene.instance_counts().iter().sum();
        let mut walk = tracker.begin(facts(), total);
        walk_scene(&mut walk, &scene, form);
        let damage = walk.finish();
        tracker.commit();
        damage
    };
    assert_eq!(damage_as(GlassForm::Pass(&plan)), Damage::Full);
    assert_eq!(rects(damage_as(GlassForm::Pass(&plan))), []);
    let switched = rects(damage_as(GlassForm::Fallback));
    assert_eq!(switched, [px(100, 100, 80, 40), px(100, 200, 80, 40)]);
    assert_eq!(rects(damage_as(GlassForm::Fallback)), []);
}

#[test]
fn a_change_of_placed_glass_is_damage() {
    use crate::draw_plan::glass::{BackdropKeys, GlassPlan};
    use crate::scene::Glass;
    let bar = rect(100.0, 100.0, 80.0, 40.0);
    let page = |glass: Glass| {
        let mut scene = squares(&[(0.0, 0.0, RED)]);
        scene.push_glass(glass);
        scene
    };
    let damage_of = |tracker: &mut DamageTracker, scene: &Scene| {
        let mut plan = GlassPlan::new();
        plan.make(
            (scene, &PictureStamps::ALL),
            facts(),
            &mut BackdropKeys::new(),
        );
        let total = scene.instance_counts().iter().sum();
        let mut walk = tracker.begin(facts(), total);
        walk_scene(&mut walk, scene, GlassForm::Pass(&plan));
        let damage = walk.finish();
        tracker.commit();
        damage
    };
    let still = crate::test_support::glass_at(bar);
    // Each value the glass shows; the last turns the surface to its fallback.
    type Change = fn(&mut Glass);
    let changes: [(&str, Change); 8] = [
        ("tone", |g| g.tone[0] = 0.3),
        ("blur", |g| g.blur_px = 40.0),
        ("lens", |g| g.lens = lens_of(3.0)),
        ("mix", |g| g.mix[1] = 1.0),
        ("rim", |g| g.rim.line[0] = 90.0),
        ("side", |g| g.rim.floor = 0.5),
        ("opacity", |g| g.opacity = 0.5),
        ("fallback", |g| g.fallback_only = true),
    ];
    for (what, change) in changes {
        let mut changed = still;
        change(&mut changed);
        let mut tracker = DamageTracker::new();
        assert_eq!(damage_of(&mut tracker, &page(still)), Damage::Full);
        assert_eq!(rects(damage_of(&mut tracker, &page(still))), [], "{what}");
        let damage = rects(damage_of(&mut tracker, &page(changed)));
        assert_eq!(damage, [px(100, 100, 80, 40)], "{what}");
    }
}
