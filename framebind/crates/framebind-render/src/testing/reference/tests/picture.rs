//! Pictures through the reference: the texels a slot's create carries, drawn in both colour
//! forms, cropped by the source rectangle, cut by the rounded corners, the same from an emulated
//! atlas as from a texture per slot, the same in every routing, and wiped when they go.

use std::num::NonZero;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::available_parallelism;

use super::*;
use crate::alloc_count::heap_ops;
use crate::backend::{PictureUpload, TextureSlot};
use crate::identity::MAX_REFERENCE_CHANNEL_DELTA;
use crate::pack::opaque::FrameOrdering;
use crate::scene::Picture;
use crate::testing::reference::coordinates::Coordinates;
use crate::testing::reference::fuzz::{SplitMix64, generate_pictured, run_seeds};
use crate::testing::reference::ordered::render_ordered;
use crate::testing::reference::pictures::{self, PictureForm};

const SURFACE: Size = Size { w: 32, h: 32 };
const FORMS: [PictureForm; 2] = [PictureForm::Unorm, PictureForm::Srgb];
const GREY: Rgba = Rgba(90, 96, 104, 255);

/// A create of `slot`, `width` by `height` texels.
fn create(slot: u32, width: u32, height: u32, pixels: Vec<u8>) -> TextureUpload {
    TextureUpload::Picture(PictureUpload::Create {
        slot: TextureSlot::new(slot),
        width,
        height,
        opaque: false,
        pixels,
    })
}

fn release(slot: u32) -> TextureUpload {
    TextureUpload::Picture(PictureUpload::Release {
        slot: TextureSlot::new(slot),
    })
}

/// Atlases with `steps` applied, drawing pictures in `form`.
fn atlases_with(steps: &[TextureUpload], form: PictureForm) -> ReferenceAtlases {
    let mut atlases = ReferenceAtlases::new();
    atlases.pictures.set_form(form);
    atlases.apply(steps);
    atlases
}

/// A picture of `slot` with square corners, at full opacity.
fn picture(bounds: Rect, uv: Rect, slot: u32) -> Picture {
    Picture {
        bounds,
        uv,
        radii: [0.0; 4],
        opacity: 255,
        texture: TextureSlot::new(slot),
        generation: 1,
        opaque: false,
        secret: false,
    }
}

/// The scene `push` builds, drawn over `clear` from `atlases`.
fn drawn(atlases: &ReferenceAtlases, clear: Rgba, push: impl FnOnce(&mut Scene)) -> Image {
    let mut s = Scene::default();
    push(&mut s);
    render(&s, clear, SURFACE, atlases).image
}

/// `width` by `height` texels, row by row, each `texel(x, y)`.
fn texels(width: u32, height: u32, texel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for y in 0..height {
        for x in 0..width {
            bytes.extend(texel(x, y));
        }
    }
    bytes
}

/// A premultiplied encoded texel of the straight colour `rgb` at `alpha`.
fn premultiplied(rgb: [u8; 3], alpha: u8) -> [u8; 4] {
    let c = |v: u8| ((u16::from(v) * u16::from(alpha) + 127) / 255) as u8;
    [c(rgb[0]), c(rgb[1]), c(rgb[2]), alpha]
}

/// Texels of random colour at `alpha(x, y)`, premultiplied, from `seed`.
fn random_texels(width: u32, height: u32, seed: u64, alpha: impl Fn(u32, u32) -> u8) -> Vec<u8> {
    let mut rng = SplitMix64::new(seed);
    let mut byte = move || (rng.next_u64() >> 56) as u8;
    let mut bytes = Vec::new();
    for y in 0..height {
        for x in 0..width {
            bytes.extend(premultiplied([byte(), byte(), byte()], alpha(x, y)));
        }
    }
    bytes
}

/// The four bytes of texel `(x, y)` of tight rows `width` texels wide.
fn texel_of(bytes: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let at = 4 * (y * width + x) as usize;
    [0, 1, 2, 3].map(|c| bytes[at + c])
}

