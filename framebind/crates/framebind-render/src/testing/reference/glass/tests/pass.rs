//! The whole glass pass on the CPU: what a surface shows over known backdrops, what it may read,
//! and what its values draw at the edge.

use super::super::pass::render_glass;
use super::super::{Rounding, Texels, blur, run_pass};
use crate::backend::{Atlas, TextureUpload};
use crate::clip::PixelRect;
use crate::color::Rgba;
use crate::geometry::{Rect, Size};
use crate::glass::{DEEPEST_LEVEL, Pass, level_region, level_size, rung_level};
use crate::picture_plan::PictureStamps;
use crate::scene::{ColorGlyph, Glass, GlassRim, Glyph, Line, Quad, Scene, Shadow, glass_read_px};
use crate::test_support::{glass_at, lens_of, painted, rect};
use crate::testing::reference::{Image, ReferenceAtlases, render};

const SURFACE: Size = Size { w: 240, h: 160 };
const BLACK: Rgba = Rgba(0, 0, 0, 255);
const WHITE: Rgba = Rgba(255, 255, 255, 255);
const RED: Rgba = Rgba(230, 20, 20, 255);
const BLUE: Rgba = Rgba(20, 40, 220, 255);
const NONE: Rgba = Rgba(0, 0, 0, 0);

/// A rim that draws nothing.
const NO_RIM: GlassRim = GlassRim {
    line: [0.0; 2],
    glow: [0.0; 2],
    line_px: 0.0,
    glow_px: 0.0,
    side_power: 0.0,
    floor: 0.0,
};

/// The tone curve that gives the backdrop back.
const IDENTITY: [f32; 4] = [0.0, 1.0, 0.0, 1.0];

/// A tone that draws white whatever lies under it.
const WHITE_TONE: [f32; 4] = [1.0, 0.0, 0.0, 0.0];

/// Glass with the identity tone and no lens or light that shows its half-size backdrop as it is, and
/// nothing else: a sharp read under 2 px, and with `mix` all 1 the blur is read nowhere.
fn bare(bounds: Rect) -> Glass {
    Glass {
        bounds,
        radii: [0.0; 4],
        border_width: 0.0,
        border: NONE,
        blur_px: 8.0,
        sharp_px: 1.0,
        tone: IDENTITY,
        mix: [1.0; 2],
        lens: lens_of(0.0),
        rim: NO_RIM,
        ..glass_at(bounds)
    }
}

fn plain(bounds: Rect, fill: Rgba) -> Quad {
    Quad {
        bounds,
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: NONE,
    }
}

/// [`bare`] that shows its blur of `blur_px` alone.
fn blurred(bounds: Rect, blur_px: f32) -> Glass {
    Glass {
        blur_px,
        mix: [0.0; 2],
        ..bare(bounds)
    }
}

/// The scene `push` builds over `clear`, with the pass run.
fn glass_image(clear: Rgba, push: impl FnOnce(&mut Scene)) -> Image {
    let mut scene = Scene::default();
    push(&mut scene);
    render_glass(&scene, clear, SURFACE, &ReferenceAtlases::new())
}

/// How far the pixels `a` and `b` lie apart, in levels of the channel that differs most.
fn levels_apart(a: [u8; 4], b: [u8; 4]) -> u8 {
    (0..4).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0)
}

