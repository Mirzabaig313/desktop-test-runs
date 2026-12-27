use super::*;
use crate::color::{Rgba, to_linear_premul};
use crate::geometry::Rect;
use crate::test_support::{DISTINCT_CHANNELS, line, rect};
use crate::testing;

const R: Rect = rect(0.0, 0.0, 1.0, 1.0);
const C: Rgba = DISTINCT_CHANNELS;

fn quad_at(bounds: Rect) -> Quad {
    Quad {
        bounds,
        radii: [0.0; 4],
        fill: C,
        border_width: 0.0,
        border: C,
    }
}
fn shadow_at(bounds: Rect, blur: f32) -> Shadow {
    Shadow {
        bounds,
        radius: 1.0,
        blur,
        color: C,
    }
}
fn glyph_at(bounds: Rect) -> Glyph {
    Glyph {
        bounds,
        uv: R,
        color: C,
    }
}
fn color_glyph_at(bounds: Rect) -> ColorGlyph {
    ColorGlyph {
        bounds,
        uv: R,
        opacity: 255,
    }
}
/// An opaque picture of slot 3, generation 7, with rounded corners.
fn picture_at(bounds: Rect) -> Picture {
    Picture {
        bounds,
        uv: rect(0.0, 0.0, 16.0, 8.0),
        radii: [1.0, 2.0, 3.0, 4.0],
        opacity: 255,
        texture: TextureSlot::new(3),
        generation: 7,
        opaque: true,
        secret: false,
    }
}
fn quad() -> Quad {
    quad_at(R)
}
fn shadow() -> Shadow {
    shadow_at(R, 2.0)
}
/// A shadow of full alpha, which draws out to its whole 3 sigma (a fainter one is cut shorter).
fn full_shadow_at(bounds: Rect, blur: f32) -> Shadow {
    Shadow {
        color: Rgba(0, 0, 0, 255),
        ..shadow_at(bounds, blur)
    }
}
fn glyph() -> Glyph {
    glyph_at(R)
}
fn b(kind: Kind, s: u32, e: u32) -> Batch {
    Batch { kind, range: s..e }
}

#[test]
fn batches_order_shadow_quad_glyph_within_layer() {
    // Apart from each other, so nothing forces a new layer.
    let mut s = Scene::default();
    s.push_glyph(glyph_at(rect(0.0, 0.0, 1.0, 1.0)));
    s.push_quad(quad_at(rect(10.0, 0.0, 1.0, 1.0)));
    s.push_shadow(shadow_at(rect(20.0, 0.0, 1.0, 1.0), 1.0));
    assert_eq!(
        s.batches(),
        [
            b(Kind::Shadow, 0, 1),
            b(Kind::Quad, 0, 1),
            b(Kind::Glyph, 0, 1)
        ]
    );
}

#[test]
fn layers_keep_push_order() {
    let mut s = Scene::default();
    s.push_quad(quad());
    s.push_quad(quad());
    s.new_layer();
    s.push_shadow(shadow());
    s.push_quad(quad());
    assert_eq!(
        s.batches(),
        [
            b(Kind::Quad, 0, 2),
            b(Kind::Shadow, 0, 1),
            b(Kind::Quad, 2, 3)
        ]
    );
}

#[test]
fn empty_scene_has_no_batches() {
    assert!(Scene::default().batches().is_empty());
    assert!(Scene::default().is_empty());
}

#[test]
fn clear_resets_everything() {
    let mut s = Scene::default();
    s.push_clip(rect(0.0, 0.0, 5.0, 5.0));
    s.push_quad(quad());
    s.new_layer();
    s.push_quad(quad());
    s.push_glyph(glyph());
    s.clear();
    assert!(s.is_empty());
    assert_eq!(s.clip(), NO_CLIP, "clear drops the clip stack");
    // The glyph's bounds are forgotten too: a quad on the same spot joins the first layer.
    s.push_quad(quad());
    assert_eq!(s.batches(), [b(Kind::Quad, 0, 1)]);
    assert_eq!(testing::instances(&s).quads[0].clip, NO_CLIP.to_array());
}

#[test]
fn clear_keeps_capacity() {
    let mut s = Scene::default();
    for i in 0..64 {
        let r = rect(0.0, i as f32 * 10.0, 5.0, 5.0);
        s.push_clip(r);
        s.push_shadow(shadow_at(r, 1.0));
        s.push_glyph(glyph_at(r));
        s.push_color_glyph(color_glyph_at(r));
        s.push_picture(picture_at(r));
        s.push_glass(crate::test_support::glass_at(r));
        s.push_line(Line {
            from: [r.x, r.y],
            to: [r.x + r.w, r.y],
            width: 1.0,
            color: C,
        });
        // Over the glyphs: a new layer per row.
        s.push_quad(quad_at(r));
        s.pop_clip();
    }
    let before = s.capacities();
    assert!(before[..8].iter().all(|&c| c >= 64), "{before:?}");
    assert!(before[8] > 0);
    s.clear();
    assert_eq!(s.capacities(), before);
}

#[test]
fn empty_layers_produce_no_batches() {
    let mut s = Scene::default();
    s.new_layer();
    s.new_layer();
    s.push_glyph(glyph());
    s.new_layer();
    assert_eq!(s.batches(), [b(Kind::Glyph, 0, 1)]);
}

#[test]
fn batches_into_matches_batches_and_keeps_the_vec() {
    let mut s = Scene::default();
    s.push_glyph(glyph_at(rect(0.0, 0.0, 10.0, 10.0)));
    s.push_quad(quad_at(rect(5.0, 5.0, 10.0, 10.0)));
    s.new_layer();
    s.push_shadow(shadow());
    let mut out = vec![b(Kind::ColorGlyph, 9, 10); 8];
    let capacity = out.capacity();
    s.batches_into(&mut out);
    assert_eq!(out, s.batches(), "earlier contents are dropped");
    assert_eq!(out.capacity(), capacity);
    Scene::default().batches_into(&mut out);
    assert!(out.is_empty());
}

#[test]
fn scene_is_send() {
    fn assert_send<T: Send>() {}
    assert_send::<Scene>();
}