#[test]
fn an_opaque_picture_draws_its_texels_exactly() {
    let bytes = random_texels(6, 5, 11, |_, _| 255);
    for form in FORMS {
        let atlases = atlases_with(&[create(4, 6, 5, bytes.clone())], form);
        let image = drawn(&atlases, Rgba(10, 200, 30, 255), |s| {
            s.push_picture(picture(
                rect(3.0, 4.0, 6.0, 5.0),
                rect(0.0, 0.0, 6.0, 5.0),
                4,
            ));
            // A crop of whole texels, 1:1.
            s.push_picture(picture(
                rect(20.0, 20.0, 3.0, 3.0),
                rect(2.0, 1.0, 3.0, 3.0),
                4,
            ));
        });
        for y in 0..5 {
            for x in 0..6 {
                let texel = texel_of(&bytes, 6, x, y);
                assert_eq!(image.pixel(3 + x, 4 + y), texel, "{form:?} ({x}, {y})");
            }
        }
        for y in 0..3 {
            for x in 0..3 {
                let texel = texel_of(&bytes, 6, 2 + x, 1 + y);
                assert_eq!(
                    image.pixel(20 + x, 20 + y),
                    texel,
                    "{form:?} crop ({x}, {y})"
                );
            }
        }
        assert_eq!(image.pixel(2, 4), [10, 200, 30, 255], "{form:?}: outside");
        assert_eq!(image.pixel(9, 8), [10, 200, 30, 255], "{form:?}: outside");
    }
}

#[test]
fn form_u_keeps_colour_at_a_transparent_edge() {
    // An opaque colour beside a transparent texel, stretched 8 times: the filtered texels
    // between them fade, and in form U keep the colour, as the texel was premultiplied.
    let colour = [200, 120, 40];
    let bytes = [premultiplied(colour, 255), [0; 4]].concat();
    let atlases = atlases_with(&[create(0, 2, 1, bytes)], PictureForm::Unorm);
    let image = drawn(&atlases, Rgba(0, 0, 0, 0), |s| {
        s.push_picture(picture(
            rect(0.0, 0.0, 16.0, 1.0),
            rect(0.0, 0.0, 2.0, 1.0),
            0,
        ));
    });
    let mut partial = 0;
    for x in 0..16 {
        let [r, g, b, a] = image.pixel(x, 0);
        if a == 0 {
            continue;
        }
        partial += u32::from(a < 255);
        let share = f64::from(a) / 255.0;
        for (got, want) in [r, g, b].into_iter().zip(colour) {
            let expected = enc(dec(want) * share);
            assert!(
                got.abs_diff(expected) <= 1,
                "pixel {x}: {got} against {expected} at alpha {a}"
            );
        }
    }
    assert!(partial >= 4, "only {partial} pixels fade");
}

/// The pixels where `a` and `b` differ, and the largest channel difference.
fn differing(a: &Image, b: &Image, at: impl Fn(u32, u32) -> bool) -> (u32, u8) {
    let (mut count, mut largest) = (0, 0);
    for y in 0..a.height {
        for x in 0..a.width {
            if !at(x, y) {
                continue;
            }
            let delta = (0..4)
                .map(|c| a.pixel(x, y)[c].abs_diff(b.pixel(x, y)[c]))
                .max()
                .unwrap_or(0);
            count += u32::from(delta > 0);
            largest = largest.max(delta);
        }
    }
    (count, largest)
}

#[test]
fn form_s_differs_only_at_partial_alpha() {
    // Rows of opaque, transparent and partial texels, then a mixed row, drawn 1:1 at (4, 4).
    let alpha = |x: u32, y: u32| match y {
        0 => 255,
        1 => 0,
        2 => 1 + (x * 37 % 254) as u8,
        _ => [0, 255, 128, 30][x as usize % 4],
    };
    let bytes = random_texels(16, 4, 5, alpha);
    let draw = |form, bounds: Rect| {
        let atlases = atlases_with(&[create(1, 16, 4, bytes.clone())], form);
        drawn(&atlases, GREY, |s| {
            s.push_picture(picture(bounds, rect(0.0, 0.0, 16.0, 4.0), 1));
        })
    };
    let one_to_one = rect(4.0, 4.0, 16.0, 4.0);
    let (u, s) = (
        draw(PictureForm::Unorm, one_to_one),
        draw(PictureForm::Srgb, one_to_one),
    );
    let inside = |x: u32, y: u32| (4..20).contains(&x) && (4..8).contains(&y);
    let partial = |x: u32, y: u32| inside(x, y) && !matches!(alpha(x - 4, y - 4), 0 | 255);
    let (whole, _) = differing(&u, &s, |x, y| !partial(x, y));
    let (at_partial, largest) = differing(&u, &s, partial);
    assert_eq!(
        whole, 0,
        "an opaque or transparent texel or the clear differs"
    );
    assert!(at_partial > 0, "no partial texel differs");
    let partial_texels = (0..16)
        .flat_map(|x| (0..4).map(move |y| (x, y)))
        .filter(|&(x, y)| !matches!(alpha(x, y), 0 | 255))
        .count();
    println!(
        "form S against form U, 1:1: {at_partial} of {partial_texels} partial-alpha pixels \
         differ, by at most {largest} levels; 0 of the opaque and transparent ones"
    );
    let scaled = rect(1.5, 2.25, 28.0, 9.0);
    let (u, s) = (
        draw(PictureForm::Unorm, scaled),
        draw(PictureForm::Srgb, scaled),
    );
    let (count, largest) = differing(&u, &s, |_, _| true);
    println!(
        "form S against form U, scaled 1.75 by 2.25 (filtering in linear against encoded): \
         {count} of {} pixels differ, by at most {largest} levels",
        SURFACE.w * SURFACE.h
    );
}