/// `colour` as glass with `g`'s tone shows it over a flat backdrop, in `f64`: the curve on the
/// encoded colour's Rec. 709 luma, held to 0..1. The sharp read is the blurred one, so the mix
/// leaves it.
fn toned(colour: Rgba, g: &Glass) -> [u8; 4] {
    let unit = |c: u8| f64::from(c) / 255.0;
    let seen = [colour.0, colour.1, colour.2].map(unit);
    let y = 0.2126 * seen[0] + 0.7152 * seen[1] + 0.0722 * seen[2];
    let [q0, q1, q2, s] = g.tone.map(f64::from);
    let channel = |c: usize| {
        let out = q0 + q1 * y + q2 * y * y + s * (seen[c] - y);
        (out.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    [channel(0), channel(1), channel(2), 255]
}

#[test]
fn glass_over_flat_colour_is_toned_flat() {
    let colour = Rgba(180, 90, 40, 255);
    let bar = rect(40.0, 30.0, 160.0, 80.0);
    // Dark and light Regular at the slider's middle, large, and the identity.
    for tone in [
        [0.120, 0.923, -0.560, 0.95],
        [0.539, 0.473, -0.014, 0.63],
        IDENTITY,
    ] {
        let g = Glass {
            tone,
            mix: [0.25, 0.4],
            blur_px: 24.0,
            lens: lens_of(24.0),
            radii: [40.0; 4],
            ..bare(bar)
        };
        let image = glass_image(colour, |s| s.push_glass(g));
        let want = toned(colour, &g);
        // The lens bends a flat backdrop into itself: the same colour from the edge to the middle.
        for (x, y) in [
            (40, 70),
            (41, 70),
            (52, 70),
            (120, 30),
            (120, 109),
            (120, 70),
            (199, 70),
        ] {
            let got = image.pixel(x, y);
            assert!(
                levels_apart(got, want) <= 1,
                "{tone:?} at ({x}, {y}): {got:?} for {want:?}"
            );
        }
        assert_eq!(image.pixel(39, 70), [180, 90, 40, 255], "outside it");
    }
}

/// Red left of `x`, blue from it on.
fn split_at(scene: &mut Scene, x: f32) {
    scene.push_quad(plain(rect(0.0, 0.0, x, 160.0), RED));
    scene.push_quad(plain(rect(x, 0.0, 240.0 - x, 160.0), BLUE));
}

#[test]
fn lens_mirrors_what_lies_further_in() {
    // Green beside the bar, red in its first 20 px, blue from there on. The lens is 20 px wide, so
    // it bends by up to 40 px.
    let bar = rect(80.0, 40.0, 120.0, 80.0);
    let seen = |lens_px: f32| {
        glass_image(BLACK, |s| {
            s.push_quad(plain(rect(0.0, 0.0, 80.0, 160.0), Rgba(0, 220, 0, 255)));
            s.push_quad(plain(rect(80.0, 0.0, 20.0, 160.0), RED));
            s.push_quad(plain(rect(100.0, 0.0, 140.0, 160.0), BLUE));
            s.push_glass(Glass {
                lens: lens_of(lens_px),
                ..bare(bar)
            });
        })
    };
    let (flat, bent) = (seen(0.0), seen(20.0));
    let (red, blue) = ([230, 20, 20, 255], [20, 40, 220, 255]);
    assert_eq!(flat.pixel(82, 80), red, "no lens reads what is under it");
    assert_eq!(
        bent.pixel(82, 80),
        blue,
        "2.5 px in, the rim reads 33 px in"
    );
    assert_eq!(bent.pixel(94, 80), red, "14.5 px in, it reads 17.5 px in");
    assert_eq!(bent.pixel(140, 80), blue, "past the lens");
    // Nothing beside the bar shows in it.
    let greens = (80..200).filter(|&x| bent.pixel(x, 80)[1] > 60).count();
    assert_eq!(greens, 0);
}

#[test]
fn thin_surface_has_no_seam() {
    // A bar 40 px tall with a lens of 36: held to 10, so the two rims' reads meet in the middle,
    // where neither bends. The content is a ramp of 2 levels a pixel, in rows of 2 px.
    let image = glass_image(BLACK, |s| {
        for row in 0..80u8 {
            let grey = 20 + 2 * row;
            s.push_quad(plain(
                rect(0.0, 2.0 * f32::from(row), 240.0, 2.0),
                Rgba(grey, grey, grey, 255),
            ));
        }
        s.push_glass(Glass {
            lens: lens_of(36.0),
            ..bare(rect(20.0, 60.0, 200.0, 40.0))
        });
    });
    let rows: Vec<u8> = (60..100).map(|y| image.pixel(120, y)[0]).collect();
    let steps: Vec<u8> = rows.windows(2).map(|w| w[0].abs_diff(w[1])).collect();
    assert!(steps[16..23].iter().all(|&s| s <= 2), "{rows:?}");
    assert!(steps.iter().all(|&s| s <= 4), "{rows:?}");
    // The first row shows the middle's, 20 px in, and none shows a row past it.
    assert!(rows[0].abs_diff(98) <= 3, "{rows:?}");
    assert!(rows[..20].iter().all(|&level| level <= 101), "{rows:?}");
}

#[test]
fn rim_shows_what_the_clip_hides() {
    // A clip keeps the bar's first 6 px. Its rim reads up to 24 px in, under the part the clip
    // hides, so white content there shows, and the reach that guards a secret holds it.
    let bar = rect(40.0, 30.0, 100.0, 100.0);
    let g = Glass {
        lens: lens_of(12.0),
        ..bare(bar)
    };
    let hidden = rect(54.0, 30.0, 10.0, 100.0);
    let image = glass_image(BLACK, |s| {
        s.push_quad(plain(hidden, WHITE));
        s.push_clip(rect(40.0, 0.0, 6.0, 160.0));
        let reach = s.glass_reach(&g).expect("it shows");
        assert!(reach.x + reach.w >= hidden.x + hidden.w, "{reach:?}");
        s.push_glass(g);
        s.pop_clip();
    });
    assert_eq!(
        image.pixel(42, 80),
        [255; 4],
        "2.5 px in, it reads 17.5 px in"
    );
    assert_eq!(
        image.pixel(50, 80),
        [0, 0, 0, 255],
        "the clip cuts the glass"
    );
}

/// Dark Regular's rim at the slider's middle, large: a line and a glow brightest at the top and the
/// bottom, a tenth of it on the sides.
const RIM: GlassRim = GlassRim {
    line: [55.1, 20.4],
    glow: [0.0, 12.5],
    line_px: 1.0,
    glow_px: 6.0,
    side_power: 8.0,
    floor: 0.1,
};

#[test]
fn rim_strongest_at_top_and_bottom() {
    let bar = rect(40.0, 40.0, 100.0, 100.0);
    let image = glass_image(BLACK, |s| {
        s.push_glass(Glass {
            radii: [20.0; 4],
            rim: RIM,
            ..bare(bar)
        });
    });
    let at = |x, y| image.pixel(x, y)[0];
    // The first row in at the middle of each side.
    let (top, bottom, left, right) = (at(90, 40), at(90, 139), at(40, 90), at(139, 90));
    assert_eq!(top, bottom, "top and bottom alike");
    assert_eq!(left, right, "the sides alike");
    assert!(top > 40 && left < top / 3 && left > 0, "{top} and {left}");
    // It falls inward, and the middle is the backdrop.
    let inward: Vec<u8> = (0..20).map(|step| at(90, 40 + step)).collect();
    assert!(inward.windows(2).all(|p| p[0] >= p[1]), "{inward:?}");
    assert_eq!(at(90, 90), 0, "the middle is black");
}

#[test]
fn border_draws_in_its_band() {
    let bar = rect(40.0, 40.0, 100.0, 60.0);
    let red = |image: &Image, x, y| image.pixel(x, y)[0];
    let mut g = bare(bar);
    g.border_width = 1.0;
    g.border = Rgba(255, 255, 255, 128);
    let border = glass_image(BLACK, |s| s.push_glass(g));
    assert!(
        red(&border, 90, 40) > 150,
        "over the glass, not in its place"
    );
    assert_eq!(red(&border, 90, 41), 0);
    // A band of no width adds nothing at an edge between pixels either.
    let mut half = bare(rect(40.5, 40.5, 100.0, 60.0));
    half.rim = GlassRim {
        line: [255.0; 2],
        glow: [255.0; 2],
        ..NO_RIM
    };
    half.border = WHITE;
    let image = glass_image(BLACK, |s| s.push_glass(half));
    assert_eq!(red(&image, 90, 40), 0, "half covered, and black");
}

/// The first channel of a lit pixel at `at` of a bar over black under `darken`, with `light` its
/// only light.
fn lit_level(light: fn(&mut Glass), at: (u32, u32), darken: f32) -> u8 {
    let mut g = bare(rect(40.0, 40.0, 100.0, 60.0));
    light(&mut g);
    glass_image(BLACK, |s| {
        s.set_darken(darken);
        s.push_glass(g);
    })
    .pixel(at.0, at.1)[0]
}

/// Holds a light to the scene's darken: less of it at a half, none of it at the whole.
fn dims_with_the_scene(light: fn(&mut Glass), at: (u32, u32)) {
    let [full, half, none] = [0.0, 0.5, 1.0].map(|darken| lit_level(light, at, darken));
    assert!(full > 100 && half < full - 25, "{full} and {half}");
    assert_eq!(none, 0, "nothing of a surface darkened whole is lit");
}

#[test]
fn darken_dims_the_tone_lift() {
    let lift = |g: &mut Glass| g.tone = [0.5, 0.0, 0.0, 0.0];
    dims_with_the_scene(lift, (90, 70));
}

#[test]
fn darken_dims_the_rim() {
    let rim = |g: &mut Glass| {
        g.rim = GlassRim {
            line: [200.0, 0.0],
            ..RIM
        }
    };
    dims_with_the_scene(rim, (90, 40));
}

#[test]
fn border_draws_over_the_rim() {
    // An opaque black border and the rim over the same band: the border is on top.
    let both = |g: &mut Glass| {
        g.border_width = 2.0;
        g.border = BLACK;
        g.rim = RIM;
    };
    assert_eq!(lit_level(both, (90, 41), 0.0), 0);
    assert!(
        lit_level(|g| g.rim = RIM, (90, 41), 0.0) > 0,
        "the rim is there"
    );
}

#[test]
fn glass_draws_inside_its_clip() {
    let white = Glass {
        tone: WHITE_TONE,
        ..bare(rect(40.0, 40.0, 100.0, 60.0))
    };
    let image = glass_image(BLACK, |s| {
        s.push_clip(rect(60.0, 50.0, 30.0, 20.0));
        s.push_glass(white);
        s.pop_clip();
    });
    let drawn: Vec<(u32, u32)> = (0..160)
        .flat_map(|y| (0..240).map(move |x| (x, y)))
        .filter(|&(x, y)| image.pixel(x, y)[0] != 0)
        .collect();
    assert_eq!(drawn.len(), 30 * 20);
    assert_eq!((drawn[0], drawn[599]), ((60, 50), (89, 69)));
}

#[test]
fn each_corner_takes_its_own_radius() {
    // Along each corner's diagonal the first covered pixel lies 1 - 1/sqrt(2) radii in.
    let radii = [0.0, 10.0, 20.0, 30.0];
    let image = glass_image(BLACK, |s| {
        s.push_glass(Glass {
            radii,
            tone: WHITE_TONE,
            ..bare(rect(40.0, 40.0, 100.0, 80.0))
        });
    });
    let corners = [
        (40, 1, 40, 1),
        (139, -1, 40, 1),
        (139, -1, 119, -1),
        (40, 1, 119, -1),
    ];
    for (radius, (x, dx, y, dy)) in radii.into_iter().zip(corners) {
        let first = (0..40)
            .find(|k| image.pixel((x + k * dx) as u32, (y + k * dy) as u32)[0] > 128)
            .expect("the glass");
        let want = radius * (1.0 - 0.5f32.sqrt());
        assert!(
            (first as f32 - want).abs() <= 1.0,
            "{radius}: {first} for {want}"
        );
    }
}

#[test]
fn a_shadow_under_glass_keeps_its_place() {
    // A card's shadow, which the card partly covers so it stays in the backdrop, seen through bare
    // glass and without it.
    let page = |glass: bool| {
        glass_image(WHITE, |s| {
            s.push_shadow(Shadow {
                bounds: rect(80.0, 60.0, 60.0, 40.0),
                radius: 6.0,
                blur: 6.0,
                color: BLACK,
            });
            s.push_quad(plain(rect(80.0, 60.0, 20.0, 40.0), RED));
            if glass {
                s.push_glass(bare(rect(60.0, 40.0, 110.0, 90.0)));
            }
        })
    };
    let (through, beside) = (page(true), page(false));
    for (x, y) in [
        (64, 80),
        (110, 80),
        (130, 70),
        (146, 80),
        (120, 50),
        (120, 108),
    ] {
        let (a, b) = (through.pixel(x, y), beside.pixel(x, y));
        assert!(levels_apart(a, b) <= 8, "({x}, {y}): {a:?} for {b:?}");
    }
    assert!(levels_apart(beside.pixel(110, 80), beside.pixel(146, 80)) > 60);
}

#[test]
fn fallback_only_draws_fallback_quad() {
    let page = |fallback_only: bool| {
        let mut scene = Scene::default();
        split_at(&mut scene, 100.0);
        scene.push_glass(Glass {
            fallback_only,
            ..glass_at(rect(40.0, 40.0, 120.0, 60.0))
        });
        scene
    };
    let atlases = ReferenceAtlases::new();
    let scene = page(true);
    let fallback = render(&scene, WHITE, SURFACE, &atlases).image;
    assert_eq!(render_glass(&scene, WHITE, SURFACE, &atlases), fallback);
    let scene = page(false);
    let glass = render_glass(&scene, WHITE, SURFACE, &atlases);
    assert_ne!(glass, fallback, "the pass runs for a surface that is glass");
    assert_eq!(render(&scene, WHITE, SURFACE, &atlases).image, fallback);
    // A frame with no glass is the plain one.
    let mut plain_page = Scene::default();
    split_at(&mut plain_page, 100.0);
    assert_eq!(
        render_glass(&plain_page, WHITE, SURFACE, &atlases),
        render(&plain_page, WHITE, SURFACE, &atlases).image
    );
}

#[test]
fn glass_shows_earlier_glass_as_its_fallback() {
    // The second surface lies over the first, which is bare glass over black with a red fallback.
    let image = glass_image(BLACK, |s| {
        s.push_glass(Glass {
            fallback: RED,
            ..bare(rect(20.0, 20.0, 120.0, 120.0))
        });
        s.push_glass(bare(rect(60.0, 60.0, 40.0, 40.0)));
    });
    assert_eq!(image.pixel(30, 30), [0, 0, 0, 255], "the first is glass");
    assert_eq!(
        image.pixel(80, 80),
        [230, 20, 20, 255],
        "and red under glass"
    );
}

/// Two glass surfaces whose left edges are at `at`, in that order, in one layer's target, over a
/// surface of `left` and `right` halves. Their places are neighbours with no texel between: the
/// first is a whole number of the deepest level's texels wide.
fn two_places(at: [f32; 2], lens_px: f32, [left, right]: [Rgba; 2]) -> Image {
    let surface = Size { w: 900, h: 260 };
    let mut scene = Scene::default();
    scene.push_quad(plain(rect(0.0, 0.0, 450.0, 260.0), left));
    scene.push_quad(plain(rect(450.0, 0.0, 450.0, 260.0), right));
    for x in at {
        scene.push_glass(Glass {
            lens: lens_of(lens_px),
            ..blurred(rect(x, 80.0, 68.0, 60.0), 24.0)
        });
    }
    let plan = {
        use crate::draw_plan::glass::{BackdropKeys, GlassPlan};
        let mut plan = GlassPlan::new();
        let facts = crate::damage::FrameFacts {
            surface,
            clear: BLACK,
            atlas_uploaded: false,
        };
        plan.make(
            (&scene, &PictureStamps::ALL),
            facts,
            &mut BackdropKeys::new(),
        );
        plan
    };
    assert_eq!(plan.layers().len(), 1, "one target");
    let [a, b] = [plan.surfaces()[0], plan.surfaces()[1]];
    assert_eq!(
        a.region.w, a.alloc.w,
        "the first place ends where the second starts"
    );
    assert_eq!((b.region.x, b.region.y), (a.region.w, 0));
    render_glass(&scene, BLACK, surface, &ReferenceAtlases::new())
}

#[test]
fn glass_never_samples_outside_subrect() {
    // Each surface keeps its own colour whatever its neighbour's place holds.
    let keeps = |image: &Image, reds: [u32; 3], blues: [u32; 3]| {
        for (columns, want) in [(reds, RED), (blues, BLUE)] {
            for x in columns {
                let got = image.pixel(x, 110);
                assert_eq!(got, [want.0, want.1, want.2, 255], "at {x}");
            }
        }
    };
    // The first at the left edge: what lies under each goes on past its place, over the other's, so
    // only the shrink's region keeps each in its own.
    let image = two_places([0.0, 750.0], 1.0, [RED, BLUE]);
    keeps(&image, [0, 2, 54], [751, 760, 804]);
    // The first at the right edge: its place is cut where the surface ends, and its last pixel
    // reads half of the texel past it, so only the clamp keeps that read out of the other's place.
    let image = two_places([832.0, 0.0], 0.0, [RED, BLUE]);
    keeps(&image, [0, 2, 54], [845, 897, 899]);
}

#[test]
fn a_packed_place_blurs_as_alone() {
    // One region of a larger level, blurred in place with its neighbours full of another colour,
    // against the same texels blurred as an image of their own.
    let place = PixelRect {
        x: 64,
        y: 64,
        w: 61,
        h: 43,
    };
    let texel = |x: u32, y: u32| [(x * 4) as u8, (y * 5) as u8, ((x * y) % 251) as u8, 255];
    let alone = painted(Size { w: 61, h: 43 }, texel);
    let half = Size { w: 160, h: 128 };
    let packed = painted(half, |x, y| {
        if place.columns().contains(&x) && place.rows().contains(&y) {
            texel(x - place.x, y - place.y)
        } else {
            [255, 0, 255, 255]
        }
    });
    let magenta = |size: Size| Texels::of_image(&Image::filled(size, [255, 0, 255, 255]));
    let pass = |pass: Pass, from: &Texels, (source, to): (u8, u8)| {
        let mut out = magenta(level_size(half, to));
        let regions = (level_region(place, source), level_region(place, to));
        run_pass(pass, (from, &mut out), regions, Rounding::EachLevel);
        out
    };
    let mut level = Texels::of_image(&packed);
    for rung in 1..=DEEPEST_LEVEL {
        level = pass(Pass::Down, &level, (rung - 1, rung));
        let to = rung_level(rung);
        let (written, want) = (
            pass(Pass::Up, &level, (rung, to)).to_image(),
            blur(&alone, rung),
        );
        let corner = level_region(place, to);
        for y in 0..want.height {
            for x in 0..want.width {
                assert_eq!(
                    written.pixel(corner.x + x, corner.y + y),
                    want.pixel(x, y),
                    "rung {rung} at ({x}, {y})"
                );
            }
        }
        let beside = written.pixel(corner.x - 1, corner.y);
        assert_eq!(beside, [255, 0, 255, 255], "rung {rung}: not written");
    }
}

#[test]
fn nothing_past_the_reach_shows() {
    // White content right of an edge that comes nearer to the glass over black. Past the reach it is on
    // the page of no surface whose reach ends there, but the page holds one pixel more where the reach
    // ends on an odd one, and an instance that meets the reach is drawn whole. So what the glass shows
    // is held by the shrink's and the blur's clamps: at every place, odd and even, and every blur, white
    // from the reach on shows on no pixel, and white well inside the reach does.
    let surface = Size { w: 700, h: 120 };
    let reads = [
        (bare(rect(0.0, 0.0, 1.0, 1.0)), 0.0),
        (blurred(rect(0.0, 0.0, 1.0, 1.0), 6.0), 7.0),
        (blurred(rect(0.0, 0.0, 1.0, 1.0), 24.0), 12.0),
        (blurred(rect(0.0, 0.0, 1.0, 1.0), 85.0), 0.0),
    ];
    for (g, lens_px) in reads {
        for left in [20.0, 21.0] {
            let g = Glass {
                bounds: rect(left, 30.0, 60.0, 60.0),
                lens: lens_of(lens_px),
                ..g
            };
            let reach = glass_read_px(&g);
            let end = left + 60.0;
            let shows = |x: f32| {
                let mut scene = Scene::default();
                // Black over the whole surface but for the white from `x` on, as one instance that
                // meets the reach.
                scene.push_quad(Quad {
                    border_width: surface.w as f32 - x,
                    border: WHITE,
                    ..plain(
                        rect(
                            x - 2_000.0,
                            -3_000.0,
                            2_000.0 + surface.w as f32 - x,
                            6_000.0,
                        ),
                        BLACK,
                    )
                });
                scene.push_glass(g);
                let image = render_glass(&scene, BLACK, surface, &ReferenceAtlases::new());
                (20..81).any(|x| (30..90).any(|y| image.pixel(x, y) != [0, 0, 0, 255]))
            };
            let what = format!("blur {}, lens {lens_px}, from {left}", g.blur_px);
            assert!(!shows(end + reach), "{what}: past {reach}");
            assert!(shows(end - 4.0 + reach / 3.0), "{what}: well inside it");
        }
    }
}

#[test]
fn odd_surface_shows_no_clear_colour() {
    // A white page over a surface of an odd size, cleared to black: the last column and row of a
    // bar at the corner are the page's.
    let surface = Size { w: 401, h: 301 };
    for blur_px in [0.0, 24.0] {
        let mut scene = Scene::default();
        scene.push_quad(plain(rect(0.0, 0.0, 401.0, 301.0), WHITE));
        scene.push_glass(if blur_px > 0.0 {
            blurred(rect(201.0, 201.0, 200.0, 100.0), blur_px)
        } else {
            bare(rect(201.0, 201.0, 200.0, 100.0))
        });
        let image = render_glass(&scene, BLACK, surface, &ReferenceAtlases::new());
        for (x, y) in [(400, 250), (300, 300), (400, 300), (399, 299)] {
            assert_eq!(image.pixel(x, y), [255; 4], "blur {blur_px} at ({x}, {y})");
        }
    }
}

#[test]
fn glass_at_the_edge_reads_the_page_alone() {
    // A bar across the end of the surface, over a white page: its place ends where the surface does, so
    // at no whole texel of the smaller levels. Between two rungs the read stays on the last texel of
    // both; past the finer one's lies what no pass wrote, or another surface's.
    for (i, blur_px) in [3.0, 8.0, 16.0, 24.0, 32.0, 60.0, 100.0]
        .into_iter()
        .enumerate()
    {
        for cut in 0..8 {
            let surface = Size {
                w: 300 + cut,
                h: 200 + (3 * cut + i as u32) % 16,
            };
            let (w, h) = (surface.w as f32, surface.h as f32);
            let mut scene = Scene::default();
            scene.push_quad(plain(rect(0.0, 0.0, w, h), WHITE));
            scene.push_glass(blurred(rect(0.0, h - 60.0, w, 60.0), blur_px));
            let image = render_glass(&scene, BLACK, surface, &ReferenceAtlases::new());
            for y in [surface.h - 60, surface.h - 1] {
                for x in [0, surface.w / 2, surface.w - 2, surface.w - 1] {
                    let what = format!("blur {blur_px} at ({x}, {y}) of {surface:?}");
                    assert_eq!(image.pixel(x, y), [255; 4], "{what}");
                }
            }
        }
    }
}

#[test]
fn a_tiny_window_shows_no_dark_edge() {
    // A white page in a window about half a texel of the smallest level wide, where a read held inside that
    // level lies past the one texel of the finer one: what no pass wrote is black there. Up to the limit
    // the surface draws its fallback, white here; past it the glass shows white alone.
    for (blur_px, last) in [(8.0, 2), (16.0, 4), (30.0, 8), (60.0, 16), (120.0, 32)] {
        for w in last - 1..=last + 1 {
            let surface = Size { w, h: 200 };
            let whole = rect(0.0, 0.0, w as f32, 200.0);
            let mut scene = Scene::default();
            scene.push_quad(plain(whole, WHITE));
            scene.push_glass(Glass {
                fallback: WHITE,
                ..blurred(whole, blur_px)
            });
            let image = render_glass(&scene, BLACK, surface, &ReferenceAtlases::new());
            let white = Image::filled(surface, [255; 4]);
            let least = image.pixels.iter().min();
            assert!(image == white, "blur {blur_px} on {w} px: {least:?}");
        }
    }
}

#[test]
fn shapes_that_meet_leave_no_seam() {
    // Two red halves over a white page, meeting on an even and on an odd pixel.
    for edge in [100.0, 101.0] {
        let image = glass_image(BLACK, |s| {
            s.push_quad(plain(rect(0.0, 0.0, 240.0, 160.0), WHITE));
            s.push_quad(plain(rect(0.0, 0.0, edge, 160.0), RED));
            s.push_quad(plain(rect(edge, 0.0, 240.0 - edge, 160.0), RED));
            s.push_glass(bare(rect(60.0, 40.0, 100.0, 80.0)));
        });
        let seam = (60..160).find(|&x| image.pixel(x, 80) != [230, 20, 20, 255]);
        assert_eq!(seam, None, "meeting at {edge}");
    }
}

/// A list scrolled up by `by` px: rows 7 px tall that meet, two of each colour in turn, over a
/// white page, with a divider 1 px tall under every other one, a quad and a line in turn.
fn scrolled_list(s: &mut Scene, by: i16) {
    s.push_quad(plain(rect(0.0, 0.0, 240.0, 160.0), WHITE));
    for row in 0..30i16 {
        let y = f32::from(row * 7 - by);
        let fill = if row / 2 % 2 == 0 { RED } else { BLUE };
        s.push_quad(plain(rect(0.0, y, 240.0, 7.0), fill));
    }
    for row in (0..30i16).step_by(2) {
        let y = f32::from(row * 7 - by);
        let ink = Rgba(250, 240, 90, 255);
        if row % 4 == 0 {
            s.push_quad(plain(rect(0.0, y, 240.0, 1.0), ink));
        } else {
            s.push_line(Line {
                from: [0.0, y + 0.5],
                to: [240.0, y + 0.5],
                width: 1.0,
                color: ink,
            });
        }
    }
}

#[test]
fn one_pixel_scroll_changes_glass_no_more() {
    // Bare glass over the list: no pixel of it changes by more than the list itself changes within
    // two pixels of it.
    let drawn = |by: i16, glass: bool| {
        glass_image(BLACK, |s| {
            scrolled_list(s, by);
            if glass {
                s.push_glass(bare(rect(40.0, 20.0, 80.0, 120.0)));
            }
        })
    };
    for by in 0..4 {
        let (glass, next) = (drawn(by, true), drawn(by + 1, true));
        let (list, scrolled) = (drawn(by, false), drawn(by + 1, false));
        for y in 22..138 {
            let moved = levels_apart(glass.pixel(80, y), next.pixel(80, y));
            let near = (y - 2..=y + 2)
                .map(|y| levels_apart(list.pixel(80, y), scrolled.pixel(80, y)))
                .max();
            assert!(Some(moved) <= near, "{by} at {y}: {moved} for {near:?}");
        }
    }
}

#[test]
fn a_divider_keeps_its_weight() {
    // A white line or quad 1 px thick over black, on each row in turn: a half-size pixel holds it as
    // the mean of its two rows, half of white as the bytes go, and the glass reads that over two rows
    // wherever the line lies: its whole weight, not twice it or none by the row.
    let whole = 1.0;
    for (is_line, across) in [(false, false), (true, false), (false, true), (true, true)] {
        for at in 60..64u8 {
            let at = f32::from(at);
            let image = glass_image(BLACK, |s| {
                let (from, to) = ([at + 0.5, 0.0], [at + 0.5, 160.0]);
                let turned = |[x, y]: [f32; 2]| if across { [y, x] } else { [x, y] };
                if is_line {
                    s.push_line(Line {
                        from: turned(from),
                        to: turned(to),
                        width: 1.0,
                        color: WHITE,
                    });
                } else if across {
                    s.push_quad(plain(rect(0.0, at, 240.0, 1.0), WHITE));
                } else {
                    s.push_quad(plain(rect(at, 0.0, 1.0, 160.0), WHITE));
                }
                s.push_glass(bare(rect(40.0, 40.0, 60.0, 60.0)));
            });
            let lights = (40..100).map(|i| {
                let [x, y] = if across { [70, i] } else { [i, 70] };
                (i as f32 + 0.5, f32::from(image.pixel(x, y)[0]) / 255.0)
            });
            let light: f32 = lights.clone().map(|(_, l)| l).sum();
            assert!(
                (light - whole).abs() < 0.03,
                "line {is_line}, across {across}, at {at}: {light}"
            );
            // In the one half-size pixel that holds it, whose centre is half a pixel from its own.
            let middle = lights.clone().map(|(i, l)| i * l).sum::<f32>() / light;
            let most = lights.map(|(_, l)| l).fold(0.0, f32::max);
            assert!(
                (at + 0.5 - middle).abs() < 0.52 && most > 0.3,
                "line {is_line}, across {across}, at {at}: middle {middle}, most {most}"
            );
        }
    }
}

/// Pushes one primitive whose left edge is at the given x.
type PushAt = fn(&mut Scene, f32);

/// An atlas of one 8 x 8 glyph whose texels are `coverage(x, y)`, with an empty texel around it.
fn glyph_atlas(coverage: impl Fn(u32, u32) -> u8) -> ReferenceAtlases {
    let texels = (0..64).map(|i| coverage(i % 8, i / 8)).collect();
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&[
        TextureUpload::Resize(16),
        TextureUpload::region(Atlas::Grey, 1, 1, 8, 8, texels),
    ]);
    atlases
}

#[test]
fn a_glyph_under_glass_is_its_mean() {
    // Columns of full and no coverage in turn: each half-size texel covers one of each, so holds
    // half; a nearest read would pick one of the two and draw the glyph full or empty.
    let atlases = glyph_atlas(|x, _| if x % 2 == 0 { 255 } else { 0 });
    for x in [20.0, 21.0] {
        let mut scene = Scene::default();
        scene.push_glyph(Glyph {
            bounds: rect(x, 20.0, 8.0, 8.0),
            uv: rect(1.0, 1.0, 8.0, 8.0),
            color: WHITE,
        });
        scene.push_glass(bare(rect(10.0, 10.0, 40.0, 40.0)));
        let image = render_glass(&scene, BLACK, Size { w: 60, h: 60 }, &atlases);
        // Half of white as the bytes go; the mean of the light would be 188.
        assert_eq!(image.pixel(24, 24)[0], 128, "at {x}");
    }
}

#[test]
fn a_glyph_keeps_its_edge_columns() {
    // A glyph of full coverage, 8 px wide, over black. On an even column four half-size pixels hold
    // it. On an odd one three are white and one on each side is half white, so neither its first nor
    // its last column is lost: 8 px of white either way.
    let atlases = glyph_atlas(|_, _| 255);
    for x in [20.0, 21.0] {
        let mut scene = Scene::default();
        scene.push_glyph(Glyph {
            bounds: rect(x, x, 8.0, 8.0),
            uv: rect(1.0, 1.0, 8.0, 8.0),
            color: WHITE,
        });
        scene.push_glass(bare(rect(10.0, 10.0, 40.0, 40.0)));
        let image = render_glass(&scene, BLACK, Size { w: 60, h: 60 }, &atlases);
        let light = |at: fn(u32) -> (u32, u32)| -> f32 {
            let level = |i| {
                let (x, y) = at(i);
                f32::from(image.pixel(x, y)[0]) / 255.0
            };
            (10..50).map(level).sum()
        };
        for sum in [light(|i| (i, 25)), light(|i| (25, i))] {
            assert!((sum - 8.0).abs() < 0.1, "at {x}: {sum}");
        }
    }
}

#[test]
fn a_colour_glyph_under_glass_is_its_mean() {
    // As the grey glyph: columns of white and of nothing in turn.
    let texels = (0..64u32).flat_map(|i| [if i % 2 == 0 { 255 } else { 0 }; 4]);
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&[
        TextureUpload::ColorResize(16),
        TextureUpload::region(Atlas::Color, 1, 1, 8, 8, texels.collect()),
    ]);
    for x in [20.0, 21.0] {
        let mut scene = Scene::default();
        scene.push_color_glyph(ColorGlyph {
            bounds: rect(x, 20.0, 8.0, 8.0),
            uv: rect(1.0, 1.0, 8.0, 8.0),
            opacity: 255,
        });
        scene.push_glass(bare(rect(10.0, 10.0, 40.0, 40.0)));
        let image = render_glass(&scene, BLACK, Size { w: 60, h: 60 }, &atlases);
        let want = 128;
        assert_eq!(image.pixel(24, 24)[0], want, "at {x}");
        assert_eq!(
            image.pixel(25, 25)[0],
            want,
            "at {x}: the same in each pixel"
        );
    }
}

