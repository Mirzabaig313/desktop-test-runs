//! Pictures under glass on the reference: the glass shows their own colours, and nothing they hide.

use super::super::pass::render_glass;
use crate::color::Rgba;
use crate::geometry::Size;
use crate::glass_photos::{HIDDEN_PAGE, HiddenBoxes, leaks, marked};
use crate::glass_scenes::{BLUE, PAGE, PHOTO, RED, SIDE, glass_over, photo_upload};
use crate::scene::{Glass, Picture, Scene};
use crate::test_support::{glass_at, picture_at, rect};
use crate::testing::reference::ReferenceAtlases;

const SURFACE: Size = Size { w: SIDE, h: SIDE };

#[test]
fn glass_over_a_photo_shows_the_photo() {
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&[photo_upload()]);
    let green = Rgba(PHOTO[0], PHOTO[1], PHOTO[2], 255);
    let whole = rect(0.0, 0.0, 400.0, 400.0);
    let quad = render_glass(&glass_over(green, None), PAGE, SURFACE, &atlases);
    for under in [BLUE, RED] {
        let shown = render_glass(&glass_over(under, Some(whole)), PAGE, SURFACE, &atlases);
        assert_eq!(shown.pixels, quad.pixels, "over {under:?}");
    }
}

/// The picture's own mark does what the paint walk's does, each without the other.
#[test]
fn either_mark_turns_glass_over_a_photo_solid() {
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&[photo_upload()]);
    let whole = rect(0.0, 0.0, 400.0, 400.0);
    let drawn = |picture, walk| {
        let scene = marked(glass_over(BLUE, Some(whole)), picture, walk);
        render_glass(&scene, PAGE, SURFACE, &atlases).pixels
    };
    let walk = drawn(false, true);
    assert!(drawn(false, false) != walk, "glass shows the photo");
    assert!(drawn(true, false) == walk, "the picture's mark alone");
}

/// What a photo leaves uncovered shows under the glass as it does beside it: through its fade, at its round
/// corners, and where its slot holds no texture.
#[test]
fn glass_shows_what_a_photo_leaves_uncovered() {
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&[photo_upload()]);
    let scene = |under: Rgba, change: fn(Picture) -> Picture| {
        let mut s = glass_over(under, None);
        s.clear();
        s.push_quad(crate::glass_scenes::plain(
            rect(0.0, 0.0, 400.0, 400.0),
            under,
        ));
        s.push_picture(change(picture_at(rect(100.0, 100.0, 200.0, 200.0))));
        s.push_glass(Glass {
            blur_px: 0.0,
            sharp_px: 0.0,
            ..glass_at(rect(90.0, 90.0, 220.0, 220.0))
        });
        s
    };
    let drawn = |scene: &Scene| render_glass(scene, PAGE, SURFACE, &atlases);
    // The middle of the photo, and its corner.
    for (what, change, middle, corner) in [
        ("whole", (|p| p) as fn(Picture) -> Picture, false, false),
        ("faded", |p| Picture { opacity: 128, ..p }, true, true),
        (
            "round",
            |p| Picture {
                radii: [60.0; 4],
                ..p
            },
            false,
            true,
        ),
        (
            "not decoded",
            |p| Picture {
                texture: crate::backend::TextureSlot::new(9),
                ..p
            },
            true,
            true,
        ),
    ] {
        let [blue, red] = [BLUE, RED].map(|under| drawn(&scene(under, change)));
        let differs = |x, y| blue.pixel(x, y) != red.pixel(x, y);
        assert_eq!(differs(200, 200), middle, "{what}: the middle");
        assert_eq!(differs(106, 106), corner, "{what}: the corner");
    }
}

#[test]
fn glass_shows_photos_and_nothing_they_hide() {
    let (mut shown, mut boxes) = (0, 0);
    for (seed, size) in (40u64..).zip([Size { w: 120, h: 96 }, Size { w: 61, h: 150 }]) {
        let mut atlases = ReferenceAtlases::new();
        let mut frames = HiddenBoxes::new(seed, size);
        for frame in 0..120 {
            let next = frames.next();
            atlases.apply(&next.uploads);
            let image = render_glass(&next.scene, HIDDEN_PAGE, size, &atlases);
            assert_eq!(leaks(&image.pixels), 0, "{size:?}, frame {frame}");
            boxes += next.boxes;
            if let Some(([x, y], green)) = next.shown {
                // Past the plan's four layers it is solid.
                let pixel = image.pixel(x, y);
                let solid = pixel == [0, 30, 0, 255];
                assert!(
                    solid || pixel[1].abs_diff(green) <= 1,
                    "{size:?}, frame {frame}"
                );
                shown += usize::from(!solid);
            }
        }
    }
    println!("reference hidden boxes | {boxes} boxes, {shown} surfaces show their photo");
    assert!(boxes > 300 && shown > 25);
}