/// Three pictures' texels: their sizes and premultiplied bytes, some of partial alpha.
fn three_images() -> [([u32; 2], Vec<u8>); 3] {
    let partial = |x: u32, y: u32| [255, 255, 160, 0, 255, 40][((x + 2 * y) % 6) as usize];
    [
        ([5, 4], random_texels(5, 4, 1, partial)),
        ([7, 7], random_texels(7, 7, 2, |_, _| 255)),
        ([3, 6], random_texels(3, 6, 3, partial)),
    ]
}

/// One picture of the atlas test: its image, bounds, source rectangle, radius and opacity.
type AtlasTestPicture = (usize, Rect, Rect, f32, u8);

/// The pictures of the atlas test: 1:1, scaled up and down, cropped on whole and on fractional
/// texels, rounded and faded. Every source rectangle lies inside its picture and has sides of at
/// least one texel, the condition of the atlas's bound.
fn atlas_test_pictures() -> [AtlasTestPicture; 6] {
    [
        (
            0,
            rect(1.0, 1.0, 5.0, 4.0),
            rect(0.0, 0.0, 5.0, 4.0),
            0.0,
            255,
        ),
        (
            1,
            rect(8.25, 1.5, 17.5, 17.5),
            rect(0.0, 0.0, 7.0, 7.0),
            4.0,
            255,
        ),
        (
            2,
            rect(26.0, 1.0, 2.0, 4.0),
            rect(0.0, 0.0, 3.0, 6.0),
            0.0,
            200,
        ),
        (
            1,
            rect(2.0, 20.0, 10.0, 7.5),
            rect(1.0, 2.0, 4.0, 3.0),
            2.0,
            255,
        ),
        (
            0,
            rect(14.0, 22.0, 9.0, 8.0),
            rect(0.5, 0.25, 3.5, 3.0),
            0.0,
            255,
        ),
        (
            2,
            rect(25.5, 10.0, 6.0, 15.0),
            rect(0.75, 1.5, 1.75, 4.25),
            1.0,
            255,
        ),
    ]
}

/// The atlas of the test: side 32, each image at the place of `places` with a gutter of one
/// texel round it of `gutter`, every other texel transparent.
fn emulated_atlas(
    images: &[([u32; 2], Vec<u8>); 3],
    places: [[u32; 2]; 3],
    gutter: [u8; 4],
) -> Vec<u8> {
    let side = 32;
    let mut bytes = vec![0; 4 * side * side];
    for (([w, h], pixels), [px, py]) in images.iter().zip(places) {
        for y in py - 1..py + h + 1 {
            for x in px - 1..px + w + 1 {
                let inside = (px..px + w).contains(&x) && (py..py + h).contains(&y);
                let texel = match inside {
                    true => texel_of(pixels, *w, x - px, y - py),
                    false => gutter,
                };
                let at = 4 * (y as usize * side + x as usize);
                bytes[at..at + 4].copy_from_slice(&texel);
            }
        }
    }
    bytes
}

/// How far a pixel drawn from the emulated atlas may be from the same pixel drawn from a texture
/// per slot, in levels: the texel position is normalised by another side (the atlas's, a power of
/// two, against the picture's own) and offset by the region's place, and the `f32` rounding of the
/// two differs by a few units in the last place, which moves a bilinear blend by up to one level.
const MAX_ATLAS_CHANNEL_DELTA: u8 = 1;