#[test]
fn half_size_draws_keep_their_footprint() {
    // Each kind drawn near the bar at no blur and no lens: what is farther from a pixel of it than
    // the half-size texel's footprint and the composite's read shows on none.
    let surface = Size { w: 120, h: 80 };
    let bar = rect(10.0, 10.0, 40.0, 60.0);
    let atlases = glyph_atlas(|_, _| 255);
    let reach = glass_read_px(&bare(bar));
    let pushes: [(&str, PushAt); 3] = [
        ("line cap", |s, x| {
            s.push_line(Line {
                from: [x + 3.5, 40.0],
                to: [x + 30.0, 40.0],
                width: 6.0,
                color: WHITE,
            });
        }),
        ("scaled glyph", |s, x| {
            s.push_glyph(Glyph {
                bounds: rect(x, 30.0, 21.0, 21.0),
                uv: rect(1.0, 1.0, 8.0, 8.0),
                color: WHITE,
            });
        }),
        ("quad between pixels", |s, x| {
            s.push_quad(plain(rect(x + 0.5, 20.0, 30.0, 40.0), WHITE));
        }),
    ];
    for (name, push) in pushes {
        let shows = |x: f32| {
            let mut scene = Scene::default();
            push(&mut scene, x);
            scene.push_glass(bare(bar));
            let image = render_glass(&scene, BLACK, surface, &atlases);
            (10..50).any(|x| (10..70).any(|y| image.pixel(x, y) != [0, 0, 0, 255]))
        };
        for past in 0..4 {
            let x = 50.0 + reach + past as f32;
            assert!(!shows(x), "{name} at {x}, past {reach}");
        }
        assert!(shows(44.0), "{name} under the bar shows");
    }
}

