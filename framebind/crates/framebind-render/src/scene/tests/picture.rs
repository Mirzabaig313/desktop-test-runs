//! [`Scene::push_picture`]: the picture kind, its place in a layer, what it drops, and the
//! instance it becomes.

use super::*;
use crate::alloc_count::heap_ops;
use crate::backend::MAX_PICTURE_TEXTURES;

#[test]
fn a_picture_lands_in_its_kind_and_slot() {
    let mut s = Scene::default();
    s.push_clip(rect(0.0, 0.0, 30.0, 30.0));
    s.push_picture(picture_at(rect(2.0, 2.0, 8.0, 8.0)));
    assert_eq!(s.instance_counts(), [0, 0, 0, 1, 0, 0, 0]);
    assert_eq!(s.batches(), [b(Kind::Picture, 0, 1)]);
    let stored = &s.pictures[0];
    assert_eq!(stored.item.texture, TextureSlot::new(3));
    assert!(stored.item.opaque);
    assert_eq!(stored.clip, rect(0.0, 0.0, 30.0, 30.0));
    let i = testing::instances(&s).pictures[0];
    assert_eq!(i.bounds, [2.0, 2.0, 8.0, 8.0]);
    assert_eq!(i.uv, [0.0, 0.0, 16.0, 8.0]);
    assert_eq!(i.radii, [1.0, 2.0, 3.0, 4.0]);
    assert_eq!(i.clip, [0.0, 0.0, 30.0, 30.0]);
    assert_eq!(i.opacity, 1.0);
}

#[test]
fn pictures_draw_after_quads_in_a_layer() {
    // A card and its cover: the cover is pushed first and still draws over the card, with a
    // line over both, all in one layer.
    let mut s = Scene::default();
    s.push_picture(picture_at(rect(0.0, 0.0, 10.0, 10.0)));
    s.push_quad(quad_at(rect(20.0, 0.0, 10.0, 10.0)));
    s.push_line(line([40.0, 0.0], [50.0, 0.0], 2.0));
    s.push_shadow(shadow_at(rect(60.0, 0.0, 4.0, 4.0), 1.0));
    let kinds: Vec<Kind> = s.batches().iter().map(|b| b.kind).collect();
    assert_eq!(kinds, [Kind::Shadow, Kind::Quad, Kind::Picture, Kind::Line]);
    // A picture over a card in the same layer stays in it: pictures draw after quads.
    let mut s = Scene::default();
    s.push_quad(quad_at(rect(0.0, 0.0, 10.0, 10.0)));
    s.push_picture(picture_at(rect(0.0, 0.0, 10.0, 5.0)));
    assert_eq!(s.batches(), [b(Kind::Quad, 0, 1), b(Kind::Picture, 0, 1)]);
}

#[test]
fn a_quad_over_a_picture_starts_a_layer() {
    let mut s = Scene::default();
    s.push_picture(picture_at(rect(0.0, 0.0, 10.0, 10.0)));
    s.push_quad(quad_at(rect(5.0, 5.0, 10.0, 10.0)));
    // A quad elsewhere joins the second layer; a picture under a line starts a third.
    s.push_quad(quad_at(rect(40.0, 0.0, 4.0, 4.0)));
    s.push_line(line([60.0, 0.0], [70.0, 0.0], 2.0));
    s.push_picture(picture_at(rect(60.0, 0.0, 10.0, 4.0)));
    assert_eq!(
        s.batches(),
        [
            b(Kind::Picture, 0, 1),
            b(Kind::Quad, 0, 2),
            b(Kind::Line, 0, 1),
            b(Kind::Picture, 1, 2),
        ]
    );
}

#[test]
fn a_non_finite_picture_is_dropped() {
    let bad = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
    let mut s = Scene::default();
    for v in bad {
        for field in 0..4 {
            let mut p = picture_at(rect(0.0, 0.0, 4.0, 4.0));
            match field {
                0 => p.bounds.x = v,
                1 => p.bounds.h = v,
                2 => p.uv.y = v,
                _ => p.uv.w = v,
            }
            s.push_picture(p);
        }
        for corner in 0..4 {
            let mut p = picture_at(rect(0.0, 0.0, 4.0, 4.0));
            p.radii[corner] = v;
            s.push_picture(p);
        }
    }
    assert!(s.is_empty(), "{:?}", s.instance_counts());
    s.push_picture(picture_at(rect(0.0, 0.0, 4.0, 4.0)));
    assert_eq!(s.instance_counts()[kind_index(Kind::Picture)], 1);
}

