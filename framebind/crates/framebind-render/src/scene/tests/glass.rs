//! [`Scene::push_glass`]: the glass kind, its place in a layer (its reach, not its bounds),
//! what it drops and clamps, the instance it becomes and the quad it falls back to.

use super::*;
use crate::alloc_count::heap_ops;
use crate::glass::{level_plan, reach_px};
use crate::instances::{GlassInstance, glass_fallback_of, glass_fallback_quad, quad_instance_of};
use crate::test_support::glass_at;

/// How far [`glass_at`]'s glass reaches past its bounds: the level plan's reach. Its lens reads
/// inside the bounds.
fn reach() -> f32 {
    reach_px(level_plan(12.0))
}

const BAR: Rect = rect(0.0, 0.0, 100.0, 40.0);

#[test]
fn glass_lands_in_its_kind() {
    let mut s = Scene::default();
    s.push_glass(glass_at(BAR));
    assert_eq!(s.instance_counts(), [0, 1, 0, 0, 0, 0, 0]);
    assert_eq!(s.instance_counts()[Kind::Glass.index()], 1);
    assert_eq!(s.batches(), [b(Kind::Glass, 0, 1)]);
    assert_eq!(s.glass[0].clip, NO_CLIP);
}

#[test]
fn glass_draws_after_shadows_before_quads() {
    // Apart from each other: only the kind order decides.
    let mut s = Scene::default();
    s.push_shadow(shadow_at(rect(500.0, 0.0, 4.0, 4.0), 1.0));
    s.push_glass(glass_at(BAR));
    s.push_quad(quad_at(rect(10.0, 10.0, 20.0, 20.0)));
    let kinds: Vec<Kind> = s.batches().iter().map(|b| b.kind).collect();
    assert_eq!(kinds, [Kind::Shadow, Kind::Glass, Kind::Quad]);
    assert!(s.layers.is_empty(), "one layer");
}

#[test]
fn glass_starts_layer_over_quads() {
    // A quad far from the glass's reach still draws before it: a glass surface samples what
    // was drawn before it, so it starts a layer over any later kind.
    let mut s = Scene::default();
    s.push_quad(quad_at(rect(5000.0, 5000.0, 4.0, 4.0)));
    s.push_glass(glass_at(BAR));
    // Its content, pushed after it, joins its layer.
    s.push_quad(quad_at(rect(10.0, 10.0, 20.0, 20.0)));
    assert_eq!(
        s.batches(),
        [
            b(Kind::Quad, 0, 1),
            b(Kind::Glass, 0, 1),
            b(Kind::Quad, 1, 2)
        ]
    );
    assert_eq!(s.layers.len(), 1);
    // A glyph, a line, a colour glyph or a picture before it does the same.
    for push in [
        |s: &mut Scene| s.push_glyph(glyph_at(rect(5000.0, 0.0, 2.0, 2.0))),
        |s: &mut Scene| s.push_line(line([5000.0, 0.0], [5010.0, 0.0], 2.0)),
        |s: &mut Scene| s.push_color_glyph(color_glyph_at(rect(5000.0, 0.0, 2.0, 2.0))),
        |s: &mut Scene| s.push_picture(picture_at(rect(5000.0, 0.0, 2.0, 2.0))),
    ] {
        let mut s = Scene::default();
        push(&mut s);
        s.push_glass(glass_at(BAR));
        assert_eq!(s.layers.len(), 1);
    }
}

#[test]
fn shadow_before_glass_shares_layer() {
    // The glass's own shadow, under it: one layer, the shadow first.
    let mut s = Scene::default();
    s.push_shadow(shadow_at(BAR, 6.0));
    s.push_glass(glass_at(BAR));
    assert_eq!(s.batches(), [b(Kind::Shadow, 0, 1), b(Kind::Glass, 0, 1)]);
    assert!(s.layers.is_empty());
    // A second glass surface joins the layer of the first, over it or not.
    s.push_glass(glass_at(rect(0.0, 30.0, 100.0, 40.0)));
    assert_eq!(s.batches(), [b(Kind::Shadow, 0, 1), b(Kind::Glass, 0, 2)]);
    assert!(s.layers.is_empty());
}