#[test]
fn half_opaque_glass_is_half_of_each() {
    // A glass with every part of it over sharp stripes: at half its opacity each pixel is half the
    // whole glass and half the stripes, in linear light, the edge and its fringe included.
    let stripes = |s: &mut Scene| {
        for i in 0..30 {
            s.push_quad(plain(rect(i as f32 * 8.0, 0.0, 4.0, 160.0), BLUE));
        }
    };
    let at = |opacity: f32| {
        glass_image(WHITE, |s| {
            stripes(s);
            s.push_glass(Glass {
                opacity,
                ..glass_at(rect(40.5, 40.0, 120.0, 60.0))
            });
        })
    };
    let (none, half, whole) = (glass_image(WHITE, stripes), at(0.5), at(1.0));
    let tables = crate::testing::reference::blend::srgb();
    let mut changed = 0;
    for i in 0..SURFACE.w * SURFACE.h {
        let (x, y) = (i % SURFACE.w, i / SURFACE.w);
        let (a, b) = (none.pixel(x, y), whole.pixel(x, y));
        changed += usize::from(a != b);
        let mean = [0, 1, 2, 3].map(|c| match c {
            3 => 255,
            _ => tables.encode((tables.decode(a[c]) + tables.decode(b[c])) / 2.0),
        });
        let apart = levels_apart(half.pixel(x, y), mean);
        assert!(apart <= 1, "({x}, {y}): {apart}");
    }
    assert!(changed > 5_000, "{changed}");
}