#[test]
fn the_atlas_draws_what_textures_draw() {
    let images = three_images();
    let places = [[1, 1], [8, 1], [17, 1]];
    let per_slot: Vec<TextureUpload> = images
        .iter()
        .enumerate()
        .map(|(slot, ([w, h], pixels))| create(slot as u32, *w, *h, pixels.clone()))
        .collect();
    let scene = |pictures: &[AtlasTestPicture], atlas: bool| {
        let mut s = Scene::default();
        for &(image, bounds, uv, radius, opacity) in pictures {
            let [ox, oy] = places[image].map(|v| v as f32);
            let (slot, uv) = match atlas {
                true => (0, rect(uv.x + ox, uv.y + oy, uv.w, uv.h)),
                false => (image as u32, uv),
            };
            s.push_picture(Picture {
                radii: [radius; 4],
                opacity,
                ..picture(bounds, uv, slot)
            });
        }
        s
    };
    // A side under one texel, drawn scaled: the sample point is the side's middle (here texel
    // x 4.8 of a picture 5 texels wide), and the bilinear read takes the texel past it too, with a
    // weight above zero. From the picture's own texture that is the edge texel again (clamp to
    // edge); in the atlas it is the gutter. The bound does not hold there, as on a GPU.
    let sub_texel = [(
        0,
        rect(2.0, 2.0, 8.0, 8.0),
        rect(4.6, 0.0, 0.4, 4.0),
        0.0,
        255,
    )];
    for form in FORMS {
        let per_slot = atlases_with(&per_slot, form);
        let atlased_scene = |pictures: &[AtlasTestPicture], gutter| {
            let atlas = create(0, 32, 32, emulated_atlas(&images, places, gutter));
            render(
                &scene(pictures, true),
                GREY,
                SURFACE,
                &atlases_with(&[atlas], form),
            )
            .image
        };
        let own = render(&scene(&sub_texel, false), GREY, SURFACE, &per_slot).image;
        let gutter_read = atlased_scene(&sub_texel, [0; 4]);
        let diff = compare_rgba(&own.pixels, &gutter_read.pixels, SURFACE.w);
        assert!(
            diff.max_channel_delta > MAX_ATLAS_CHANNEL_DELTA,
            "{form:?}: a sub-texel side reads no gutter: {diff:?}"
        );
        assert_ne!(
            atlased_scene(&sub_texel, [255, 0, 0, 255]),
            gutter_read,
            "{form:?}"
        );
        println!(
            "a sub-texel side at the picture's edge, {form:?}: {} pixels differ, by up to {} levels",
            diff.differing_pixels, diff.max_channel_delta
        );
        let pictures = atlas_test_pictures();
        let textures = render(&scene(&pictures, false), GREY, SURFACE, &per_slot).image;
        let atlased = |gutter| atlased_scene(&pictures, gutter);
        let transparent = atlased([0; 4]);
        let diff = compare_rgba(&textures.pixels, &transparent.pixels, SURFACE.w);
        assert!(
            diff.max_channel_delta <= MAX_ATLAS_CHANNEL_DELTA,
            "{form:?}: {diff:?}"
        );
        println!(
            "atlas against textures, {form:?}: {} of {} pixels differ, by at most {} level",
            diff.differing_pixels,
            SURFACE.w * SURFACE.h,
            diff.max_channel_delta
        );
        // An opaque red gutter draws the same bytes: the inset keeps it out of every sample, or
        // reads it with a weight of zero.
        assert_eq!(atlased([255, 0, 0, 255]), transparent, "{form:?}");
    }
}

#[test]
fn rounded_corners_cover_as_a_quad_does() {
    let white = vec![255; 4 * 20 * 15];
    let radii = [6.0, 2.0, 8.0, 0.0];
    let bounds = rect(2.5, 3.25, 20.0, 15.0);
    for form in FORMS {
        let atlases = atlases_with(&[create(0, 20, 15, white.clone())], form);
        let pictured = drawn(&atlases, BLACK, |s| {
            s.push_picture(Picture {
                radii,
                ..picture(bounds, rect(0.0, 0.0, 20.0, 15.0), 0)
            });
        });
        let quad = drawn(&atlases, BLACK, |s| {
            s.push_quad(Quad {
                radii,
                ..quad(bounds, WHITE)
            });
        });
        let diff = compare_rgba(&quad.pixels, &pictured.pixels, SURFACE.w);
        assert_eq!(diff.differing_pixels, 0, "{form:?}: {diff:?}");
        // The corners are cut: the top-left pixel is not white.
        assert_ne!(pictured.pixel(2, 3), [255; 4], "{form:?}");
    }
}