#[test]
fn reach_meeting_later_kind_splits_layer() {
    let reach = reach();
    // A shadow past the bounds but inside the reach: it would draw before the glass in its
    // layer, so it starts a new one.
    let inside = BAR.x + BAR.w + reach - 2.0;
    let mut s = Scene::default();
    s.push_glass(glass_at(BAR));
    s.push_shadow(shadow_at(rect(inside, 0.0, 1.0, 1.0), 0.0));
    assert_eq!(s.batches(), [b(Kind::Glass, 0, 1), b(Kind::Shadow, 0, 1)]);
    assert_eq!(s.layers.len(), 1, "the shadow inside the reach splits");
    // One past the reach joins the layer.
    let outside = BAR.x + BAR.w + reach + 2.0;
    let mut s = Scene::default();
    s.push_glass(glass_at(BAR));
    s.push_shadow(shadow_at(rect(outside, 0.0, 1.0, 1.0), 0.0));
    assert!(s.layers.is_empty(), "the shadow past the reach joins");
}

#[test]
fn reach_grows_from_the_clipped_glass() {
    // A bar clipped to its own bounds still reaches past the clip: its backdrop does.
    let reach = reach();
    let mut s = Scene::default();
    s.push_clip(BAR);
    s.push_glass(glass_at(BAR));
    s.pop_clip();
    s.push_shadow(shadow_at(rect(BAR.w + reach - 2.0, 0.0, 1.0, 1.0), 0.0));
    assert_eq!(s.layers.len(), 1);
    // A glass mostly clipped away reaches from what is left of it and the 12 px its lens reads
    // further in.
    let mut s = Scene::default();
    s.push_clip(rect(0.0, 0.0, 10.0, 40.0));
    s.push_glass(glass_at(BAR));
    s.pop_clip();
    s.push_shadow(shadow_at(rect(22.0 + reach + 2.0, 0.0, 1.0, 1.0), 0.0));
    assert!(s.layers.is_empty());
}

#[test]
fn lens_reads_under_the_clip() {
    // The first 5 px of unblurred glass: its rim reads up to 12 px in, where the clip hides the
    // glass, and the half-size read 3 px more. What lies there shows, so it is in the reach.
    let clip = rect(0.0, 0.0, 5.0, 40.0);
    let g = Glass {
        blur_px: 0.0,
        ..glass_at(BAR)
    };
    let reach_of = |g: &Glass| {
        let mut s = Scene::default();
        s.push_clip(clip);
        edges(s.glass_reach(g).expect("it shows"))
    };
    assert_eq!(reach_of(&g), [-3.0, -3.0, 5.0 + 12.0 + 3.0, 43.0]);
    // Never past the bounds: there is no glass to read under.
    let narrow = Glass {
        bounds: rect(0.0, 0.0, 12.0, 40.0),
        ..g
    };
    assert_eq!(
        reach_of(&narrow)[2],
        5.0 + 6.0 + 3.0,
        "its lens is held to 3"
    );
    let lens_off = Glass { lens_px: 0.0, ..g };
    assert_eq!(reach_of(&lens_off)[2], 5.0 + 3.0);
    // Unclipped, the lens adds nothing: it reads inside the bounds.
    let whole = Scene::default().glass_reach(&g).expect("it shows");
    assert_eq!(edges(whole), [-3.0, -3.0, 103.0, 43.0]);
}

#[test]
fn instance_holds_the_lens_to_a_quarter() {
    // The bar is 40 px tall: a lens of 36 is 10 in the instance, one of 6 is as asked.
    let lens_of = |lens_px: f32, bounds: Rect| {
        let mut s = Scene::default();
        s.push_glass(Glass {
            lens_px,
            ..glass_at(bounds)
        });
        testing::instances(&s).glass[0].filter[3]
    };
    assert_eq!(lens_of(36.0, BAR), 10.0);
    assert_eq!(lens_of(6.0, BAR), 6.0);
    assert_eq!(lens_of(36.0, rect(0.0, 0.0, 24.0, 300.0)), 6.0);
    assert_eq!(lens_of(f32::INFINITY, rect(0.0, 0.0, 4e3, 4e3)), 256.0);
}

