//! [`Scene::push_glass`]: the glass kind, its place in a layer (its reach, not its bounds),
//! what it drops and clamps, the instance it becomes and the quad it falls back to.

use super::*;
use crate::alloc_count::heap_ops;
use crate::glass::read_reach_px;
use crate::instances::{GlassInstance, glass_fallback_of, glass_fallback_quad, quad_instance_of};
use crate::scene::{GlassLens, GlassRim, MAX_GLASS_TONE};
use crate::test_support::{glass_at, lens_of};

/// How far [`glass_at`]'s glass reaches past its bounds: its blurred read's reach. Its lens reads
/// inside the bounds.
fn reach() -> f32 {
    read_reach_px(24.0)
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
        sharp_px: 0.0,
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
        "its band is held to half the 12 px side"
    );
    let lens_off = Glass {
        lens: lens_of(0.0),
        ..g
    };
    assert_eq!(reach_of(&lens_off)[2], 5.0 + 3.0);
    // Unclipped, the lens adds nothing: it reads inside the bounds.
    let whole = Scene::default().glass_reach(&g).expect("it shows");
    assert_eq!(edges(whole), [-3.0, -3.0, 103.0, 43.0]);
}

#[test]
fn instance_holds_the_band_to_half() {
    // The bar is 40 px tall: a band of 72 is 20 in the instance, one of 12 is as asked; the curve
    // stays.
    let lens_in = |lens_px: f32, bounds: Rect| {
        let mut s = Scene::default();
        s.push_glass(Glass {
            lens: lens_of(lens_px),
            ..glass_at(bounds)
        });
        let i = testing::instances(&s).glass[0];
        [i.lens_rim[0], i.lens_rim[1]]
    };
    assert_eq!(lens_in(36.0, BAR), [20.0, 36.0]);
    assert_eq!(lens_in(6.0, BAR), [12.0, 6.0]);
    assert_eq!(lens_in(36.0, rect(0.0, 0.0, 24.0, 300.0)), [12.0, 36.0]);
    assert_eq!(
        lens_in(f32::INFINITY, rect(0.0, 0.0, 4e3, 4e3)),
        [256.0, 256.0]
    );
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
        lens: lens_of(f32::INFINITY),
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
    let broken: [fn(&mut Glass); 10] = [
        |g| g.bounds.x = f32::NAN,
        |g| g.bounds.h = f32::NAN,
        |g| g.radii[2] = f32::NAN,
        |g| g.border_width = f32::NAN,
        |g| g.blur_px = f32::NAN,
        |g| g.lens.band_px = f32::NAN,
        |g| g.tone[1] = f32::NAN,
        |g| g.rim.floor = f32::NAN,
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
fn only_glass_with_a_nan_is_not_drawable() {
    // What [`Glass::is_drawable`] tells apart: numbers that drop the surface anywhere, and a clip that
    // drops it here.
    let nan = Glass {
        tone: [0.0, f32::NAN, 0.0, 1.0],
        ..glass_at(BAR)
    };
    let endless = glass_at(rect(0.0, f32::INFINITY, 10.0, 10.0));
    let faded = Glass {
        opacity: 0.0,
        ..glass_at(BAR)
    };
    assert!([nan, endless, faded].iter().all(|g| !g.is_drawable()));
    let mut s = Scene::default();
    s.push_clip(rect(500.0, 500.0, 10.0, 10.0));
    assert!(glass_at(BAR).is_drawable());
    assert_eq!(s.glass_reach(&glass_at(BAR)), None);
}

#[test]
fn negative_blur_is_none() {
    let mut s = Scene::default();
    s.push_glass(Glass {
        blur_px: -5.0,
        sharp_px: -1.0,
        lens: lens_of(-3.0),
        ..glass_at(BAR)
    });
    let g = &s.glass[0].item;
    assert_eq!(
        (g.blur_px, g.lens.band_px, g.lens.curve_px),
        (0.0, 0.0, 0.0)
    );
    // The reach is that of no blur: a shadow just past it joins.
    let none = read_reach_px(0.0);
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
    g.lens = lens_of(f32::INFINITY);
    g.border_width = f32::INFINITY;
    g.opacity = f32::INFINITY;
    s.push_glass(g);
    let g = &s.glass[0].item;
    assert_eq!(g.blur_px, MAX_GLASS_BLUR_PX);
    assert_eq!(
        g.lens,
        GlassLens {
            band_px: 20.0,
            curve_px: MAX_GLASS_BAND_PX,
            blur_share: 1.0,
        }
    );
    assert_eq!(g.border_width, MAX_GLASS_BAND_PX);
    assert_eq!(g.opacity, 1.0);
    // The heaviest blur bounds the reach; the widest lens adds nothing to it.
    let most = read_reach_px(MAX_GLASS_BLUR_PX);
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
        lens: lens_of(300.0),
        border_width: 300.0,
        ..glass_at(BAR)
    });
    assert_eq!(
        (past.blur_px, past.lens.curve_px),
        (MAX_GLASS_BLUR_PX, MAX_GLASS_BAND_PX)
    );
    assert_eq!(past.border_width, MAX_GLASS_BAND_PX);
    let at = pushed(Glass {
        blur_px: 256.0,
        lens: lens_of(256.0),
        ..glass_at(BAR)
    });
    assert_eq!((at.blur_px, at.lens.curve_px), (256.0, 256.0));
    // The bounds themselves, so a past value is held at 256, not at whatever the constants say.
    assert_eq!((MAX_GLASS_BLUR_PX, MAX_GLASS_BAND_PX), (256.0, 256.0));
    assert_eq!(
        (past.blur_px, past.lens.curve_px, past.border_width),
        (256.0, 256.0, 256.0)
    );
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
fn both_own_shadows_join_the_glass() {
    // Two shadows of the bar, then the bar, with a quad apart from them earlier in the layer: both
    // move to the glass's layer, so neither is in its backdrop. A card's own shadow, which the card
    // covers, stays where it is.
    let card = rect(0.0, 200.0, 100.0, 40.0);
    let mut s = Scene::default();
    s.push_shadow(shadow_at(card, 2.0));
    s.push_quad(quad_at(card));
    s.push_shadow(shadow_at(BAR, 6.0));
    s.push_shadow(shadow_at(BAR, 0.5));
    s.push_glass(glass_at(BAR));
    assert_eq!(s.layers.len(), 1);
    assert_eq!(
        s.layers[0][Kind::Shadow.index()],
        1,
        "both are in the glass's layer"
    );
}

#[test]
fn an_outline_that_starts_a_layer_takes_the_shadow_along() {
    // A header ends where the bar starts. The bar's shadow lies lower and meets no quad; its outline
    // reaches up into the header and starts a layer. Both are the glass's own, a card's shadow before
    // the header is not.
    let bar = rect(0.0, 100.0, 300.0, 80.0);
    let mut s = Scene::default();
    s.push_shadow(shadow_at(rect(0.0, 0.0, 300.0, 100.0), 2.0));
    s.push_quad(quad_at(rect(0.0, 0.0, 300.0, 100.0)));
    s.push_shadow(shadow_at(rect(0.0, 110.0, 300.0, 80.0), 2.0));
    let mark = s.mark();
    s.push_shadow(shadow_at(rect(-0.5, 99.5, 301.0, 81.0), 0.35));
    s.push_glass(glass_at(bar));
    assert_eq!(s.layers.len(), 1);
    assert_eq!(s.layers[0][Kind::Shadow.index()], 1, "both of the glass's");
    let reach = s.glass_reach(&glass_at(bar)).expect("it shows");
    let seen = s.glass_backdrop_instances(0, Bounds::of(reach));
    assert_eq!(seen, 2, "the header and its shadow");
    // The shadows keep their order, and each draws once.
    let shadows: Vec<_> = s
        .batches()
        .into_iter()
        .filter(|b| b.kind == Kind::Shadow)
        .collect();
    assert_eq!(shadows, [b(Kind::Shadow, 0, 1), b(Kind::Shadow, 1, 3)]);
    // Taken back, the scene is as it was at the mark: the shadow joins the glass on its own.
    s.rewind(mark);
    assert!(s.layers.is_empty());
    s.push_glass(glass_at(bar));
    assert_eq!(s.layers[0][Kind::Shadow.index()], 1);
}

#[test]
fn a_shadow_that_starts_a_layer_leaves_one_with_a_quad_after_it() {
    // Only the shadows pushed right before it come along: one apart from everything, with a quad pushed
    // after it, stays in its layer.
    let header = rect(0.0, 0.0, 300.0, 100.0);
    let mut s = Scene::default();
    s.push_shadow(shadow_at(rect(500.0, 500.0, 10.0, 10.0), 2.0));
    s.push_quad(quad_at(header));
    s.push_shadow(shadow_at(header, 2.0));
    assert_eq!(s.layers.len(), 1);
    assert_eq!(s.layers[0][Kind::Shadow.index()], 1);
}

#[test]
fn a_rewind_keeps_the_own_shadows() {
    // What was pushed after the mark and taken back does not part the glass from its first shadow.
    let mut s = Scene::default();
    s.push_quad(quad_at(rect(300.0, 300.0, 10.0, 10.0)));
    s.push_shadow(shadow_at(BAR, 6.0));
    let mark = s.mark();
    s.push_quad(quad_at(rect(320.0, 300.0, 10.0, 10.0)));
    s.rewind(mark);
    s.push_shadow(shadow_at(BAR, 0.5));
    s.push_glass(glass_at(BAR));
    assert_eq!(s.layers[0][Kind::Shadow.index()], 0);
}

#[test]
fn shadow_before_other_content_stays_out() {
    // Only the shadows pushed right before the glass are its own: one with a quad pushed after it
    // stays in its layer, though the quad is apart from it.
    let mut s = Scene::default();
    s.push_shadow(shadow_at(BAR, 6.0));
    s.push_quad(quad_at(rect(300.0, 300.0, 10.0, 10.0)));
    s.push_shadow(shadow_at(BAR, 0.5));
    s.push_glass(glass_at(BAR));
    assert_eq!(s.layers[0][Kind::Shadow.index()], 1);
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
    // The tone is not a colour: the darken reaches its lift through the factor.
    assert_eq!(i.tone, [0.120, 0.923, -0.560, 0.95]);
    assert_eq!(i.fallback, dark(Rgba(240, 240, 240, 255)));
    assert_eq!(i.border, dark(Rgba(255, 255, 255, 90)));
    assert_eq!(i.clip, [0.0, 0.0, 300.0, 300.0]);
    assert_eq!(
        i.lens_rim,
        [12.0, 6.0, 1.0, 6.0],
        "B, L, the line's and the glow's widths"
    );
    assert_eq!(
        i.rim_c,
        [55.1, 0.0, 20.4, 12.5],
        "c_line, c_glow, then dark"
    );
    assert_eq!(
        i.rim_mix,
        [8.0, 0.1, 0.25, 0.4],
        "side power, floor, a_dark, a_light"
    );
    assert_eq!(i.border_width, 1.0);
    // Between rungs 0 and 1, and between 3 and 4 (a sigma of 24 px at 21.268 and 42.572).
    assert!((i.sharp_read - 0.5144).abs() < 1e-3, "{}", i.sharp_read);
    assert!((i.blurred_read - 3.0909).abs() < 1e-3, "{}", i.blurred_read);
    assert_eq!(i.blurred_bend, 1.0);
    assert_eq!(
        i.color_factor, k,
        "what the lift and the rim are darkened by"
    );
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
    assert_eq!(i.border, to_linear_premul(Rgba(255, 255, 255, 90)));
}

/// `g` as [`Scene::push_glass`] keeps it, or `None` when it drops it.
fn kept(g: Glass) -> Option<Glass> {
    let mut s = Scene::default();
    s.push_glass(g);
    s.glass.first().map(|c| c.item)
}

/// A rim that draws a line 1 px and a glow 6 px in, with levels for light and dark backdrops.
const RIM: GlassRim = GlassRim {
    line: [40.0, 10.0],
    glow: [12.0, 3.0],
    line_px: 1.0,
    glow_px: 6.0,
    side_power: 4.0,
    floor: 0.1,
};

/// [`glass_at`] with every number of the model its own: a tone, a mix, a sharp read, a lens and a rim.
fn modelled(bounds: Rect) -> Glass {
    Glass {
        tone: [0.02, 0.9, 0.1, 1.2],
        mix: [0.6, 0.3],
        sharp_px: 1.0,
        lens: GlassLens {
            band_px: 10.0,
            curve_px: 8.0,
            blur_share: 0.4,
        },
        rim: RIM,
        ..glass_at(bounds)
    }
}

#[test]
fn hostile_glass_numbers_clamped() {
    // A NaN in any of the model's numbers drops the surface, as one in the rest does.
    let broken: [fn(&mut Glass); 17] = [
        |g| g.tone[0] = f32::NAN,
        |g| g.tone[2] = f32::NAN,
        |g| g.tone[3] = f32::NAN,
        |g| g.mix[0] = f32::NAN,
        |g| g.mix[1] = f32::NAN,
        |g| g.sharp_px = f32::NAN,
        |g| g.lens.band_px = f32::NAN,
        |g| g.lens.curve_px = f32::NAN,
        |g| g.lens.blur_share = f32::NAN,
        |g| g.rim.line[0] = f32::NAN,
        |g| g.rim.line[1] = f32::NAN,
        |g| g.rim.glow[0] = f32::NAN,
        |g| g.rim.glow[1] = f32::NAN,
        |g| g.rim.line_px = f32::NAN,
        |g| g.rim.glow_px = f32::NAN,
        |g| g.rim.side_power = f32::NAN,
        |g| g.rim.floor = f32::NAN,
    ];
    for (i, broken) in broken.iter().enumerate() {
        let mut g = modelled(BAR);
        broken(&mut g);
        assert_eq!(kept(g), None, "field {i} kept");
    }
    // Infinite and too large: each at its bound. B is held to half the 40 px side as well.
    let high = kept(Glass {
        tone: [f32::INFINITY, 1e9, f32::INFINITY, f32::INFINITY],
        mix: [f32::INFINITY, 2.0],
        sharp_px: f32::INFINITY,
        blur_px: f32::INFINITY,
        lens: GlassLens {
            band_px: f32::INFINITY,
            curve_px: f32::INFINITY,
            blur_share: f32::INFINITY,
        },
        rim: GlassRim {
            line: [f32::INFINITY, 300.0],
            glow: [256.0, 1e30],
            line_px: f32::INFINITY,
            glow_px: 1e30,
            side_power: f32::INFINITY,
            floor: 2.0,
        },
        ..modelled(BAR)
    })
    .expect("kept");
    let max = MAX_GLASS_TONE;
    assert_eq!(high.tone, [max, max, max, max]);
    assert_eq!(high.mix, [1.0, 1.0]);
    assert_eq!(high.sharp_px, MAX_GLASS_BLUR_PX);
    assert_eq!(high.blur_px, MAX_GLASS_BLUR_PX);
    assert_eq!(
        high.lens,
        GlassLens {
            band_px: 20.0,
            curve_px: MAX_GLASS_BAND_PX,
            blur_share: 1.0,
        }
    );
    assert_eq!(high.rim.line, [255.0, 255.0]);
    assert_eq!(high.rim.glow, [255.0, 255.0]);
    assert_eq!(
        (high.rim.line_px, high.rim.glow_px),
        (MAX_GLASS_BAND_PX, MAX_GLASS_BAND_PX)
    );
    assert_eq!((high.rim.side_power, high.rim.floor), (16.0, 1.0));
    // Negative and negative infinite: 0, but the tone's q0, q1 and q2, which may be negative,
    // held to -4.
    let low = kept(Glass {
        tone: [f32::NEG_INFINITY, -9.0, -1.5, -1.0],
        mix: [-1.0, f32::NEG_INFINITY],
        sharp_px: -2.0,
        blur_px: f32::NEG_INFINITY,
        lens: GlassLens {
            band_px: -3.0,
            curve_px: 8.0,
            blur_share: -1.0,
        },
        rim: GlassRim {
            line: [-1.0, f32::NEG_INFINITY],
            glow: [-5.0, -0.5],
            line_px: 1.0,
            glow_px: 6.0,
            side_power: -2.0,
            floor: f32::NEG_INFINITY,
        },
        ..modelled(BAR)
    })
    .expect("kept");
    assert_eq!(low.tone, [-max, -max, -1.5, 0.0]);
    assert_eq!((low.mix, low.sharp_px, low.blur_px), ([0.0, 0.0], 0.0, 0.0));
    assert_eq!(
        low.lens,
        GlassLens {
            band_px: 0.0,
            curve_px: 8.0,
            blur_share: 0.0,
        }
    );
    assert_eq!((low.rim.line, low.rim.glow), ([0.0, 0.0], [0.0, 0.0]));
    assert_eq!((low.rim.side_power, low.rim.floor), (0.0, 0.0));
    // A lens of no curve draws no lens: its band is 0 too. A negative curve is no curve.
    for curve_px in [0.0, -4.0, f32::NEG_INFINITY] {
        let flat = kept(Glass {
            lens: GlassLens {
                band_px: 10.0,
                curve_px,
                blur_share: 0.4,
            },
            ..modelled(BAR)
        })
        .expect("kept");
        assert_eq!(
            flat.lens,
            GlassLens {
                band_px: 0.0,
                curve_px: 0.0,
                blur_share: 0.4,
            },
            "{curve_px}"
        );
    }
    // A rim term of no width draws nothing: its two levels are 0, so the shader divides by no 0.
    for width in [0.0, -1.0] {
        let rim = kept(Glass {
            rim: GlassRim {
                line_px: width,
                glow_px: width,
                ..RIM
            },
            ..modelled(BAR)
        })
        .expect("kept")
        .rim;
        assert_eq!((rim.line, rim.glow), ([0.0, 0.0], [0.0, 0.0]), "{width}");
        assert_eq!((rim.line_px, rim.glow_px), (0.0, 0.0));
    }
    // In range, each stays as it is.
    assert_eq!(kept(modelled(BAR)), Some(modelled(BAR)));
}

#[test]
fn reach_grows_by_bend_not_lens_bend() {
    // The reach: the visible part grown by the band B, cut to the bounds, grown by how far the two
    // reads reach. A clip keeps the bar's last 6 px, so the band reads under the part it
    // hides. B, not two curves L: Clear's B is less than 2 L, Regular's more.
    let bar = rect(0.0, 0.0, 300.0, 88.0);
    let clip = rect(294.0, -50.0, 100.0, 200.0);
    let at = |blur_px: f32, band_px: f32, curve_px: f32| Glass {
        blur_px,
        lens: GlassLens {
            band_px,
            curve_px,
            blur_share: 0.0,
        },
        ..modelled(bar)
    };
    let regular = at(24.0, 24.64, 8.6);
    let clear = at(2.0, 40.48, 28.16);
    let no_blur = at(0.0, 30.0, 10.0);
    let past_half = at(6.0, 100.0, 30.0);
    for (name, g, band) in [
        ("regular", regular, 24.64),
        ("clear", clear, 40.48),
        ("no blur", no_blur, 30.0),
        ("held to half of 88", past_half, 44.0),
    ] {
        let mut s = Scene::default();
        s.push_clip(clip);
        let got = edges(s.glass_reach(&g).expect("it shows"));
        let r = read_reach(&g);
        let read_x0 = (294.0_f32 - band).max(0.0);
        let want = [read_x0 - r, -r, 300.0 + r, 88.0 + r];
        // The left and top edges are the reach's own numbers; the right and bottom ones come back
        // through the rectangle's width and height, a rounding step away.
        assert_eq!(got[..2], want[..2], "{name}");
        for i in 2..4 {
            assert!(
                (got[i] - want[i]).abs() < 1e-3,
                "{name}: {got:?} against {want:?}"
            );
        }
    }
}

/// How far `g`'s read places are grown: as far as the wider of its two reads reaches, of those its mix
/// shows.
fn read_reach(g: &Glass) -> f32 {
    let sharp = if g.mix == [0.0; 2] { 0.0 } else { g.sharp_px };
    let blur = if g.mix == [1.0; 2] { 0.0 } else { g.blur_px };
    read_reach_px(sharp).max(read_reach_px(blur))
}

#[test]
fn reach_follows_both_reads() {
    // The numbers themselves, so a change of the reach is seen: a read of no blur reaches 3 px (a
    // texel's own footprint and the composite's filter), one of 5.228 px (rung 1) 14 px where its taps
    // would reach 17, one of 24 px 60 and one of 60 px 150 (two and a half sigmas), and none more than
    // the widest blur's taps.
    let bar = rect(700.0, 700.0, 100.0, 40.0);
    let at = |blur_px: f32, sharp_px: f32, mix: [f32; 2]| Glass {
        blur_px,
        sharp_px,
        mix,
        lens: lens_of(0.0),
        ..glass_at(bar)
    };
    for (g, want) in [
        (at(0.0, 2.0, [0.5, 0.5]), 3.0),
        (at(5.228, 1.0, [0.5, 0.5]), 14.0),
        (at(24.0, 1.0, [0.5, 0.5]), 60.0),
        (at(60.0, 1.0, [0.5, 0.5]), 150.0),
        // The sharp read is the wider one.
        (at(4.0, 24.0, [0.5, 0.0]), 60.0),
        // A read its mix shows nowhere reaches nothing.
        (at(4.0, 24.0, [0.0, 0.0]), 10.0),
        (at(60.0, 1.0, [1.0, 1.0]), 3.0),
        (at(256.0, 1.0, [0.5, 0.5]), 606.0),
    ] {
        let got = Scene::default().glass_reach(&g).expect("it shows");
        let what = format!("blur {}, sharp {}, {:?}", g.blur_px, g.sharp_px, g.mix);
        assert_eq!([got.x, got.y], [700.0 - want, 700.0 - want], "{what}");
        assert_eq!(want, read_reach(&g), "{what}");
    }
}