#[test]
fn a_picture_with_no_source_area_is_dropped() {
    let mut s = Scene::default();
    for uv in [
        rect(0.0, 0.0, 0.0, 8.0),
        rect(0.0, 0.0, 8.0, 0.0),
        rect(4.0, 4.0, -2.0, 2.0),
    ] {
        s.push_picture(Picture {
            uv,
            ..picture_at(rect(0.0, 0.0, 4.0, 4.0))
        });
    }
    assert!(s.is_empty());
}

#[test]
fn a_slot_past_the_bound_is_dropped() {
    let mut s = Scene::default();
    for index in [MAX_PICTURE_TEXTURES, MAX_PICTURE_TEXTURES + 1, u32::MAX] {
        s.push_picture(Picture {
            texture: TextureSlot::new(index),
            ..picture_at(rect(0.0, 0.0, 4.0, 4.0))
        });
    }
    assert!(s.is_empty());
    // A dropped picture starts no layer: a quad pushed over its place joins the first layer.
    s.push_quad(quad_at(rect(0.0, 0.0, 4.0, 4.0)));
    s.push_picture(Picture {
        texture: TextureSlot::new(MAX_PICTURE_TEXTURES - 1),
        ..picture_at(rect(0.0, 0.0, 4.0, 4.0))
    });
    assert_eq!(s.batches(), [b(Kind::Quad, 0, 1), b(Kind::Picture, 0, 1)]);
}

#[test]
fn the_generation_reaches_the_instance() {
    let mut s = Scene::default();
    for generation in [0, 7, u32::MAX] {
        s.push_picture(Picture {
            generation,
            ..picture_at(rect(0.0, 0.0, 4.0, 4.0))
        });
    }
    let got: Vec<u32> = s.picture_instances().map(|i| i.generation).collect();
    assert_eq!(got, [0, 7, u32::MAX]);
    // The generation is the instance's last word, the bytes the damage hash reads.
    let i = s.picture_instances().last().expect("three pictures");
    let bytes = bytemuck::bytes_of(&i);
    assert_eq!(bytes[76..80], u32::MAX.to_ne_bytes());
}

#[test]
fn darken_scales_a_picture_colour_only() {
    let mut s = Scene::default();
    s.push_picture(Picture {
        opacity: 128,
        ..picture_at(rect(0.0, 0.0, 4.0, 4.0))
    });
    s.set_darken(0.3);
    s.push_picture(Picture {
        opacity: 128,
        ..picture_at(rect(10.0, 0.0, 4.0, 4.0))
    });
    let [plain, dark] = testing::instances(&s).pictures[..] else {
        panic!("two pictures");
    };
    assert_eq!(plain.color_factor, 1.0, "no darken, no change");
    assert_eq!(dark.color_factor, 1.0 - 77.0 / 255.0, "77 steps of 1/255");
    assert_eq!(dark.opacity, plain.opacity, "the alpha stays");
    assert_eq!(dark.opacity, 128.0 / 255.0);
    assert_eq!((dark.uv, dark.radii), (plain.uv, plain.radii));
}

#[test]
fn a_steady_scene_with_pictures_allocates_nothing() {
    let mut s = Scene::default();
    let mut batches = Vec::new();
    let frame = |s: &mut Scene, batches: &mut Vec<Batch>| {
        s.clear();
        s.push_quad(quad_at(rect(0.0, 0.0, 400.0, 40.0)));
        for i in 0..30 {
            s.push_picture(picture_at(rect(i as f32 * 12.0, 2.0, 10.0, 10.0)));
        }
        s.batches_into(batches);
        let factors: f32 = s.picture_instances().map(|i| i.color_factor).sum();
        assert_eq!(factors, 30.0);
    };
    frame(&mut s, &mut batches);
    assert_eq!(heap_ops(|| frame(&mut s, &mut batches)), 0);
    assert_eq!(batches, [b(Kind::Quad, 0, 1), b(Kind::Picture, 0, 30)]);
}