/// The edges of `r`: left, top, right, bottom.
fn edges(r: Rect) -> [f32; 4] {
    [r.x, r.y, r.x + r.w, r.y + r.h]
}

#[test]
fn glass_reach_is_what_the_push_records() {
    // Under a clip, with values the push clamps, and a fallback-only surface: the rectangle is
    // the extent the scene places the surface by, so a caller's answer cannot drift from it.
    let hostile = Glass {
        lens_px: f32::INFINITY,
        blur_px: -4.0,
        ..glass_at(BAR)
    };
    for g in [glass_at(BAR), hostile] {
        for clip in [
            BAR,
            rect(0.0, 0.0, 10.0, 40.0),
            rect(90.0, 30.0, 500.0, 500.0),
        ] {
            let mut s = Scene::default();
            s.push_clip(clip);
            let reach = s.glass_reach(&g).expect("it shows");
            assert!(s.is_empty(), "asking pushes nothing");
            let fallback = Glass {
                fallback_only: true,
                ..g
            };
            assert_eq!(
                s.glass_reach(&fallback),
                Some(reach),
                "the flag is not read"
            );
            s.push_glass(g);
            let placed = s.drawn[Kind::Glass.index()];
            assert_eq!(edges(reach), [placed.x0, placed.y0, placed.x1, placed.y1]);
        }
    }
    let s = Scene::default();
    let far = s.glass_reach(&glass_at(BAR)).expect("it shows");
    assert_eq!(
        edges(far),
        [-reach(), -reach(), 100.0 + reach(), 40.0 + reach()]
    );
}

#[test]
fn dropped_glass_has_no_reach() {
    let mut s = Scene::default();
    let nan = Glass {
        blur_px: f32::NAN,
        ..glass_at(BAR)
    };
    assert_eq!(s.glass_reach(&nan), None);
    assert_eq!(s.glass_reach(&glass_at(rect(0.0, 0.0, 0.0, 10.0))), None);
    // Its reach meets the clip, its bounds do not.
    s.push_clip(rect(0.0, 0.0, 10.0, 10.0));
    assert_eq!(s.glass_reach(&glass_at(rect(20.0, 0.0, 10.0, 10.0))), None);
}

#[test]
fn fallback_only_glass_reaches_its_bounds() {
    // A glass that draws its fallback samples nothing: a shadow next to it joins its layer.
    let mut s = Scene::default();
    s.push_glass(Glass {
        fallback_only: true,
        ..glass_at(BAR)
    });
    s.push_shadow(shadow_at(rect(BAR.w + 4.0, 0.0, 1.0, 1.0), 0.0));
    assert!(s.layers.is_empty());
    s.push_shadow(shadow_at(rect(50.0, 10.0, 1.0, 1.0), 0.0));
    assert_eq!(s.layers.len(), 1, "a shadow over it still splits");
}

#[test]
fn glass_outside_clip_or_empty_is_dropped() {
    let mut s = Scene::default();
    s.push_clip(rect(0.0, 0.0, 10.0, 10.0));
    // Its reach meets the clip, its bounds do not.
    s.push_glass(glass_at(rect(20.0, 0.0, 10.0, 10.0)));
    s.pop_clip();
    s.push_glass(glass_at(rect(0.0, 0.0, 0.0, 10.0)));
    assert!(s.is_empty());
    assert!(s.batches().is_empty());
    // A dropped glass starts no layer.
    s.push_quad(quad_at(R));
    s.push_clip(rect(50.0, 50.0, 1.0, 1.0));
    s.push_glass(glass_at(R));
    assert!(s.layers.is_empty());
}