#[test]
fn the_source_rectangle_crops_without_bleeding() {
    // A 2 by 2 block of one colour in a frame of another, cropped to the block and stretched ten
    // times: no pixel takes any of the frame's red.
    let inner = [30, 160, 90, 255];
    let bytes = texels(6, 6, |x, y| {
        match (2..4).contains(&x) && (2..4).contains(&y) {
            true => inner,
            false => [250, 20, 20, 255],
        }
    });
    for form in FORMS {
        let atlases = atlases_with(&[create(2, 6, 6, bytes.clone())], form);
        let image = drawn(&atlases, BLACK, |s| {
            s.push_picture(picture(
                rect(4.0, 4.0, 20.0, 20.0),
                rect(2.0, 2.0, 2.0, 2.0),
                2,
            ));
        });
        for y in 4..24 {
            for x in 4..24 {
                assert_eq!(image.pixel(x, y), inner, "{form:?} ({x}, {y})");
            }
        }
    }
}

#[test]
fn textures_are_wiped_on_release_and_drop() {
    let mut atlases = ReferenceAtlases::new();
    // A create copies the lent pixels into the slot and wipes nothing: the caller's step wipes
    // its own when it drops.
    let steps = [create(3, 4, 2, vec![7; 32]), create(5, 3, 3, vec![9; 36])];
    assert_eq!(wiped_by(|| atlases.apply(&steps)), 0);
    assert_eq!(atlases.pictures.count(), 2);
    // A release wipes the slot's 32 bytes.
    assert_eq!(wiped_by(|| atlases.apply(&[release(3)])), 32);
    assert!(atlases.pictures.texture(TextureSlot::new(3)).is_none());
    // A replace in one list (a release, then a create of the same slot) wipes the old texture.
    let replace = [release(5), create(5, 1, 1, vec![1; 4])];
    assert_eq!(wiped_by(|| atlases.apply(&replace)), 36);
    // A refused create (its slot holds a picture) wipes its copy and leaves the slot as it was.
    let refused = [create(5, 2, 2, vec![2; 16])];
    assert_eq!(wiped_by(|| atlases.apply(&refused)), 16);
    let kept = atlases
        .pictures
        .texture(TextureSlot::new(5))
        .map(|t| t.size());
    assert_eq!(kept, Some([1.0, 1.0]));
    // A create and a release of one slot in one list cancel: the copy is wiped, the slot empty.
    let cancel = [create(6, 2, 1, vec![3; 8]), release(6)];
    assert_eq!(wiped_by(|| atlases.apply(&cancel)), 8);
    assert!(atlases.pictures.texture(TextureSlot::new(6)).is_none());
    // The drop wipes every texture left: slot 5's 4 bytes.
    assert_eq!(wiped_by(|| drop(atlases)), 4);
}

#[test]
fn a_refused_create_leaves_its_slot_empty() {
    // Pixels of the wrong length, a side of 0, a slot past the bound: refused by the plan, so a
    // picture of the slot draws nothing.
    let refused = [
        create(0, 2, 2, vec![255; 12]),
        create(1, 0, 2, Vec::new()),
        create(128, 1, 1, vec![255; 4]),
    ];
    let atlases = atlases_with(&refused, PictureForm::Unorm);
    assert_eq!(atlases.pictures.count(), 0);
    let image = drawn(&atlases, GREY, |s| {
        s.push_picture(picture(
            rect(0.0, 0.0, 8.0, 8.0),
            rect(0.0, 0.0, 2.0, 2.0),
            0,
        ));
    });
    assert!(image.pixels.chunks(4).all(|p| p == [90, 96, 104, 255]));
}