#[test]
fn clip_stack_intersects_and_pops() {
    let mut s = Scene::default();
    assert_eq!(s.clip(), NO_CLIP);
    s.push_clip(rect(0.0, 0.0, 100.0, 50.0));
    assert_eq!(s.clip(), rect(0.0, 0.0, 100.0, 50.0));
    s.push_clip(rect(50.0, 10.0, 100.0, 100.0));
    assert_eq!(s.clip(), rect(50.0, 10.0, 50.0, 40.0));
    // Disjoint: an empty clip, which draws nothing.
    s.push_clip(rect(500.0, 500.0, 10.0, 10.0));
    let empty = s.clip();
    assert_eq!((empty.w, empty.h), (0.0, 0.0));
    s.pop_clip();
    assert_eq!(s.clip(), rect(50.0, 10.0, 50.0, 40.0));
    s.pop_clip();
    assert_eq!(s.clip(), rect(0.0, 0.0, 100.0, 50.0));
    s.pop_clip();
    assert_eq!(s.clip(), NO_CLIP);
    // Popping an empty stack is a no-op.
    s.pop_clip();
    assert_eq!(s.clip(), NO_CLIP);
}

#[test]
fn clip_ignores_nan_without_panicking() {
    let mut s = Scene::default();
    s.push_clip(rect(f32::NAN, 0.0, f32::INFINITY, f32::NAN));
    s.push_quad(quad_at(rect(f32::NAN, f32::NAN, 1.0, 1.0)));
    s.push_glyph(glyph());
    s.pop_clip();
    // NaN bounds cover nothing, so that quad is culled; the glyph is inside the clip.
    let i = testing::instances(&s);
    assert_eq!((i.quads.len(), i.glyphs.len()), (0, 1));
}

#[test]
fn primitives_carry_the_current_clip() {
    let a = rect(0.0, 0.0, 100.0, 100.0);
    let inner = rect(10.0, 10.0, 20.0, 20.0);
    let mut s = Scene::default();
    s.push_quad(quad());
    s.push_clip(a);
    s.push_shadow(full_shadow_at(R, 2.0));
    s.push_quad(quad());
    s.push_clip(inner);
    s.push_glyph(glyph_at(rect(15.0, 15.0, 1.0, 1.0)));
    s.pop_clip();
    s.push_glyph(glyph());
    s.pop_clip();
    s.push_shadow(full_shadow_at(R, 2.0));
    let i = testing::instances(&s);
    assert_eq!(i.quads[0].clip, NO_CLIP.to_array());
    assert_eq!(i.shadows[0].clip, a.to_array());
    assert_eq!(i.quads[1].clip, a.to_array());
    assert_eq!(i.glyphs[0].clip, inner.to_array());
    assert_eq!(i.glyphs[1].clip, a.to_array());
    assert_eq!(i.shadows[1].clip, NO_CLIP.to_array());
}

/// A card at row `row`: shadow, quad, then two glyphs inside it.
fn push_card(s: &mut Scene, row: f32) {
    let card = rect(10.0, row * 100.0, 200.0, 80.0);
    s.push_shadow(shadow_at(rect(card.x, card.y + 2.0, card.w, card.h), 4.0));
    s.push_quad(quad_at(card));
    s.push_glyph(glyph_at(rect(20.0, card.y + 10.0, 8.0, 12.0)));
    s.push_glyph(glyph_at(rect(30.0, card.y + 10.0, 8.0, 12.0)));
}

#[test]
fn non_overlapping_cards_share_a_layer() {
    let mut s = Scene::default();
    for row in 0..10 {
        push_card(&mut s, row as f32);
    }
    assert_eq!(
        s.batches(),
        [
            b(Kind::Shadow, 0, 10),
            b(Kind::Quad, 0, 10),
            b(Kind::Glyph, 0, 20)
        ]
    );
}

#[test]
fn overlapping_text_then_quad_starts_a_layer() {
    let mut s = Scene::default();
    s.push_glyph(glyph_at(rect(0.0, 0.0, 10.0, 10.0)));
    // Elsewhere: joins the layer.
    s.push_quad(quad_at(rect(50.0, 0.0, 10.0, 10.0)));
    assert_eq!(s.batches(), [b(Kind::Quad, 0, 1), b(Kind::Glyph, 0, 1)]);
    // On top of the glyph: must draw after it.
    s.push_quad(quad_at(rect(5.0, 5.0, 10.0, 10.0)));
    assert_eq!(
        s.batches(),
        [
            b(Kind::Quad, 0, 1),
            b(Kind::Glyph, 0, 1),
            b(Kind::Quad, 1, 2)
        ]
    );
}