#[test]
fn nan_glass_is_dropped() {
    let broken: [fn(&mut Glass); 19] = [
        |g| g.bounds.x = f32::NAN,
        |g| g.bounds.h = f32::NAN,
        |g| g.radii[2] = f32::NAN,
        |g| g.border_width = f32::NAN,
        |g| g.blur_px = f32::NAN,
        |g| g.lens_px = f32::NAN,
        |g| g.saturation = f32::NAN,
        |g| g.lift.contrast = f32::NAN,
        |g| g.lift.brightness = f32::NAN,
        |g| g.highlight[1].position = f32::NAN,
        |g| g.highlight[3].alpha = f32::NAN,
        |g| g.highlight[4].alpha = f32::NAN,
        |g| g.highlight_width_px = f32::NAN,
        |g| g.specular.width_px = f32::NAN,
        |g| g.specular.alpha = f32::NAN,
        |g| g.glow.width_px = f32::NAN,
        |g| g.glow.alpha = f32::NAN,
        |g| g.opacity = f32::NAN,
        |g| g.bounds.w = f32::INFINITY,
    ];
    for (i, broken) in broken.iter().enumerate() {
        let mut g = glass_at(BAR);
        broken(&mut g);
        let mut s = Scene::default();
        s.push_glass(g);
        assert!(s.is_empty(), "field {i} kept");
    }
    // Infinite bounds or radii are dropped too: the reach and the shader's maths need finite
    // ones.
    for broken in [
        |g: &mut Glass| g.bounds.x = f32::NEG_INFINITY,
        |g: &mut Glass| g.radii[0] = f32::INFINITY,
    ] {
        let mut g = glass_at(BAR);
        broken(&mut g);
        let mut s = Scene::default();
        s.push_glass(g);
        assert!(s.is_empty());
    }
}

#[test]
fn negative_blur_is_none() {
    let mut s = Scene::default();
    s.push_glass(Glass {
        blur_px: -5.0,
        lens_px: -3.0,
        highlight_width_px: -2.0,
        ..glass_at(BAR)
    });
    let g = &s.glass[0].item;
    assert_eq!((g.blur_px, g.lens_px), (0.0, 0.0));
    assert_eq!(g.highlight_width_px, 0.0);
    // The reach is the plan of no blur's: a shadow just past it joins.
    let none = reach_px(level_plan(0.0));
    s.push_shadow(shadow_at(rect(BAR.w + none + 1.0, 0.0, 1.0, 1.0), 0.0));
    assert!(s.layers.is_empty());
    s.push_shadow(shadow_at(rect(BAR.w + none - 1.0, 0.0, 1.0, 1.0), 0.0));
    assert_eq!(s.layers.len(), 1);
}

#[test]
fn hostile_glass_values_are_clamped() {
    let mut s = Scene::default();
    let mut g = glass_at(BAR);
    g.blur_px = f32::INFINITY;
    g.lens_px = f32::INFINITY;
    g.saturation = 1e9;
    g.lift = GlassLift {
        contrast: f32::INFINITY,
        brightness: -4.0,
    };
    g.border_width = f32::INFINITY;
    g.highlight_width_px = f32::INFINITY;
    g.highlight[0] = GlassStop {
        position: -2.0,
        alpha: 7.0,
    };
    g.highlight[1] = GlassStop {
        position: f32::INFINITY,
        alpha: f32::NEG_INFINITY,
    };
    g.opacity = f32::INFINITY;
    g.specular = GlassBand {
        width_px: -1.0,
        alpha: 2.0,
    };
    g.glow = GlassBand {
        width_px: 1e30,
        alpha: -0.5,
    };
    s.push_glass(g);
    let g = &s.glass[0].item;
    assert_eq!(g.blur_px, MAX_GLASS_BLUR_PX);
    assert_eq!(g.lens_px, MAX_GLASS_BAND_PX);
    assert_eq!(g.saturation, MAX_GLASS_SATURATION);
    assert_eq!((g.lift.contrast, g.lift.brightness), (MAX_GLASS_LIFT, 0.0));
    assert_eq!(g.border_width, MAX_GLASS_BAND_PX);
    assert_eq!(g.highlight_width_px, MAX_GLASS_BAND_PX);
    assert_eq!((g.highlight[0].position, g.highlight[0].alpha), (0.0, 1.0));
    assert_eq!((g.highlight[1].position, g.highlight[1].alpha), (1.0, 0.0));
    assert_eq!((g.specular.width_px, g.specular.alpha), (0.0, 1.0));
    assert_eq!(g.opacity, 1.0);
    assert_eq!((g.glow.width_px, g.glow.alpha), (MAX_GLASS_BAND_PX, 0.0));
    // The heaviest blur bounds the reach; the widest lens adds nothing to it.
    let most = reach_px(level_plan(MAX_GLASS_BLUR_PX / 2.0));
    assert!(most.is_finite() && most < 1000.0, "{most}");
    s.push_shadow(shadow_at(rect(BAR.w + most + 1.0, 0.0, 1.0, 1.0), 0.0));
    assert!(s.layers.is_empty());
    s.push_shadow(shadow_at(rect(BAR.w + most - 1.0, 0.0, 1.0, 1.0), 0.0));
    assert_eq!(s.layers.len(), 1);
}