/// The grey and colour atlases of 8 texels, and picture slots 0 (a photo-like opaque one) and 1
/// (one with partial alpha), in `form`.
fn routing_atlases(form: PictureForm) -> ReferenceAtlases {
    let mut atlases = atlases_with(
        &[
            create(0, 6, 5, random_texels(6, 5, 21, |_, _| 255)),
            create(
                1,
                4,
                4,
                random_texels(4, 4, 22, |x, y| [255, 90, 0, 200][((x + y) % 4) as usize]),
            ),
        ],
        form,
    );
    atlases.apply(&[
        TextureUpload::Resize(8),
        TextureUpload::ColorResize(8),
        TextureUpload::region(Atlas::Grey, 0, 0, 8, 8, vec![200; 64]),
        TextureUpload::region(Atlas::Color, 0, 0, 8, 8, [90, 160, 220, 255].repeat(64)),
    ]);
    atlases
}

/// A page, a picture straight over it, a card with a shadow and a border, pictures on the card
/// and under its text, a picture of a slot with no texture, a scrim, a clipped picture, and a
/// panel with an interior over part of a picture, a line between them.
fn pictured_scene() -> Scene {
    let mut s = Scene::default();
    s.push_quad(quad(rect(0.0, 0.0, 64.0, 64.0), Rgba(238, 238, 242, 255)));
    s.push_picture(picture(
        rect(40.0, 3.0, 18.0, 15.0),
        rect(0.0, 0.0, 6.0, 5.0),
        0,
    ));
    s.push_shadow(Shadow {
        bounds: rect(5.5, 7.25, 34.0, 22.0),
        radius: 6.0,
        blur: 3.0,
        color: Rgba(0, 0, 0, 110),
    });
    s.push_quad(Quad {
        bounds: rect(4.5, 5.25, 34.0, 22.0),
        radii: [6.0; 4],
        fill: Rgba(252, 252, 255, 255),
        border_width: 1.5,
        border: Rgba(110, 120, 140, 255),
    });
    s.push_picture(Picture {
        radii: [4.0, 4.0, 0.0, 0.0],
        ..picture(rect(6.0, 6.75, 30.5, 12.0), rect(0.5, 0.0, 5.0, 4.5), 0)
    });
    s.push_glyph(Glyph {
        bounds: rect(8.0, 20.0, 8.0, 6.0),
        uv: rect(0.0, 0.0, 8.0, 8.0),
        color: Rgba(10, 10, 10, 255),
    });
    s.push_picture(picture(
        rect(20.0, 19.0, 4.0, 4.0),
        rect(0.0, 0.0, 4.0, 4.0),
        1,
    ));
    s.push_picture(picture(
        rect(0.0, 30.0, 10.0, 10.0),
        rect(0.0, 0.0, 4.0, 4.0),
        9,
    ));
    s.push_quad(quad(rect(0.0, 0.0, 64.0, 64.0), Rgba(0, 0, 0, 90)));
    s.push_clip(rect(10.25, 34.5, 20.0, 9.75));
    s.push_picture(Picture {
        opacity: 180,
        ..picture(rect(8.0, 32.0, 25.0, 14.0), rect(0.0, 0.0, 4.0, 4.0), 1)
    });
    s.pop_clip();
    s.push_picture(picture(
        rect(34.0, 30.0, 24.0, 20.0),
        rect(1.0, 1.0, 4.0, 3.0),
        0,
    ));
    // A line between the picture and the panel: the scrim's run ends at the picture and the line
    // both, so the scene keeps its order whichever of the two the packer ends a run at.
    s.push_line(Line {
        from: [36.0, 52.0],
        to: [56.0, 50.0],
        width: 1.5,
        color: Rgba(200, 60, 60, 255),
    });
    s.push_quad(Quad {
        bounds: rect(44.25, 38.5, 18.0, 20.0),
        radii: [5.0, 5.0, 2.0, 2.0],
        fill: Rgba(255, 255, 255, 255),
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    });
    s
}

/// The most pixels of the 4,096 of `routings_agree_on_pictures` that may differ between the
/// interpolated and the position routing with the pictures alone: twice the 6 a run gives in form
/// U (0 in form S), 0.3% against stage 0b's 0.1% for the other kinds.
const MAX_INTERPOLATED_PICTURE_PIXELS: u64 = 12;