#[test]
fn a_shadow_with_a_nan_blur_or_radius_is_dropped() {
    // WGSL leaves NaN undefined, so the shader could not draw it any one way.
    let mut s = Scene::default();
    s.push_shadow(shadow_at(rect(0.0, 0.0, 4.0, 4.0), f32::NAN));
    assert_eq!(s.instance_counts(), [0; 7]);
    s.push_shadow(Shadow {
        radius: f32::NAN,
        ..shadow_at(rect(0.0, 0.0, 4.0, 4.0), 1.0)
    });
    assert_eq!(s.instance_counts(), [0; 7], "a NaN radius");
    // An infinite blur's extent has a NaN far edge (-inf + inf): dropped as well.
    s.push_shadow(shadow_at(rect(0.0, 0.0, 4.0, 4.0), f32::INFINITY));
    assert_eq!(s.instance_counts(), [0; 7]);
    // A negative blur is kept: a hard edge, as blur 0.
    s.push_shadow(shadow_at(rect(0.0, 0.0, 4.0, 4.0), -1.0));
    assert_eq!(s.instance_counts(), [1, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn a_quad_with_a_nan_radius_or_border_width_is_dropped() {
    let mut s = Scene::default();
    for i in 0..4 {
        let mut radii = [2.0; 4];
        radii[i] = f32::NAN;
        s.push_quad(Quad {
            radii,
            ..quad_at(rect(0.0, 0.0, 10.0, 10.0))
        });
        assert_eq!(s.instance_counts(), [0; 7], "NaN radius {i}");
    }
    s.push_quad(Quad {
        border_width: f32::NAN,
        ..quad_at(rect(0.0, 0.0, 10.0, 10.0))
    });
    assert_eq!(s.instance_counts(), [0; 7], "NaN border width");
    // Infinite and negative values are numbers: kept.
    s.push_quad(Quad {
        radii: [f32::INFINITY, -1.0, 0.0, 0.0],
        border_width: f32::INFINITY,
        ..quad_at(rect(0.0, 0.0, 10.0, 10.0))
    });
    assert_eq!(s.instance_counts(), [0, 0, 1, 0, 0, 0, 0]);
}

#[test]
fn shadow_blur_counts_as_overlap() {
    let mut s = Scene::default();
    s.push_quad(quad_at(rect(0.0, 0.0, 10.0, 10.0)));
    // 5 px away, but 3 sigma of a 2 px blur reaches 6 px past the bounds.
    s.push_shadow(full_shadow_at(rect(15.0, 0.0, 10.0, 10.0), 2.0));
    assert_eq!(s.batches(), [b(Kind::Quad, 0, 1), b(Kind::Shadow, 0, 1)]);
}

#[test]
fn overlap_hidden_by_the_clip_shares_a_layer() {
    let mut s = Scene::default();
    s.push_glyph(glyph_at(rect(0.0, 0.0, 10.0, 10.0)));
    // The quad's bounds cover the glyph, but its clip keeps it to x >= 20.
    s.push_clip(rect(20.0, 0.0, 100.0, 100.0));
    s.push_quad(quad_at(rect(0.0, 0.0, 50.0, 10.0)));
    s.pop_clip();
    assert_eq!(s.batches(), [b(Kind::Quad, 0, 1), b(Kind::Glyph, 0, 1)]);
    // A fully clipped-away quad is dropped: no instance, no layer.
    s.push_clip(rect(500.0, 500.0, 1.0, 1.0));
    s.push_quad(quad_at(rect(0.0, 0.0, 10.0, 10.0)));
    s.pop_clip();
    assert_eq!(s.batches(), [b(Kind::Quad, 0, 1), b(Kind::Glyph, 0, 1)]);
}

#[test]
fn primitives_outside_the_clip_are_culled() {
    let mut s = Scene::default();
    s.push_quad(quad());
    s.push_shadow(shadow());
    s.push_glyph(glyph());
    let counts = |s: &Scene| {
        let i = testing::instances(s);
        (i.shadows.len(), i.quads.len(), i.glyphs.len())
    };
    assert_eq!(counts(&s), (1, 1, 1));
    s.push_clip(rect(100.0, 100.0, 50.0, 50.0));
    s.push_quad(quad_at(rect(0.0, 0.0, 10.0, 10.0)));
    s.push_shadow(shadow_at(rect(0.0, 0.0, 10.0, 10.0), 2.0));
    s.push_glyph(glyph_at(rect(0.0, 0.0, 10.0, 10.0)));
    // Touching the clip's edge is still outside it.
    s.push_quad(quad_at(rect(90.0, 100.0, 10.0, 10.0)));
    assert_eq!(counts(&s), (1, 1, 1));
    // One pixel inside is kept.
    s.push_quad(quad_at(rect(91.0, 100.0, 10.0, 10.0)));
    s.pop_clip();
    assert_eq!(counts(&s), (1, 2, 1));
}

#[test]
fn negative_sizes_keep_painters_order() {
    // A glyph drawn leftwards and upwards from (10, 10) covers (0, 0)..(10, 10).
    let flipped = rect(10.0, 10.0, -10.0, -10.0);
    let mut s = Scene::default();
    s.push_glyph(glyph_at(flipped));
    // On top of it: must draw after it, so it starts a layer.
    s.push_quad(quad_at(rect(5.0, 5.0, 10.0, 10.0)));
    assert_eq!(s.batches(), [b(Kind::Glyph, 0, 1), b(Kind::Quad, 0, 1)]);

    // The other way round: a flipped quad over an earlier glyph.
    let mut s = Scene::default();
    s.push_glyph(glyph_at(rect(0.0, 0.0, 10.0, 10.0)));
    s.push_quad(quad_at(flipped));
    assert_eq!(s.batches(), [b(Kind::Glyph, 0, 1), b(Kind::Quad, 0, 1)]);
}

/// The order primitives reach the screen: layer by layer, each batch in index order.
fn draw_order(s: &Scene) -> Vec<(Kind, u32)> {
    s.batches()
        .into_iter()
        .flat_map(|batch| batch.range.map(move |i| (batch.kind, i)))
        .collect()
}

/// Pushes record (kind, index, drawn extent) so the test can check painter's order.
#[derive(Default)]
struct Log {
    pushed: Vec<(Kind, u32, Rect)>,
    counts: [u32; INSTANCE_KINDS],
}

impl Log {
    fn note(&mut self, kind: Kind, extent: Rect) {
        let n = &mut self.counts[kind_index(kind)];
        self.pushed.push((kind, *n, extent));
        *n += 1;
    }
    fn shadow(&mut self, s: &mut Scene, bounds: Rect, blur: f32) {
        let spread = 3.0 * blur;
        self.note(
            Kind::Shadow,
            rect(
                bounds.x - spread,
                bounds.y - spread,
                bounds.w + 2.0 * spread,
                bounds.h + 2.0 * spread,
            ),
        );
        s.push_shadow(shadow_at(bounds, blur));
    }
    fn quad(&mut self, s: &mut Scene, bounds: Rect) {
        self.note(Kind::Quad, bounds);
        s.push_quad(quad_at(bounds));
    }
    fn text(&mut self, s: &mut Scene, x: f32, y: f32, glyphs: u32) {
        for g in 0..glyphs {
            let bounds = rect(x + g as f32 * 9.0, y, 8.0, 12.0);
            self.note(Kind::Glyph, bounds);
            s.push_glyph(glyph_at(bounds));
        }
    }
    fn emoji(&mut self, s: &mut Scene, bounds: Rect) {
        self.note(Kind::ColorGlyph, bounds);
        s.push_color_glyph(color_glyph_at(bounds));
    }
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// Every pair of overlapping primitives reaches the screen in push order.
fn assert_painters_order(s: &Scene, log: &Log) {
    let drawn = draw_order(s);
    assert_eq!(drawn.len(), log.pushed.len());
    let pos = |kind: Kind, i: u32| {
        drawn
            .iter()
            .position(|&d| d == (kind, i))
            .expect("every primitive is drawn")
    };
    for (a, &(ka, ia, ra)) in log.pushed.iter().enumerate() {
        for &(kb, ib, rb) in &log.pushed[a + 1..] {
            if overlaps(ra, rb) {
                assert!(
                    pos(ka, ia) < pos(kb, ib),
                    "{ka:?} {ia} must draw before {kb:?} {ib}"
                );
            }
        }
    }
}

#[test]
fn gallery_like_tree_keeps_painters_order() {
    let mut s = Scene::default();
    let mut log = Log::default();
    // Screen background, header text.
    log.quad(&mut s, rect(0.0, 0.0, 1080.0, 2400.0));
    log.text(&mut s, 40.0, 140.0, 8);
    // Two cards, each: shadow, quad, title, a button on the card and its label.
    for top in [300.0, 900.0] {
        let card = rect(40.0, top, 1000.0, 500.0);
        log.shadow(&mut s, rect(card.x, card.y + 6.0, card.w, card.h), 8.0);
        log.quad(&mut s, card);
        log.text(&mut s, 80.0, top + 40.0, 10);
        log.quad(&mut s, rect(80.0, top + 300.0, 300.0, 120.0));
        log.text(&mut s, 120.0, top + 340.0, 5);
    }
    // A footer line of text on the background.
    log.text(&mut s, 40.0, 2300.0, 12);
    assert_painters_order(&s, &log);
    // The first card's shadow lies over the background quad, so it starts a layer; after
    // that nothing lands under a later kind, so everything else joins it. Splitting on every
    // kind step, as paint did before, took five layers.
    assert_eq!(
        s.batches(),
        [
            b(Kind::Quad, 0, 1),
            b(Kind::Glyph, 0, 8),
            b(Kind::Shadow, 0, 2),
            b(Kind::Quad, 1, 5),
            b(Kind::Glyph, 8, 50),
        ]
    );
}

#[test]
fn color_glyphs_draw_after_grey_ones_in_layer() {
    let mut s = Scene::default();
    // A line "a 😀 b": grey, color, grey, side by side.
    s.push_glyph(glyph_at(rect(0.0, 0.0, 8.0, 12.0)));
    s.push_color_glyph(color_glyph_at(rect(9.0, 0.0, 12.0, 12.0)));
    s.push_glyph(glyph_at(rect(22.0, 0.0, 8.0, 12.0)));
    s.push_quad(quad_at(rect(0.0, 50.0, 10.0, 10.0)));
    assert_eq!(
        s.batches(),
        [
            b(Kind::Quad, 0, 1),
            b(Kind::Glyph, 0, 2),
            b(Kind::ColorGlyph, 0, 1)
        ]
    );
    assert!(!s.is_empty());
    let i = testing::instances(&s);
    assert_eq!(i.color_glyphs.len(), 1);
    s.clear();
    assert!(s.is_empty());
}

#[test]
fn color_glyphs_keep_painters_order() {
    let mut s = Scene::default();
    let mut log = Log::default();
    log.quad(&mut s, rect(0.0, 0.0, 400.0, 400.0));
    log.text(&mut s, 10.0, 10.0, 3);
    log.emoji(&mut s, rect(40.0, 10.0, 12.0, 12.0));
    // A selection highlight over the emoji, then a grey mark over it.
    log.quad(&mut s, rect(38.0, 8.0, 16.0, 16.0));
    log.emoji(&mut s, rect(100.0, 10.0, 12.0, 12.0));
    log.text(&mut s, 104.0, 10.0, 1);
    // Clipped away: dropped, no layer.
    s.push_clip(rect(500.0, 500.0, 1.0, 1.0));
    s.push_color_glyph(color_glyph_at(rect(0.0, 0.0, 10.0, 10.0)));
    s.pop_clip();
    assert_painters_order(&s, &log);
    assert_eq!(
        s.batches(),
        [
            b(Kind::Quad, 0, 1),
            b(Kind::Glyph, 0, 3),
            b(Kind::ColorGlyph, 0, 1),
            b(Kind::Quad, 1, 2),
            b(Kind::ColorGlyph, 1, 2),
            b(Kind::Glyph, 3, 4),
        ]
    );
}

#[test]
fn a_line_is_batched_in_scene_order() {
    let mut s = Scene::default();
    s.push_quad(quad_at(rect(0.0, 0.0, 100.0, 100.0)));
    // Across the first quad: draws after it, in the same layer.
    s.push_line(line([10.0, 10.0], [90.0, 90.0], 2.0));
    // Over the line: a quad pushed later must draw above it.
    s.push_quad(quad_at(rect(40.0, 40.0, 20.0, 20.0)));
    assert_eq!(
        s.batches(),
        [
            b(Kind::Quad, 0, 1),
            b(Kind::Line, 0, 1),
            b(Kind::Quad, 1, 2)
        ]
    );
    // Lines draw after quads and before glyphs inside a layer.
    let mut s = Scene::default();
    s.push_glyph(glyph_at(rect(0.0, 0.0, 8.0, 12.0)));
    s.push_line(line([50.0, 0.0], [60.0, 0.0], 1.0));
    s.push_quad(quad_at(rect(100.0, 0.0, 10.0, 10.0)));
    assert_eq!(
        s.batches(),
        [
            b(Kind::Quad, 0, 1),
            b(Kind::Line, 0, 1),
            b(Kind::Glyph, 0, 1)
        ]
    );
    assert!(!s.is_empty());
    s.clear();
    assert!(s.is_empty());
}

#[test]
fn a_line_respects_the_clip() {
    let clip = rect(0.0, 0.0, 50.0, 50.0);
    let mut s = Scene::default();
    s.push_clip(clip);
    // Partly inside: kept, with the clip.
    s.push_line(line([10.0, 10.0], [200.0, 10.0], 4.0));
    // Wholly outside, feather included: dropped.
    s.push_line(line([100.0, 100.0], [200.0, 200.0], 4.0));
    s.pop_clip();
    s.push_line(line([100.0, 100.0], [200.0, 200.0], 4.0));
    let i = testing::instances(&s);
    assert_eq!(i.lines.len(), 2);
    assert_eq!(i.lines[0].clip, clip.to_array());
    assert_eq!(i.lines[1].clip, NO_CLIP.to_array());
    // A 4 px line whose cap starts 1.5 px right of the clip: its cap edge and feather reach
    // the last column inside it (pixel centre 49.5 lies on the edge, half covered), so it
    // is kept; 2 px further right nothing of it is inside, so it is dropped.
    let mut s = Scene::default();
    s.push_clip(clip);
    s.push_line(line([51.5, 10.0], [60.0, 10.0], 4.0));
    s.push_line(line([53.5, 10.0], [60.0, 10.0], 4.0));
    s.pop_clip();
    assert_eq!(testing::instances(&s).lines.len(), 1);
    assert_eq!(testing::instances(&s).lines[0].points[0], 51.5);
}

#[test]
fn bad_lines_are_dropped() {
    let mut s = Scene::default();
    s.push_line(line([f32::NAN, 0.0], [10.0, 10.0], 2.0));
    s.push_line(line([0.0, 0.0], [10.0, f32::INFINITY], 2.0));
    s.push_line(line([0.0, 0.0], [10.0, 10.0], f32::INFINITY));
    s.push_line(line([0.0, 0.0], [10.0, 10.0], f32::NAN));
    s.push_line(line([0.0, 0.0], [10.0, 10.0], 0.0));
    s.push_line(line([0.0, 0.0], [10.0, 10.0], -1.0));
    s.push_line(Line {
        color: Rgba(255, 255, 255, 0),
        ..line([0.0, 0.0], [10.0, 10.0], 2.0)
    });
    assert_eq!(testing::instances(&s).lines.len(), 0);
    assert!(s.is_empty());
    assert!(s.batches().is_empty());
}

#[test]
fn a_zero_length_line_is_kept() {
    let mut s = Scene::default();
    s.push_line(line([5.0, 5.0], [5.0, 5.0], 3.0));
    let i = testing::instances(&s);
    assert_eq!(i.lines.len(), 1);
    assert_eq!(i.lines[0].points, [5.0, 5.0, 5.0, 5.0]);
    // A dot of diameter `width`.
    assert_eq!(i.lines[0].half_width, 1.5);
    assert_eq!(s.batches(), [b(Kind::Line, 0, 1)]);
}

#[test]
fn width_is_clamped() {
    let mut s = Scene::default();
    s.push_line(line([0.0, 0.0], [10.0, 0.0], 1e6));
    s.push_line(line([0.0, 0.0], [10.0, 0.0], MAX_LINE_WIDTH_PX));
    s.push_line(line([0.0, 0.0], [10.0, 0.0], 0.25));
    let i = testing::instances(&s);
    assert_eq!(MAX_LINE_WIDTH_PX, 4096.0);
    assert_eq!(i.lines[0].half_width, 2048.0);
    assert_eq!(i.lines[1].half_width, 2048.0);
    // Thinner than a pixel: drawn 1 px wide, its colour scaled by its width.
    assert_eq!(i.lines[2].half_width, 0.5);
    assert_eq!(i.lines[2].color, to_linear_premul(C).map(|c| c * 0.25));
    assert_eq!(i.lines[0].color, to_linear_premul(C));
}

fn assert_close(got: f32, want: f32) {
    assert!((got - want).abs() < 1e-3, "{got} != {want}");
}

#[test]
fn very_long_line_is_cut_to_grown_clip() {
    let clip = rect(0.0, 0.0, 1000.0, 1000.0);
    // Half the width plus the feather pad.
    let grow = 2.0 + LINE_FEATHER_PAD;
    let mut s = Scene::default();
    s.push_clip(clip);
    s.push_line(line([-1e9, 100.0], [1e9, 100.0], 4.0));
    s.pop_clip();
    let p = testing::instances(&s).lines[0].points;
    assert_close(p[0], -grow);
    assert_close(p[2], 1000.0 + grow);
    assert_eq!((p[1], p[3]), (100.0, 100.0));
    assert_eq!(s.batches(), [b(Kind::Line, 0, 1)]);

    // One end inside: that end, and so its round cap, is kept exactly.
    let mut s = Scene::default();
    s.push_clip(clip);
    s.push_line(line([500.25, 100.0], [100.0, 1e9], 4.0));
    s.pop_clip();
    let p = testing::instances(&s).lines[0].points;
    assert_eq!((p[0], p[1]), (500.25, 100.0));
    assert_close(p[3], 1000.0 + grow);
    // Still on the original line: x where it crosses y = 1000 + grow.
    let x = 500.25 + f64::from(1000.0 + grow - 100.0) * (100.0 - 500.25) / (1e9 - 100.0);
    assert_close(p[2], x as f32);

    // Diagonal, through a corner region.
    let mut s = Scene::default();
    s.push_clip(clip);
    s.push_line(line([-1e9, -1e9], [1e9, 1e9], 4.0));
    s.pop_clip();
    let p = testing::instances(&s).lines[0].points;
    for (got, want) in p
        .into_iter()
        .zip([-grow, -grow, 1000.0 + grow, 1000.0 + grow])
    {
        assert_close(got, want);
    }

    // With no clip pushed the line is cut to the drawable space, so far-away endpoints do
    // not cost precision near the screen.
    let mut s = Scene::default();
    s.push_line(line([-1e9, 5.0], [1e9, 5.0], 4.0));
    let p = testing::instances(&s).lines[0].points;
    assert_close(p[0], -LINE_SPACE - grow);
    assert_close(p[2], LINE_SPACE + grow);
}

/// Pushes `l` under `clip` and returns its stored endpoints, if it is kept.
fn stored(clip: Rect, l: Line) -> Option<[f32; 4]> {
    let mut s = Scene::default();
    s.push_clip(clip);
    s.push_line(l);
    testing::instances(&s).lines.first().map(|i| i.points)
}

fn assert_within(got: f32, want: f32, tol: f32) {
    assert!((got - want).abs() <= tol, "{got} != {want} (within {tol})");
}

#[test]
fn lines_near_f32_max_are_cut_to_the_clip_exactly() {
    let m = f32::MAX;
    // 2 px wide: the box is the clip grown by 1 + the pad.
    let grow = 1.0 + LINE_FEATHER_PAD;

    // Horizontal, across a 1,000 px clip: it runs from edge to edge, at y = 100.
    let p = stored(
        rect(0.0, 0.0, 1000.0, 1000.0),
        line([-m, 100.0], [m, 100.0], 2.0),
    )
    .expect("kept");
    assert_within(p[0], -grow, 0.01);
    assert_within(p[2], 1000.0 + grow, 0.01);
    assert_eq!((p[1], p[3]), (100.0, 100.0));

    // The full diagonals through a clip around the origin: each end on the box's
    // boundary, on y = x or y = -x, and the two ends apart.
    let clip = rect(-500.0, -500.0, 1000.0, 1000.0);
    let edge = 500.0 + grow;
    for (l, sign) in [
        (line([-m, -m], [m, m], 2.0), 1.0_f32),
        (line([-m, m], [m, -m], 2.0), -1.0),
    ] {
        let p = stored(clip, l).expect("kept");
        for end in [[p[0], p[1]], [p[2], p[3]]] {
            assert_within(end[0].abs().max(end[1].abs()), edge, 0.01);
            assert_within(end[1], sign * end[0], 0.01);
        }
        assert_within(p[0], -edge, 0.01);
        assert_within(p[2], edge, 0.01);
    }

    // Steep: huge y, small dx. The line is x = 4 + y / f32::MAX, which is 4 near the clip.
    let p = stored(
        rect(0.0, 0.0, 1000.0, 1000.0),
        line([3.0, -m], [5.0, m], 2.0),
    )
    .expect("kept");
    assert_within(p[0], 4.0, 0.01);
    assert_within(p[2], 4.0, 0.01);
    assert_within(p[1], -grow, 0.01);
    assert_within(p[3], 1000.0 + grow, 0.01);

    // One end huge, one inside: the inside end is kept bit for bit.
    let p = stored(
        rect(0.0, 0.0, 1000.0, 1000.0),
        line([250.5, 300.25], [m, -m], 2.0),
    )
    .expect("kept");
    assert_eq!((p[0], p[1]), (250.5, 300.25));
    // On the line through (250.5, 300.25) with slope -1 (to f64 precision at MAX).
    assert_within(p[2] + p[3], 250.5 + 300.25, 0.01);
    assert_within(p[3], -grow, 0.01);
}

/// A Liang–Barsky cut in f64: right for coordinates up to about 1e12, where
/// its rounding stays far below a pixel. The reference for the property test.
fn reference_cut(from: [f32; 2], to: [f32; 2], b: [f64; 4]) -> Option<(f64, f64)> {
    let (x, y) = (f64::from(from[0]), f64::from(from[1]));
    let (dx, dy) = (f64::from(to[0]) - x, f64::from(to[1]) - y);
    let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
    for (p, q) in [
        (-dx, x - b[0]),
        (dx, b[2] - x),
        (-dy, y - b[1]),
        (dy, b[3] - y),
    ] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else if p < 0.0 {
            t0 = t0.max(q / p);
        } else {
            t1 = t1.min(q / p);
        }
    }
    (t0 <= t1).then_some((t0, t1))
}

/// A coordinate from `next`: near the clips when `small`, else of any size up to
/// 10^`max_exp` and either sign, clamped to the `f32` range.
fn random_coord(next: &mut impl FnMut() -> f64, max_exp: f64, small: bool) -> f32 {
    let magnitude = if small {
        next() * 1200.0 - 100.0
    } else {
        10f64.powf(next() * max_exp) * if next() < 0.5 { -1.0 } else { 1.0 }
    };
    magnitude.clamp(-f64::from(f32::MAX), f64::from(f32::MAX)) as f32
}

/// True when a coordinate of `from` or `to` is past 2^36 px, where f64 cannot check the cut.
fn is_huge(from: [f32; 2], to: [f32; 2]) -> bool {
    let biggest = from
        .iter()
        .chain(&to)
        .map(|v| f64::from(v.abs()))
        .fold(0.0, f64::max);
    biggest > 2f64.powi(36)
}

/// A fixed-seed LCG: the same few hundred cases every run. Each call gives a value in 0..1.
fn fixed_seed_lcg() -> impl FnMut() -> f64 {
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    move || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// `clip` grown by a `width` line's half width and feather, as [x0, y0, x1, y1].
fn grown_box(clip: Rect, width: f32) -> [f64; 4] {
    let grow = f64::from(line_half_width(width) + LINE_FEATHER_PAD);
    [
        f64::from(clip.x) - grow,
        f64::from(clip.y) - grow,
        f64::from(clip.x + clip.w) + grow,
        f64::from(clip.y + clip.h) + grow,
    ]
}

/// The stored line `p` has both ends on `l`'s line `[la, lb, lc]`, the length of the visible
/// `chord`, and runs the same way as `l`.
fn check_on_the_chord(case: usize, l: &Line, p: [f32; 4], chord: f64, [la, lb, lc]: [f64; 3]) {
    let n = la.hypot(lb);
    for end in [[p[0], p[1]], [p[2], p[3]]] {
        let [x, y] = end.map(f64::from);
        let off = (la * x + lb * y + lc).abs() / n;
        assert!(
            off <= 0.01,
            "case {case}: {l:?} -> {p:?}, {off} px off the line"
        );
    }
    let stored_len = f64::from(p[2] - p[0]).hypot(f64::from(p[3] - p[1]));
    assert!(
        (stored_len - chord).abs() <= 0.02,
        "case {case}: {l:?} -> {p:?} is {stored_len} px long, chord {chord}"
    );
    // Not reversed: it runs the same way as the original.
    let along = f64::from(p[2] - p[0]) * lb - f64::from(p[3] - p[1]) * la;
    assert!(along >= 0.0, "case {case}: {l:?} -> {p:?} runs backwards");
}

/// Every coordinate of the stored line `p` is finite and inside the box `b`.
fn check_in_the_box(case: usize, l: &Line, p: [f32; 4], b: [f64; 4]) {
    for (i, v) in p.into_iter().enumerate() {
        assert!(v.is_finite(), "case {case}: {l:?} -> {p:?}");
        let (lo, hi) = if i % 2 == 0 {
            (b[0], b[2])
        } else {
            (b[1], b[3])
        };
        assert!(
            (lo - 0.01..=hi + 0.01).contains(&f64::from(v)),
            "case {case}: {l:?} -> {p:?} leaves the box"
        );
    }
}

/// What was stored for `l` (`got`), which runs `from`..`to`, agrees with `reference_cut` over
/// the box `b`.
fn check_against_the_reference(
    case: usize,
    l: &Line,
    got: Option<[f32; 4]>,
    from: [f32; 2],
    to: [f32; 2],
    b: [f64; 4],
) {
    let (x0, y0) = (f64::from(from[0]), f64::from(from[1]));
    let (dx, dy) = (f64::from(to[0]) - x0, f64::from(to[1]) - y0);
    let len = dx.hypot(dy);
    match (got, reference_cut(from, to, b)) {
        (Some(p), _) => {
            // Both ends on the original line.
            for end in [[p[0], p[1]], [p[2], p[3]]] {
                let off = ((f64::from(end[0]) - x0) * dy - (f64::from(end[1]) - y0) * dx) / len;
                assert!(off.abs() <= 0.01, "case {case}: {l:?} -> {p:?}, off {off}");
            }
        }
        // Dropped: the reference must agree, unless the segment only grazes the box.
        (None, Some((t0, t1))) => assert!(
            (t1 - t0) * len < 0.01,
            "case {case}: {l:?} crosses the box for {} px but was dropped",
            (t1 - t0) * len
        ),
        (None, None) => {}
    }
}

#[test]
fn huge_random_lines_are_cut_onto_themselves() {
    let mut next = fixed_seed_lcg();
    let clips = [
        rect(0.0, 0.0, 1000.0, 1000.0),
        rect(-500.0, -500.0, 1000.0, 1000.0),
        rect(100.0, 2000.0, 50.0, 3000.0),
    ];
    let mut checked_against_reference = 0;
    let mut kept = 0;
    let (mut huge_checked, mut huge_crossing) = (0, 0);
    for case in 0..600 {
        // Half the cases stay within 2^36 px, where f64 can check the result.
        let max_exp = if case % 2 == 0 { 38.5 } else { 10.8 };
        let mut coord = |small: bool| random_coord(&mut next, max_exp, small);
        // A third of the lines have one end near the clip.
        let near = case % 3 == 0;
        let from = [coord(near), coord(near)];
        let to = [coord(false), coord(false)];
        let width = [1.0, 3.5, 40.0][case % 3];
        let clip = clips[case % clips.len()];
        let l = line(from, to, width);
        let b = grown_box(clip, width);
        let got = stored(clip, l);
        // Every case, huge or not: ends on the original line, the visible chord kept whole.
        let (chord, [la, lb, lc]) = line_chord(from, to, b);
        let huge = is_huge(from, to);
        huge_checked += usize::from(huge);
        if chord > 1.0 {
            huge_crossing += usize::from(huge);
            let p = got.unwrap_or_else(|| {
                panic!("case {case}: {l:?} crosses the box for {chord} px but was dropped")
            });
            assert!(
                (p[0], p[1]) != (p[2], p[3]),
                "case {case}: {l:?} -> {p:?} is a dot, chord {chord}"
            );
        }
        if let Some(p) = got {
            check_on_the_chord(case, &l, p, chord, [la, lb, lc]);
        }
        if let Some(p) = got {
            kept += 1;
            check_in_the_box(case, &l, p, b);
        }
        if huge {
            continue;
        }
        checked_against_reference += 1;
        check_against_the_reference(case, &l, got, from, to, b);
    }
    assert!(
        checked_against_reference > 200,
        "{checked_against_reference}"
    );
    assert!(kept > 50, "{kept} kept");
    assert!(huge_checked > 200, "{huge_checked} huge cases");
    assert!(
        huge_crossing > 20,
        "{huge_crossing} huge cases cross the box"
    );
}

/// The length of the part of `from`..`to` inside `b` ([x0, y0, x1, y1]), and the line as
/// `[a, b, c]` of `a x + b y + c = 0`. Worked from the line's foot point (its nearest point
/// to the origin), which f64 places accurately however far away the endpoints are; a
/// different construction from `cut_segment`'s.
fn line_chord(from: [f32; 2], to: [f32; 2], b: [f64; 4]) -> (f64, [f64; 3]) {
    let [x0, y0, x1, y1] = [from[0], from[1], to[0], to[1]].map(f64::from);
    let (a, bb, c) = (y0 - y1, x1 - x0, x0 * y1 - x1 * y0);
    let n2 = a * a + bb * bb;
    if n2 == 0.0 {
        return (0.0, [a, bb, c]);
    }
    let n = n2.sqrt();
    let u = [bb / n, -a / n];
    let foot = [-c * a / n2, -c * bb / n2];
    let along = |x: f64, y: f64| (x - foot[0]) * u[0] + (y - foot[1]) * u[1];
    let (mut lo, mut hi) = (along(x0, y0), along(x1, y1));
    for axis in 0..2 {
        let (e0, e1) = (b[axis], b[axis + 2]);
        if u[axis] == 0.0 {
            if foot[axis] < e0 || foot[axis] > e1 {
                return (0.0, [a, bb, c]);
            }
        } else {
            let (ta, tb) = ((e0 - foot[axis]) / u[axis], (e1 - foot[axis]) / u[axis]);
            lo = lo.max(ta.min(tb));
            hi = hi.min(ta.max(tb));
        }
    }
    ((hi - lo).max(0.0), [a, bb, c])
}

/// A clip, a corner of its grown box, a direction into the box, and the endpoint scales.
type CornerCase = (Rect, [f64; 2], [f64; 2], Vec<f64>);

/// For `lines_through_the_grown_corners_are_cut_from_the_corner`: each case's clip, a corner of
/// its box grown by `grow`, a direction into the box from it, and the scales of the
/// endpoints to try.
fn grown_corner_cases(grow: f32) -> Vec<CornerCase> {
    let mut cases = Vec::new();
    // A clip per corner whose grown box has that corner at the origin, so endpoints at
    // 2^100 stay exactly on the line through it.
    for (sx, sy) in [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
        let x = if sx > 0.0 { grow } else { -1000.0 - grow };
        let y = if sy > 0.0 { grow } else { -1000.0 - grow };
        let scales = vec![400.0, 2f64.powi(20), 2f64.powi(100)];
        cases.push((
            rect(x, y, 1000.0, 1000.0),
            [0.0, 0.0],
            [3.0 * sx, 7.0 * sy],
            scales,
        ));
    }
    // An ordinary clip, its grown corners off the origin.
    let c = 1000.0 + f64::from(grow);
    let g = -f64::from(grow);
    for (corner, dir) in [
        ([g, g], [3.0, 7.0]),
        ([c, g], [-3.0, 7.0]),
        ([g, c], [3.0, -7.0]),
        ([c, c], [-3.0, -7.0]),
    ] {
        let scales = vec![400.0, 2f64.powi(20)];
        cases.push((rect(0.0, 0.0, 1000.0, 1000.0), corner, dir, scales));
    }
    cases
}

#[test]
fn lines_through_the_grown_corners_are_cut_from_the_corner() {
    // 2 px wide: the box is the clip grown by 2. Slope 7/3, which no float holds exactly.
    let grow = 1.0 + LINE_FEATHER_PAD;
    assert_eq!(grow, 2.0);
    let cases = grown_corner_cases(grow);
    for (clip, corner, dir, scales) in cases {
        let b = [
            f64::from(clip.x - grow),
            f64::from(clip.y - grow),
            f64::from(clip.x + clip.w + grow),
            f64::from(clip.y + clip.h + grow),
        ];
        // Where the ray from the corner along `dir` leaves the box.
        let t_exit = (0..2)
            .map(|i| (if dir[i] > 0.0 { b[i + 2] } else { b[i] } - corner[i]) / dir[i])
            .fold(f64::INFINITY, f64::min);
        let exit = [corner[0] + t_exit * dir[0], corner[1] + t_exit * dir[1]];
        let at = |k: f64| -> [f32; 2] {
            let p = [corner[0] + k * dir[0], corner[1] + k * dir[1]];
            let q = p.map(|v| v as f32);
            assert_eq!(q.map(f64::from), p, "the test's endpoint is exact");
            q
        };
        let close = |got: [f32; 2], want: [f64; 2], what: &str| {
            let d = (f64::from(got[0]) - want[0]).hypot(f64::from(got[1]) - want[1]);
            assert!(
                d <= 0.01,
                "{what}: {got:?} is {d} px from {want:?} ({clip:?}, {dir:?})"
            );
        };
        // 10 steps in from the corner, well inside; 400 steps is past the box.
        let inside = at(10.0);
        for k in scales {
            let (before, after) = (at(-k), at(k));
            let run = |from: [f32; 2], to: [f32; 2]| {
                let p = stored(clip, line(from, to, 2.0))
                    .unwrap_or_else(|| panic!("{from:?} -> {to:?} dropped ({clip:?})"));
                ([p[0], p[1]], [p[2], p[3]])
            };
            let (s, e) = run(before, after);
            close(s, corner, "entry at the corner");
            close(e, exit, "exit");
            let (s, e) = run(after, before);
            close(s, exit, "reversed: entry");
            close(e, corner, "reversed: exit at the corner");
            let (s, e) = run(inside, before);
            assert_eq!(s, inside, "the inside end is kept");
            close(e, corner, "inside to the corner");
            let (s, e) = run(before, inside);
            close(s, corner, "the corner to inside");
            assert_eq!(e, inside, "the inside end is kept");
        }
    }
}

#[test]
fn a_crossing_just_outside_an_edge_counts_and_is_moved_onto_it() {
    assert_eq!(onto_edge(-1e-9, 0.0, 10.0), Some(0.0));
    assert_eq!(onto_edge(10.0 + 1e-9, 0.0, 10.0), Some(10.0));
    assert_eq!(onto_edge(5.0, 0.0, 10.0), Some(5.0));
    assert_eq!(onto_edge(-1e-5, 0.0, 10.0), None);
    assert_eq!(onto_edge(f64::NAN, 0.0, 10.0), None);
}

#[test]
fn line_wholly_outside_grown_clip_is_dropped() {
    let clip = rect(0.0, 0.0, 1000.0, 1000.0);
    let mut s = Scene::default();
    s.push_clip(clip);
    // Above the clip by more than half the width and the pad.
    s.push_line(line([-1e9, -3.5], [1e9, -3.5], 4.0));
    // Its box overlaps the clip, but the segment passes the corner 35 px away.
    s.push_line(line([-100.0, 50.0], [50.0, -100.0], 4.0));
    // A dot just outside.
    s.push_line(line([1003.5, 500.0], [1003.5, 500.0], 4.0));
    s.pop_clip();
    assert_eq!(testing::instances(&s).lines.len(), 0);
    assert!(s.batches().is_empty());
}

#[test]
fn an_ordinary_line_is_stored_bit_for_bit() {
    let cases = [
        line([12.345, 678.9], [987.6, 3.21], 2.5),
        line([0.1, 0.2], [0.3, 0.4], 1.0),
        line([999.9, 1.0], [0.0001, 999.0], 7.0),
        line([500.0, 500.0], [500.0, 500.0], 3.0),
    ];
    for clip in [None, Some(rect(0.0, 0.0, 1000.0, 1000.0))] {
        for l in cases {
            let mut s = Scene::default();
            if let Some(c) = clip {
                s.push_clip(c);
            }
            s.push_line(l);
            let p = testing::instances(&s).lines[0].points;
            let bits = |v: [f32; 4]| v.map(f32::to_bits);
            assert_eq!(bits(p), bits([l.from[0], l.from[1], l.to[0], l.to[1]]));
        }
    }
}

mod clear_color;
mod darken;
mod glass;
mod kinds;
mod picture;
mod rewind;
mod shadow_cap;
mod wipe;