#[test]
fn glass_bounds_hold_past_and_at() {
    // A finite value just past each bound is the bound; the bound itself stays.
    let pushed = |g: Glass| {
        let mut s = Scene::default();
        s.push_glass(g);
        s.glass[0].item
    };
    let past = pushed(Glass {
        blur_px: 300.0,
        lens_px: 300.0,
        border_width: 300.0,
        saturation: 4.5,
        lift: GlassLift {
            contrast: 2.5,
            brightness: 2.5,
        },
        ..glass_at(BAR)
    });
    assert_eq!(
        (past.blur_px, past.lens_px),
        (MAX_GLASS_BLUR_PX, MAX_GLASS_BAND_PX)
    );
    assert_eq!(past.border_width, MAX_GLASS_BAND_PX);
    assert_eq!(past.saturation, MAX_GLASS_SATURATION);
    assert_eq!(
        (past.lift.contrast, past.lift.brightness),
        (MAX_GLASS_LIFT, MAX_GLASS_LIFT)
    );
    let at = pushed(Glass {
        blur_px: 256.0,
        lens_px: 256.0,
        saturation: MAX_GLASS_SATURATION,
        ..glass_at(BAR)
    });
    assert_eq!((at.blur_px, at.lens_px), (256.0, 256.0));
    // The bounds themselves, so a past value is held at 256, not at whatever the constants say.
    assert_eq!((MAX_GLASS_BLUR_PX, MAX_GLASS_BAND_PX), (256.0, 256.0));
    assert_eq!(
        (past.blur_px, past.lens_px, past.border_width),
        (256.0, 256.0, 256.0)
    );
    assert_eq!(at.saturation, MAX_GLASS_SATURATION);
}

#[test]
fn glass_counts_as_painted_for_clear_colour() {
    // An opaque quad in the clear colour over glass changes the pixels the glass drew, so the
    // clear-colour rule keeps it.
    let clear = Rgba(10, 20, 30, 255);
    let mut s = Scene::default();
    s.set_clear_color(clear);
    s.push_glass(glass_at(BAR));
    s.push_quad(Quad {
        fill: clear,
        ..quad_at(rect(10.0, 10.0, 20.0, 20.0))
    });
    assert_eq!(s.instance_counts()[Kind::Quad.index()], 1);
}

#[test]
fn own_shadow_after_apart_quad_joins_glass() {
    // An earlier quad apart from the bar, then the bar's shadow, then the bar: the glass
    // splits the layer, and its layer starts at the shadow, which nothing covered.
    let mut s = Scene::default();
    s.push_quad(quad_at(rect(300.0, 300.0, 10.0, 10.0)));
    s.push_shadow(shadow_at(BAR, 6.0));
    s.push_glass(glass_at(BAR));
    assert_eq!(
        s.batches(),
        [
            b(Kind::Quad, 0, 1),
            b(Kind::Shadow, 0, 1),
            b(Kind::Glass, 0, 1)
        ]
    );
    assert_eq!(s.layers.len(), 1);
    assert_eq!(
        s.layers[0][Kind::Shadow.index()],
        0,
        "the shadow is in the glass's layer"
    );
}