#[test]
fn glass_thinner_than_its_bend_reads_itself() {
    // A bar 20 px high, 10 dp at 2x, whose lens asks for a curve of 13.5 px and a band of 27: the
    // band is held to half the side, 10, and the guard holds each read on its own half. It shows
    // the red past neither edge, and each row shows the row the held lens says, so no edge row is
    // smeared over others.
    let bar = rect(20.0, 60.0, 200.0, 20.0);
    let image = glass_image(RED, |s| {
        for row in 0..10u8 {
            let grey = 40 + 16 * row;
            let y = 60.0 + 2.0 * f32::from(row);
            s.push_quad(plain(rect(0.0, y, 240.0, 2.0), Rgba(grey, grey, grey, 255)));
        }
        s.push_glass(Glass {
            lens: lens_of(13.5),
            ..bare(bar)
        });
    });
    for row in 0..20u8 {
        let [r, g, b, _] = image.pixel(120, 60 + u32::from(row));
        assert_eq!((r, g), (g, b), "row {row}: no red");
        let depth = f32::from(row.min(19 - row)) + 0.5;
        let left = (1.0 - depth / 13.5).max(0.0);
        let read = depth + (10.0 * left * left).min((10.0 - depth).max(0.0));
        let from_top = if row < 10 { read } else { 20.0 - read };
        // The ramp at that place: 8 levels a pixel, its first row's middle 1 px down.
        let level = 40.0 + 8.0 * (from_top - 1.0);
        assert!(
            (f32::from(g) - level).abs() <= 12.0,
            "row {row}: {g} for {level}"
        );
    }
}
