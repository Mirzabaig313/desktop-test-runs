//! The whole glass pass on the CPU: what a surface shows over known backdrops, what it may read,
//! and what its values draw at the edge.

use super::super::pass::render_glass;
use super::super::{Rounding, Texels, blur, run_pass};
use crate::backend::{Atlas, TextureUpload};
use crate::clip::PixelRect;
use crate::color::Rgba;
use crate::geometry::{Rect, Size};
use crate::glass::{Pass, level_plan, level_region, level_size, reach_px};
use crate::scene::{
    ColorGlyph, Glass, GlassBand, GlassLift, GlassStop, Glyph, Line, Quad, Scene, Shadow,
    glass_plan,
};
use crate::test_support::{glass_at, painted, rect};
use crate::testing::reference::{Image, ReferenceAtlases, render};

const SURFACE: Size = Size { w: 240, h: 160 };
const BLACK: Rgba = Rgba(0, 0, 0, 255);
const WHITE: Rgba = Rgba(255, 255, 255, 255);
const RED: Rgba = Rgba(230, 20, 20, 255);
const BLUE: Rgba = Rgba(20, 40, 220, 255);
const NONE: Rgba = Rgba(0, 0, 0, 0);

/// Glass with no tint, filter, lens or light: the blurred backdrop and nothing else.
fn bare(bounds: Rect) -> Glass {
    let no_band = GlassBand {
        width_px: 0.0,
        alpha: 0.0,
    };
    Glass {
        bounds,
        radii: [0.0; 4],
        tint: NONE,
        border_width: 0.0,
        border: NONE,
        blur_px: 0.0,
        lens_px: 0.0,
        saturation: 1.0,
        lift: GlassLift {
            contrast: 1.0,
            brightness: 1.0,
        },
        highlight_width_px: 0.0,
        specular: no_band,
        glow: no_band,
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

/// `colour` as glass with `g`'s filters and tint shows it, by the CSS formulas in `f64`: saturate,
/// contrast and brightness on the encoded value, each held to 0..1, then the tint over it in linear
/// light.
fn tinted(colour: Rgba, g: &Glass) -> [u8; 4] {
    let decode = |c: f64| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let encode = |c: f64| {
        if c <= 0.0031308 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        }
    };
    let unit = |c: u8| f64::from(c) / 255.0;
    let seen = [colour.0, colour.1, colour.2].map(unit);
    let grey = 0.213 * seen[0] + 0.715 * seen[1] + 0.072 * seen[2];
    let tint = [g.tint.0, g.tint.1, g.tint.2].map(unit);
    let alpha = unit(g.tint.3);
    let channel = |c: usize| {
        let s = f64::from(g.saturation);
        let saturated = (grey * (1.0 - s) + seen[c] * s).clamp(0.0, 1.0);
        let contrasted = ((saturated - 0.5) * f64::from(g.lift.contrast) + 0.5).clamp(0.0, 1.0);
        let lifted = (contrasted * f64::from(g.lift.brightness)).clamp(0.0, 1.0);
        let mixed = decode(tint[c]) * alpha + decode(lifted) * (1.0 - alpha);
        (encode(mixed) * 255.0).round() as u8
    };
    [channel(0), channel(1), channel(2), 255]
}

#[test]
fn glass_over_flat_colour_is_tinted_flat() {
    let colour = Rgba(180, 90, 40, 255);
    let bar = rect(40.0, 30.0, 160.0, 80.0);
    for (tint, saturation, contrast, brightness) in [
        (Rgba(255, 255, 255, 61), 1.6, 1.0, 1.06),
        (Rgba(40, 40, 44, 41), 1.8, 0.86, 1.1),
        (NONE, 1.0, 1.0, 1.0),
    ] {
        let g = Glass {
            tint,
            saturation,
            lift: GlassLift {
                contrast,
                brightness,
            },
            blur_px: 24.0,
            lens_px: 24.0,
            radii: [40.0; 4],
            ..bare(bar)
        };
        let image = glass_image(colour, |s| s.push_glass(g));
        let want = tinted(colour, &g);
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
                "({x}, {y}): {got:?} for {want:?}"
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
                lens_px,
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
            lens_px: 36.0,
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
        lens_px: 12.0,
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

#[test]
fn highlight_strongest_at_top_left() {
    let bar = rect(40.0, 40.0, 100.0, 100.0);
    let image = glass_image(BLACK, |s| {
        s.push_glass(Glass {
            radii: [20.0; 4],
            highlight: glass_at(bar).highlight,
            highlight_width_px: 2.0,
            ..bare(bar)
        });
    });
    let at = |x, y| image.pixel(x, y)[0];
    // On the edge, along the axis from the top left corner to the bottom right one. The rounded
    // corners start the arc about 6 px in.
    let (top_left, top, right_corner) = (at(46, 46), at(80, 40), at(133, 46));
    assert!(
        top_left > top && top > right_corner,
        "{top_left} {top} {right_corner}"
    );
    assert!(top_left > 200, "{top_left}");
    assert_eq!(right_corner, 0, "nothing between 45% and 78% of the axis");
    let bottom_right = at(133, 133);
    assert!(
        bottom_right > 60 && bottom_right < top_left,
        "{bottom_right}"
    );
    assert_eq!(at(90, 90), 0, "none inside its width");
    // Its width: two pixels in from the top edge, not a third.
    assert!(at(70, 41) > 0);
    assert_eq!(at(70, 42), 0);
}

#[test]
fn light_and_border_draw_in_their_bands() {
    let bar = rect(40.0, 40.0, 100.0, 60.0);
    let seen = |change: fn(&mut Glass)| {
        let mut g = bare(bar);
        change(&mut g);
        glass_image(BLACK, |s| s.push_glass(g))
    };
    let specular = seen(|g| {
        g.specular = GlassBand {
            width_px: 3.0,
            alpha: 0.95,
        }
    });
    let red = |image: &Image, x, y| image.pixel(x, y)[0];
    assert!(
        red(&specular, 90, 40) > 150 && red(&specular, 40, 70) > 150,
        "top and left"
    );
    assert_eq!(
        (red(&specular, 90, 99), red(&specular, 139, 70)),
        (0, 0),
        "bottom and right"
    );
    assert_eq!(red(&specular, 90, 43), 0, "3 px wide");
    let glow = seen(|g| {
        g.glow = GlassBand {
            width_px: 10.0,
            alpha: 0.45,
        }
    });
    let inward: Vec<u8> = (0..12).map(|step| red(&glow, 90, 40 + step)).collect();
    assert!(
        inward.windows(2).all(|pair| pair[0] >= pair[1]),
        "{inward:?}"
    );
    assert!(inward[0] > 100 && inward[10] == 0, "{inward:?}");
    let border = seen(|g| {
        g.border_width = 1.0;
        g.border = Rgba(255, 255, 255, 128);
    });
    assert!(
        red(&border, 90, 40) > 150,
        "over the glass, not in its place"
    );
    assert_eq!(red(&border, 90, 41), 0);
    // A band of no width adds nothing at an edge between pixels either.
    let mut half = bare(rect(40.5, 40.5, 100.0, 60.0));
    half.specular.alpha = 1.0;
    half.highlight = [GlassStop {
        position: 0.0,
        alpha: 1.0,
    }; 5];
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
fn darken_dims_the_glow() {
    let glow = |g: &mut Glass| {
        g.glow = GlassBand {
            width_px: 10.0,
            alpha: 0.45,
        }
    };
    dims_with_the_scene(glow, (90, 41));
}

#[test]
fn darken_dims_the_specular_line() {
    let specular = |g: &mut Glass| {
        g.specular = GlassBand {
            width_px: 3.0,
            alpha: 0.95,
        }
    };
    dims_with_the_scene(specular, (90, 41));
}

#[test]
fn border_draws_before_the_rim() {
    // A black border and a white rim over the same band: the rim is on top.
    let both = |g: &mut Glass| {
        g.border_width = 2.0;
        g.border = BLACK;
        g.highlight_width_px = 2.0;
        g.highlight = [GlassStop {
            position: 0.0,
            alpha: 1.0,
        }; 5];
    };
    assert_eq!(lit_level(both, (90, 41), 0.0), 255);
}

#[test]
fn glass_draws_inside_its_clip() {
    let white = Glass {
        tint: WHITE,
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
            tint: WHITE,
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
fn darken_dims_the_light() {
    let bar = rect(40.0, 40.0, 100.0, 60.0);
    let seen = |darken: f32| {
        glass_image(BLACK, |s| {
            s.set_darken(darken);
            s.push_glass(Glass {
                highlight: glass_at(bar).highlight,
                highlight_width_px: 2.0,
                ..bare(bar)
            });
        })
        .pixel(42, 40)[0]
    };
    let (light, dark) = (seen(0.0), seen(0.5));
    assert!(light > 200 && dark < light - 40, "{light} and {dark}");
    assert_eq!(seen(1.0), 0, "nothing of a surface darkened whole is lit");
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
            blur_px: 24.0,
            lens_px,
            ..bare(rect(x, 80.0, 27.0, 60.0))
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
        plan.make(&scene, facts, &mut BackdropKeys::new());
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
    // only the scissor keeps each draw in its own.
    let image = two_places([0.0, 750.0], 1.0, [RED, BLUE]);
    keeps(&image, [0, 2, 24], [751, 760, 774]);
    // The first at the right edge: its place is cut where the surface ends, and its last pixel
    // reads half of the texel past it, so only the clamp keeps that read out of the other's place.
    let image = two_places([873.0, 0.0], 0.0, [RED, BLUE]);
    keeps(&image, [0, 2, 24], [874, 897, 899]);
}

#[test]
fn a_packed_place_blurs_as_alone() {
    // One region of a larger level, blurred in place with its neighbours full of another colour,
    // against the same texels blurred as an image of their own.
    let place = PixelRect {
        x: 24,
        y: 8,
        w: 61,
        h: 43,
    };
    let texel = |x: u32, y: u32| [(x * 4) as u8, (y * 5) as u8, ((x * y) % 251) as u8, 255];
    let alone = painted(Size { w: 61, h: 43 }, texel);
    let half = Size { w: 120, h: 72 };
    let packed = painted(half, |x, y| {
        if place.columns().contains(&x) && place.rows().contains(&y) {
            texel(x - place.x, y - place.y)
        } else {
            [255, 0, 255, 255]
        }
    });
    for sigma in [3.0, 8.0, 12.0] {
        let plan = level_plan(sigma);
        let mut levels: Vec<Texels> = (0..4)
            .map(|level| level_size(half, level))
            .map(|size| Texels::zeroed(size.w, size.h))
            .collect();
        levels[0] = Texels::decoded(&packed);
        for (pass, source) in plan.passes() {
            let to = match pass {
                Pass::Down => source + 1,
                Pass::Up => source - 1,
            };
            let mut out = levels[usize::from(to)].clone();
            let regions = (level_region(place, source), level_region(place, to));
            let from = &levels[usize::from(source)];
            let offset = plan.offset_texels();
            run_pass(pass, (from, &mut out), regions, offset, Rounding::EachLevel);
            levels[usize::from(to)] = out;
        }
        let (blurred, want) = (levels[0].encoded(), blur(&alone, plan));
        for y in 0..place.h {
            for x in 0..place.w {
                assert_eq!(
                    blurred.pixel(place.x + x, place.y + y),
                    want.pixel(x, y),
                    "{plan:?} at ({x}, {y})"
                );
            }
        }
        assert_eq!(
            blurred.pixel(place.x - 1, place.y),
            [255, 0, 255, 255],
            "not written"
        );
    }
}

#[test]
fn nothing_past_the_reach_shows() {
    // White content right of an edge that comes nearer to the bar over black: at the reach it shows
    // on no pixel of the glass, whatever the lens, and well inside the bar it does.
    let surface = Size { w: 400, h: 120 };
    let bar = rect(20.0, 30.0, 60.0, 60.0);
    for (blur_px, lens_px) in [(0.0, 0.0), (0.0, 9.0), (6.0, 7.0), (24.0, 12.0)] {
        let g = Glass {
            blur_px,
            lens_px,
            ..bare(bar)
        };
        let reach = reach_px(glass_plan(&g));
        let shows = |x: f32| {
            let mut scene = Scene::default();
            scene.push_quad(plain(rect(x, 0.0, 400.0 - x, 120.0), WHITE));
            scene.push_glass(g);
            let image = render_glass(&scene, BLACK, surface, &ReferenceAtlases::new());
            (20..80).any(|x| (30..90).any(|y| image.pixel(x, y) != [0, 0, 0, 255]))
        };
        assert!(
            !shows(80.0 + reach),
            "blur {blur_px}, lens {lens_px}: past {reach}"
        );
        assert!(shows(60.0), "blur {blur_px}, lens {lens_px}: under it");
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
        scene.push_glass(Glass {
            blur_px,
            ..bare(rect(201.0, 201.0, 200.0, 100.0))
        });
        let image = render_glass(&scene, BLACK, surface, &ReferenceAtlases::new());
        for (x, y) in [(400, 250), (300, 300), (400, 300), (399, 299)] {
            assert_eq!(image.pixel(x, y), [255; 4], "blur {blur_px} at ({x}, {y})");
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
    // A white line or quad 1 px thick over black, on each row in turn: the light of the glass's
    // rows sums to one row's, not to two or none by the row it lies on.
    let tables = crate::testing::reference::blend::srgb();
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
                (i as f32 + 0.5, tables.decode(image.pixel(x, y)[0]))
            });
            let light: f32 = lights.clone().map(|(_, l)| l).sum();
            assert!(
                (light - 1.0).abs() < 0.02,
                "line {is_line}, across {across}, at {at}: {light}"
            );
            // In one target pixel, the one that holds it, read back at the first surface pixel
            // under it: so at its own row or the one before.
            let middle = lights.clone().map(|(i, l)| i * l).sum::<f32>() / light;
            let most = lights.map(|(_, l)| l).fold(0.0, f32::max);
            assert!(
                (-0.02..1.02).contains(&(at + 0.5 - middle)) && most > 0.3,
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
        // Half in linear light is 188 encoded.
        assert_eq!(image.pixel(24, 24)[0], 188, "at {x}");
    }
}

#[test]
fn a_glyph_keeps_its_edge_columns() {
    // A glyph of full coverage, 8 px wide: the light of the glass's row over black sums to 8
    // pixels' on an even and on an odd column, so neither its first nor its last column is lost.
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
        let tables = crate::testing::reference::blend::srgb();
        let light = |at: fn(u32) -> (u32, u32)| -> f32 {
            let level = |i| {
                let (x, y) = at(i);
                tables.decode(image.pixel(x, y)[0])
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
        // Half white and half nothing, blended straight and then weighed by the half alpha.
        let want = image.pixel(24, 24)[0];
        assert!((130..=140).contains(&want), "at {x}: {want}");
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
    let reach = reach_px(glass_plan(&bare(bar)));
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
fn thin_shapes_keep_the_footprint() {
    // A thin shape is drawn wider than it is. One that ends at the reach shows on no pixel, on each
    // side of the glass, at every place and thickness; nor does it where the rim of a clipped glass
    // reads under the part the clip hides.
    let bar = rect(40.0, 40.0, 80.0, 80.0);
    let clips = [None, Some(rect(0.0, 0.0, 47.0, 160.0))];
    for (clip, lens_px) in [(clips[0], 0.0), (clips[0], 13.0), (clips[1], 7.3)] {
        let g = Glass {
            lens_px,
            ..bare(bar)
        };
        let shows = |side: usize, gap: f32, thick: f32, is_line: bool| {
            let image = glass_image(BLACK, |s| {
                if let Some(clip) = clip {
                    s.push_clip(clip);
                }
                let r = s.glass_reach(&g).expect("it shows");
                if clip.is_some() {
                    s.pop_clip();
                }
                let at = match side {
                    0 => r.x - gap - thick,
                    1 => r.y - gap - thick,
                    2 => r.x + r.w + gap,
                    _ => r.y + r.h + gap,
                };
                let turned = |[x, y]: [f32; 2]| if side % 2 == 1 { [y, x] } else { [x, y] };
                let middle = at + thick / 2.0;
                if is_line {
                    s.push_line(Line {
                        from: turned([middle, 0.0]),
                        to: turned([middle, 240.0]),
                        width: thick,
                        color: WHITE,
                    });
                } else {
                    let ([x, y], [w, h]) = (turned([at, 0.0]), turned([thick, 240.0]));
                    s.push_quad(plain(rect(x, y, w, h), WHITE));
                }
                if let Some(clip) = clip {
                    s.push_clip(clip);
                }
                s.push_glass(g);
                if clip.is_some() {
                    s.pop_clip();
                }
            });
            let right = if clip.is_some() { 47 } else { 120 };
            (40..right).any(|x| (40..120).any(|y| image.pixel(x, y) != [0, 0, 0, 255]))
        };
        for side in 0..4 {
            for (thick, is_line) in [0.25, 0.5, 1.0, 1.75]
                .into_iter()
                .zip([false; 4])
                .chain([(1.0, true), (1.75, true)])
            {
                for step in 0..8 {
                    let gap = step as f32 * 0.25;
                    assert!(
                        !shows(side, gap, thick, is_line),
                        "side {side}, {thick} thick, line {is_line}, {gap} past the reach"
                    );
                }
            }
            // In the glass's outermost pixel it does show. With a lens the rim reads further in.
            let near = lens_px > 0.0 || shows(side, -4.0, 1.0, false);
            assert!(near, "side {side}: under the edge it shows");
        }
    }
}

#[test]
fn a_small_glyph_keeps_to_its_source() {
    // An empty glyph drawn at a quarter of its size, its neighbours in the atlas lit two texels
    // past it: the mean of a target pixel at its edge reads none of them.
    let mut atlases = ReferenceAtlases::new();
    let lit = |i: u32| if i % 16 > 9 || i / 16 > 9 { 255 } else { 0 };
    atlases.apply(&[
        TextureUpload::Resize(16),
        TextureUpload::region(Atlas::Grey, 0, 0, 16, 16, (0..256).map(lit).collect()),
    ]);
    for step in 0..8 {
        let at = 20.0 + step as f32 * 0.25;
        let mut scene = Scene::default();
        scene.push_glyph(Glyph {
            bounds: rect(at, at, 2.0, 2.0),
            uv: rect(1.0, 1.0, 8.0, 8.0),
            color: WHITE,
        });
        scene.push_glass(bare(rect(10.0, 10.0, 40.0, 40.0)));
        let image = render_glass(&scene, BLACK, Size { w: 60, h: 60 }, &atlases);
        let empty = |i: u32| image.pixel(i % 60, i / 60) == [0, 0, 0, 255];
        assert!((0..3_600).all(empty), "at {at}");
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
    // A bar 20 px high, 10 dp at 2x, whose lens asks for 13.5 px and so for a bend of 27: each half
    // of it mirrors its own half. It shows the red past neither edge, and each row shows the row
    // the held lens says, so no edge row is smeared over others.
    let bar = rect(20.0, 60.0, 200.0, 20.0);
    let image = glass_image(RED, |s| {
        for row in 0..10u8 {
            let grey = 40 + 16 * row;
            let y = 60.0 + 2.0 * f32::from(row);
            s.push_quad(plain(rect(0.0, y, 240.0, 2.0), Rgba(grey, grey, grey, 255)));
        }
        s.push_glass(Glass {
            lens_px: 13.5,
            ..bare(bar)
        });
    });
    for row in 0..20u8 {
        let [r, g, b, _] = image.pixel(120, 60 + u32::from(row));
        assert_eq!((r, g), (g, b), "row {row}: no red");
        let depth = f32::from(row.min(19 - row)) + 0.5;
        let left = (1.0 - depth / 5.0).max(0.0);
        let read = depth + 10.0 * left * left;
        let from_top = if row < 10 { read } else { 20.0 - read };
        // The ramp at that place: 8 levels a pixel, its first row's middle 1 px down.
        let level = 40.0 + 8.0 * (from_top - 1.0);
        assert!(
            (f32::from(g) - level).abs() <= 12.0,
            "row {row}: {g} for {level}"
        );
    }
}