#[test]
fn covered_shadow_stays_before_glass() {
    // A card's shadow under its card: the card covers it, so it stays in the card's layer.
    let card = rect(0.0, 60.0, 100.0, 40.0);
    let mut s = Scene::default();
    s.push_shadow(shadow_at(card, 6.0));
    s.push_quad(quad_at(card));
    s.push_glass(glass_at(BAR));
    assert_eq!(s.layers.len(), 1);
    assert_eq!(
        s.layers[0][Kind::Shadow.index()],
        1,
        "the shadow stays in the card's layer"
    );
}

#[test]
fn dropped_casters_shadow_joins_glass() {
    // The limit of the rule: a card cut by the clip leaves a sliver of its shadow inside it and
    // its quad dropped. Nothing covers the sliver, so the next glass surface, which has no
    // shadow of its own, starts its layer at it: the sliver draws under that glass, not in its
    // backdrop.
    let mut s = Scene::default();
    s.push_quad(quad_at(rect(300.0, 300.0, 10.0, 10.0)));
    s.push_clip(rect(0.0, 100.0, 400.0, 600.0));
    let card = rect(0.0, 40.0, 400.0, 50.0);
    s.push_shadow(full_shadow_at(card, 8.0));
    s.push_quad(quad_at(card));
    s.pop_clip();
    assert_eq!(
        s.instance_counts()[Kind::Shadow.index()],
        1,
        "the sliver is kept"
    );
    assert_eq!(
        s.instance_counts()[Kind::Quad.index()],
        1,
        "the card is dropped"
    );
    s.push_glass(glass_at(rect(0.0, 100.0, 400.0, 60.0)));
    assert_eq!(s.layers.len(), 1);
    assert_eq!(
        s.layers[0][Kind::Shadow.index()],
        0,
        "the sliver is in the glass's layer"
    );
}

#[test]
fn glass_becomes_its_instance() {
    let mut s = Scene::default();
    s.push_clip(rect(0.0, 0.0, 300.0, 300.0));
    s.set_darken(0.3);
    s.push_glass(glass_at(BAR));
    let i: GlassInstance = testing::instances(&s).glass[0];
    let k = darken_factor(darken_byte(0.3));
    let dark = |c: Rgba| {
        let [r, g, b, a] = to_linear_premul(c);
        [r * k, g * k, b * k, a]
    };
    assert_eq!(i.bounds, [0.0, 0.0, 100.0, 40.0]);
    assert_eq!(i.radii, [8.0; 4]);
    assert_eq!(i.tint, dark(Rgba(255, 255, 255, 60)));
    assert_eq!(i.fallback, dark(Rgba(240, 240, 240, 255)));
    assert_eq!(i.border, dark(Rgba(255, 255, 255, 90)));
    assert_eq!(i.clip, [0.0, 0.0, 300.0, 300.0]);
    assert_eq!(i.highlight_at, [0.0, 0.22, 0.45, 0.78, 1.0]);
    assert_eq!(i.highlight_alpha, [0.95, 0.3, 0.0, 0.0, 0.3]);
    assert_eq!(i.highlight_width_px, 2.0);
    assert_eq!(i.bands, [1.5, 0.9, 14.0, 0.45]);
    assert_eq!(i.filter, [1.6, 1.0, 1.06, 6.0]);
    assert_eq!(i.border_width, 1.0);
    assert_eq!(i.color_factor, k, "what the white bands are darkened by");
    assert_eq!((i.backdrop, i.backdrop_origin), ([0.0; 4], 0));
    assert_eq!((i.sequence, i.flags, i.opacity), (0, 0, 1.0));
    // The fallback flag is in the instance's bytes.
    let mut s = Scene::default();
    s.push_glass(Glass {
        fallback_only: true,
        ..glass_at(BAR)
    });
    assert_eq!(testing::instances(&s).glass[0].flags, 1);
}