#[test]
fn routings_agree_on_pictures() {
    let surface = Size { w: 64, h: 64 };
    let scene = pictured_scene();
    for form in FORMS {
        let atlases = routing_atlases(form);
        let position = render(&scene, GREY, surface, &atlases).image;
        let without = render(&scene, GREY, surface, &routing_atlases_without(form)).image;
        assert_ne!(position, without, "{form:?}: the pictures draw");
        let clamped = render_clamped(&scene, GREY, surface, &atlases).image;
        let diff = compare_rgba(&position.pixels, &clamped.pixels, surface.w);
        assert_eq!(diff.differing_pixels, 0, "{form:?} clamped: {diff:?}");
        for ordering in [FrameOrdering::Depth, FrameOrdering::Runs] {
            let ordered = render_ordered(&scene, GREY, surface, &atlases, ordering);
            let diff = compare_rgba(&clamped.pixels, &ordered.image.pixels, surface.w);
            assert_eq!(diff.differing_pixels, 0, "{form:?} {ordering:?}: {diff:?}");
            assert!(ordered.interiors >= 2, "{form:?} {ordering:?}: interiors");
            if ordering == FrameOrdering::Depth {
                assert!(
                    ordered.hidden_under_interiors > 0,
                    "{form:?}: nothing hidden"
                );
            }
        }
        // Today's interpolating shaders against the position variants: at most one level, as
        // stage 0b's bound has it. The share of pixels that differ is not held to that bound's
        // 0.1%: the snapped vertices move a scaled, filtered picture's texel position, and more
        // of its pixels sit near a rounding edge than a flat quad's do. The counts are printed.
        let interpolated = |scene: &Scene| {
            let a = render(scene, GREY, surface, &atlases).image;
            let b = render_with(scene, GREY, surface, &atlases, Coordinates::Interpolated).image;
            compare_rgba(&a.pixels, &b.pixels, surface.w)
        };
        let alone = interpolated(&pictures_alone(&scene));
        let whole = interpolated(&scene);
        for diff in [alone, whole] {
            let delta = diff.max_channel_delta;
            assert!(
                delta <= MAX_REFERENCE_CHANNEL_DELTA,
                "{form:?} interpolated: {diff:?}"
            );
        }
        assert!(
            alone.differing_pixels <= MAX_INTERPOLATED_PICTURE_PIXELS,
            "{form:?} interpolated: {alone:?}"
        );
        println!(
            "interpolated against position, {form:?}: pictures alone {} of {} pixels differ, the \
             scene {}",
            alone.differing_pixels,
            surface.w * surface.h,
            whole.differing_pixels
        );
    }
}

/// The pictures of `scene` alone, each under its clip.
fn pictures_alone(scene: &Scene) -> Scene {
    let mut alone = Scene::default();
    for c in &scene.pictures {
        alone.push_clip(c.clip);
        // `Picture` is neither `Clone` nor `Copy`; a struct update copies its fields, which are.
        alone.push_picture(Picture { ..c.item });
        alone.pop_clip();
    }
    alone
}

/// [`routing_atlases`] without the picture slots: the same scene draws no picture.
fn routing_atlases_without(form: PictureForm) -> ReferenceAtlases {
    let mut atlases = routing_atlases(form);
    atlases.apply(&[release(0), release(1)]);
    atlases
}

#[test]
fn drawing_a_picture_allocates_nothing() {
    for form in FORMS {
        drawing_allocates_nothing_in(form);
    }
}

/// One picture drawn in each routing in `form`, with no heap operation.
fn drawing_allocates_nothing_in(form: PictureForm) {
    let atlases = routing_atlases(form);
    let mut scene = Scene::default();
    scene.push_picture(Picture {
        radii: [3.0; 4],
        ..picture(rect(1.5, 2.0, 20.0, 17.0), rect(0.0, 0.0, 6.0, 5.0), 0)
    });
    let instance = scene
        .picture_instances()
        .next()
        .expect("one picture pushed");
    let mut target = target::Target::new(Image::filled(SURFACE, [0, 0, 0, 255]));
    for coordinates in [Coordinates::Position, Coordinates::Interpolated] {
        let ops = heap_ops(|| {
            pictures::draw(&mut target, &scene, (0, &instance), &atlases, coordinates);
        });
        assert_eq!(ops, 0, "{form:?} {coordinates:?}");
    }
    let ops = heap_ops(|| pictures::draw_clamped(&mut target, &scene, (0, &instance), &atlases));
    assert_eq!(ops, 0, "{form:?} clamped");
}

#[test]
fn applying_a_create_allocates_its_copy_once() {
    let mut atlases = ReferenceAtlases::new();
    let steps = [create(0, 4, 4, vec![255; 64])];
    // Three allocations (the list of copied steps, the copy of the pixels, the list of kept
    // steps) and the frees of the two lists; the pixels move into the slot.
    assert_eq!(heap_ops(|| atlases.apply(&steps)), 5);
}