#[test]
fn glass_fallback_is_its_quad() {
    // The quad a glass falls back to is the quad of its fallback fill and border, byte for
    // byte, darken and clip included.
    let mut s = Scene::default();
    s.push_clip(rect(0.0, 0.0, 60.0, 30.0));
    s.set_darken(0.4);
    s.push_glass(glass_at(BAR));
    let fallback = glass_fallback_of(&s.glass[0]);
    let quad = quad_instance_of(&Clipped {
        item: Quad {
            bounds: BAR,
            radii: [8.0; 4],
            fill: Rgba(240, 240, 240, 255),
            border_width: 1.0,
            border: Rgba(255, 255, 255, 90),
        },
        clip: rect(0.0, 0.0, 60.0, 30.0),
        darken: darken_byte(0.4),
    });
    assert_eq!(bytemuck::bytes_of(&fallback), bytemuck::bytes_of(&quad));
}

#[test]
fn pushing_glass_again_allocates_nothing() {
    let mut s = Scene::default();
    s.push_quad(quad_at(R));
    s.push_glass(glass_at(BAR));
    s.push_glass(glass_at(BAR));
    s.clear();
    let ops = heap_ops(|| {
        s.push_quad(quad_at(R));
        s.push_glass(glass_at(BAR));
        s.push_glass(glass_at(BAR));
    });
    assert_eq!(ops, 0);
}

#[test]
fn a_scene_without_glass_holds_no_glass_room() {
    // A Soft-only frame: every other kind, no glass. Its glass list never allocates.
    let mut s = Scene::default();
    s.push_shadow(shadow_at(R, 1.0));
    s.push_quad(quad_at(R));
    s.push_picture(picture_at(R));
    s.push_line(line([0.0, 0.0], [5.0, 0.0], 1.0));
    s.push_glyph(glyph_at(R));
    s.push_color_glyph(color_glyph_at(R));
    assert_eq!(s.instance_capacities()[Kind::Glass.index()], 0);
    s.wipe();
    assert_eq!(s.instance_capacities()[Kind::Glass.index()], 0);
}

#[test]
fn clear_and_wipe_drop_the_glass() {
    let mut s = Scene::default();
    s.push_glass(glass_at(BAR));
    s.clear();
    assert!(s.is_empty());
    // After a clear no glass reach is left: a shadow beside the old bar joins.
    s.push_shadow(shadow_at(rect(BAR.w + 2.0, 0.0, 1.0, 1.0), 0.0));
    assert!(s.layers.is_empty());
    // A wipe drops it too, and its reach with it.
    s.push_glass(glass_at(BAR));
    s.wipe();
    assert!(s.is_empty());
    s.push_shadow(shadow_at(rect(BAR.w + 2.0, 0.0, 1.0, 1.0), 0.0));
    assert!(s.layers.is_empty());
}

#[test]
fn glass_of_no_opacity_is_dropped() {
    let mut s = Scene::default();
    for opacity in [0.0, -0.0, -1.0, f32::NEG_INFINITY] {
        let g = Glass {
            opacity,
            ..glass_at(BAR)
        };
        s.push_glass(g);
        assert_eq!(s.glass_reach(&g), None, "{opacity}");
    }
    assert!(s.is_empty());
}

#[test]
fn the_fallback_fades_by_the_opacity() {
    // Half the fill and half the border: the quad of the same colours at half their alpha. The
    // instance keeps the glass's own colours, which the shader fades after the rest.
    let mut s = Scene::default();
    s.push_glass(Glass {
        opacity: 0.5,
        ..glass_at(BAR)
    });
    let quad = glass_fallback_quad(&s.glass[0]).item;
    assert_eq!(quad.fill, Rgba(240, 240, 240, 128));
    assert_eq!(quad.border, Rgba(255, 255, 255, 45));
    let i = testing::instances(&s).glass[0];
    assert_eq!(i.opacity, 0.5);
    assert_eq!(i.tint, to_linear_premul(Rgba(255, 255, 255, 60)));
}