/// The fuzz scenes with pictures each routing draws.
const PICTURED_SCENES: u64 = 4_000;

/// The fewest of them that draw a picture from a slot with a texture, below what the generator
/// gives (a run gives about two thirds of the scenes), so a change that stops drawing pictures
/// fails.
const MIN_SCENES_WITH_PICTURE: u64 = 2_000;

/// What the run of pictured scenes held.
#[derive(Default)]
struct PicturedSeen {
    /// Scenes that kept a picture of a slot with a texture.
    drew: AtomicU64,
}

/// Draws the pictured scene of `seed` in every routing and with and without the clear-colour
/// rule; whether a picture of a slot with a texture survived in it, or the failure.
fn pictured_routings_agree(seed: u64, seen: &PicturedSeen) -> Result<bool, String> {
    let fuzz = crate::testing::reference::fuzz::SURFACE;
    let case = generate_pictured(seed, false);
    let painter = render_clamped(&case.scene, case.clear, fuzz, &case.atlases).image;
    let mut images = vec![("position", case.render())];
    for (name, ordering) in [
        ("depth", FrameOrdering::Depth),
        ("runs", FrameOrdering::Runs),
    ] {
        images.push((name, case.render_ordered(ordering).image));
    }
    images.push(("clear-colour rule", generate_pictured(seed, true).render()));
    for (name, image) in images {
        let diff = compare_rgba(&painter.pixels, &image.pixels, fuzz.w);
        if diff.differing_pixels != 0 {
            return Err(format!(
                "seed {seed} with pictures: {name} differs from the clamped routing in {} pixels \
                 (largest channel difference {}, first at {:?})",
                diff.differing_pixels, diff.max_channel_delta, diff.first_differing_px
            ));
        }
    }
    let textured = |p: &crate::scene::Clipped<Picture>| {
        case.atlases.pictures.texture(p.item.texture).is_some()
    };
    let drew = case.scene.pictures.iter().any(textured);
    seen.drew.fetch_add(u64::from(drew), Ordering::Relaxed);
    Ok(drew)
}

#[test]
fn fuzzed_pictures_agree_in_every_routing() {
    let threads = available_parallelism().map_or(1, NonZero::get);
    let seen = PicturedSeen::default();
    let with_picture = run_seeds(PICTURED_SCENES, threads, &|seed| {
        pictured_routings_agree(seed, &seen)
    })
    .unwrap_or_else(|message| panic!("{message}"));
    println!("{with_picture} of {PICTURED_SCENES} scenes drew a picture");
    assert_eq!(with_picture, seen.drew.load(Ordering::Relaxed));
    assert!(
        with_picture >= MIN_SCENES_WITH_PICTURE,
        "a picture with a texture in only {with_picture} of {PICTURED_SCENES} scenes"
    );
}

#[test]
fn pictures_between_quad_batches_draw_in_order() {
    // A picture alone between two quad batches: the packer ends the run at the picture, so the
    // panel after it draws after it, not joined to the page's run before it.
    let surface = Size { w: 64, h: 64 };
    let mut scene = Scene::default();
    scene.push_quad(quad(rect(0.0, 0.0, 64.0, 64.0), Rgba(238, 238, 242, 255)));
    scene.push_picture(picture(
        rect(8.0, 8.0, 40.0, 30.0),
        rect(0.0, 0.0, 6.0, 5.0),
        0,
    ));
    scene.push_quad(quad(rect(20.25, 16.5, 30.0, 30.0), WHITE));
    let kinds: Vec<Kind> = scene.batches().iter().map(|b| b.kind).collect();
    assert_eq!(kinds, [Kind::Quad, Kind::Picture, Kind::Quad]);
    let atlases = routing_atlases(PictureForm::Unorm);
    let painter = render_clamped(&scene, GREY, surface, &atlases).image;
    for ordering in [FrameOrdering::Depth, FrameOrdering::Runs] {
        let ordered = render_ordered(&scene, GREY, surface, &atlases, ordering);
        let diff = compare_rgba(&painter.pixels, &ordered.image.pixels, surface.w);
        assert_eq!(diff.differing_pixels, 0, "{ordering:?}: {diff:?}");
    }
}
