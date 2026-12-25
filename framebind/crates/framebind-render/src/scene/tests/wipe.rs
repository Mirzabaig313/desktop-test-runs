//! [`Scene::wipe`]: every list is overwritten up to its room, then emptied, and the scene is
//! left as a fresh one with its memory kept.

use super::*;
use crate::alloc_count::heap_ops;
use crate::test_support::glass_at;

/// A scene with every kind, a second layer, a clip and a clear colour.
fn shown() -> Scene {
    let mut s = Scene::default();
    s.set_clear_color(Rgba(9, 9, 9, 255));
    s.push_clip(rect(0.0, 0.0, 50.0, 50.0));
    s.push_shadow(shadow_at(rect(1.0, 1.0, 5.0, 5.0), 1.0));
    s.push_quad(quad_at(rect(1.0, 1.0, 5.0, 5.0)));
    s.push_line(Line {
        from: [1.0, 1.0],
        to: [9.0, 9.0],
        width: 2.0,
        color: C,
    });
    s.push_glyph(glyph_at(rect(2.0, 2.0, 3.0, 3.0)));
    s.push_color_glyph(color_glyph_at(rect(2.0, 2.0, 3.0, 3.0)));
    s.push_picture(picture_at(rect(1.0, 1.0, 5.0, 5.0)));
    // A quad over the glyphs starts a second layer.
    s.push_quad(quad_at(rect(2.0, 2.0, 3.0, 3.0)));
    // A glass surface over all of it starts a third.
    s.push_glass(glass_at(rect(1.0, 1.0, 9.0, 9.0)));
    s
}

/// Pushes copies of each list's first entry until every list is full to its room, so every
/// slot the wipe must overwrite holds a value that is not zero, the stored darken byte included.
fn fill_to_capacity(s: &mut Scene) {
    fn fill<T>(v: &mut Vec<T>, make: impl Fn() -> T) {
        while v.len() < v.capacity() {
            v.push(make());
        }
    }
    fill(&mut s.shadows, || Clipped {
        item: shadow_at(R, 1.0),
        clip: R,
        darken: 200,
    });
    fill(&mut s.quads, || Clipped {
        item: quad_at(R),
        clip: R,
        darken: 200,
    });
    fill(&mut s.glass, || Clipped {
        item: Glass {
            fallback_only: true,
            ..glass_at(R)
        },
        clip: R,
        darken: 200,
    });
    fill(&mut s.pictures, || Clipped {
        item: picture_at(R),
        clip: R,
        darken: 200,
    });
    fill(&mut s.lines, || Clipped {
        item: Line {
            from: [1.0, 1.0],
            to: [2.0, 2.0],
            width: 1.0,
            color: C,
        },
        clip: R,
        darken: 200,
    });
    fill(&mut s.glyphs, || Clipped {
        item: glyph_at(R),
        clip: R,
        darken: 200,
    });
    fill(&mut s.color_glyphs, || Clipped {
        item: color_glyph_at(R),
        clip: R,
        darken: 200,
    });
    fill(&mut s.layers, || [7; INSTANCE_KINDS]);
    fill(&mut s.clips, || R);
}

const ZERO: Rect = rect(0.0, 0.0, 0.0, 0.0);

/// The slots past a list's length, read as values. Only for a list whose every slot was
/// written: [`fill_to_capacity`] wrote them all before the wipe, and the wipe overwrites them
/// with zeros, so each slot's bytes stay initialized whatever the wipe did.
///
/// # Safety
/// Every slot of `v`'s spare capacity holds initialised bytes that are a valid `T`.
pub(super) unsafe fn room<T>(v: &mut Vec<T>) -> &[T] {
    let spare = v.spare_capacity_mut();
    // SAFETY: every slot of the room holds a valid `T` (this function's contract), and
    // `MaybeUninit<T>` has `T`'s layout, so the slice may be read as `[T]`.
    unsafe { std::slice::from_raw_parts(spare.as_ptr().cast::<T>(), spare.len()) }
}

#[test]
fn wipe_empties_every_list_and_keeps_its_room() {
    let mut s = shown();
    s.push_clip(rect(0.0, 0.0, 9.0, 9.0));
    let room_before = s.capacities();
    assert!(
        room_before.iter().all(|&c| c > 0),
        "every list holds something"
    );
    s.wipe();
    assert!(s.is_empty());
    assert_eq!(s.capacities(), room_before, "the memory is kept");
    assert!(s.batches().is_empty(), "no layer is left");
    assert_eq!(s.clip(), NO_CLIP, "no clip is left");
}

#[test]
fn wipe_leaves_no_darken_to_draw_with() {
    let mut s = shown();
    s.set_darken(0.5);
    s.wipe();
    assert_eq!(s.darken, 0, "the scene's own darken is forgotten");
}

#[test]
fn a_wiped_scene_is_a_fresh_one() {
    let mut s = shown();
    s.wipe();
    // The clear colour is forgotten: a quad of that colour is kept.
    s.push_quad(Quad {
        fill: Rgba(9, 9, 9, 255),
        border_width: 0.0,
        ..quad_at(rect(1.0, 1.0, 5.0, 5.0))
    });
    assert_eq!(s.instance_counts(), [0, 0, 1, 0, 0, 0, 0]);
    // Nothing painted before the wipe counts: told the colour again, a quad over the old
    // content is dropped.
    let mut s = shown();
    s.wipe();
    s.set_clear_color(Rgba(9, 9, 9, 255));
    s.push_quad(Quad {
        fill: Rgba(9, 9, 9, 255),
        border_width: 0.0,
        ..quad_at(rect(1.0, 1.0, 5.0, 5.0))
    });
    assert!(s.is_empty());
    // No kind's extent is left: a quad pushed after a glyph elsewhere, at the place of the
    // old glyphs, starts no layer, so it draws first.
    let mut s = shown();
    s.wipe();
    s.push_glyph(glyph_at(rect(30.0, 30.0, 3.0, 3.0)));
    s.push_quad(quad_at(rect(2.0, 2.0, 3.0, 3.0)));
    let kinds: Vec<Kind> = s.batches().iter().map(|b| b.kind).collect();
    assert_eq!(kinds, [Kind::Quad, Kind::Glyph], "one layer");
}

/// Where each list's block starts.
fn blocks(s: &Scene) -> [usize; 9] {
    [
        s.shadows.as_ptr().addr(),
        s.glass.as_ptr().addr(),
        s.quads.as_ptr().addr(),
        s.pictures.as_ptr().addr(),
        s.lines.as_ptr().addr(),
        s.glyphs.as_ptr().addr(),
        s.color_glyphs.as_ptr().addr(),
        s.layers.as_ptr().addr(),
        s.clips.as_ptr().addr(),
    ]
}

#[test]
fn wipe_overwrites_every_slot_of_every_list_with_zeros() {
    let mut s = shown();
    fill_to_capacity(&mut s);
    let before = blocks(&s);
    s.wipe();
    assert_eq!(blocks(&s), before, "the same blocks, not new ones");
    // SAFETY: `fill_to_capacity` above wrote a valid value to every slot of every list, and
    // the wipe, the only thing run since, overwrote them with zeros. Every list's element
    // type (the clipped primitives, `[u32; INSTANCE_KINDS]`, `Rect`) is built from `f32`, `u32`
    // and `u8` (through `Rect`, `Rgba` and `TextureSlot`), for which any initialised bytes are a
    // valid value, and a picture's `opaque` and a glass surface's `fallback_only` `bool`, which
    // the fill wrote as 1 and the wipe as 0.
    unsafe {
        assert_primitives_zero(&mut s);
        assert!(
            room(&mut s.layers)
                .iter()
                .all(|l| *l == [0; INSTANCE_KINDS])
        );
        assert!(room(&mut s.clips).iter().all(|c| *c == ZERO));
    }
}

/// Every slot of each kind's list, filled by [`fill_to_capacity`], holds zeros.
///
/// # Safety
/// As [`room`], for each kind's list: every slot of its spare capacity holds initialised bytes
/// that are a valid value ([`fill_to_capacity`] filled `s`, and since then only
/// [`Scene::wipe`] ran, which writes zeros, a valid value of each clipped primitive).
unsafe fn assert_primitives_zero(s: &mut Scene) {
    const NONE: Rgba = Rgba(0, 0, 0, 0);
    // SAFETY: every slot of each list holds a valid value (this function's contract).
    let (shadows, glass, quads, pictures, lines, glyphs, color_glyphs) = unsafe {
        (
            room(&mut s.shadows),
            room(&mut s.glass),
            room(&mut s.quads),
            room(&mut s.pictures),
            room(&mut s.lines),
            room(&mut s.glyphs),
            room(&mut s.color_glyphs),
        )
    };
    for c in shadows {
        let i = &c.item;
        assert_eq!(
            (i.bounds, i.radius, i.blur, i.color),
            (ZERO, 0.0, 0.0, NONE)
        );
        assert_eq!((c.clip, c.darken), (ZERO, 0));
    }
    let zero_stop = GlassStop {
        position: 0.0,
        alpha: 0.0,
    };
    let zero_band = GlassBand {
        width_px: 0.0,
        alpha: 0.0,
    };
    for c in glass {
        let i = &c.item;
        assert_eq!((i.bounds, i.radii, c.clip), (ZERO, [0.0; 4], ZERO));
        assert_eq!((i.tint, i.fallback, i.border), (NONE, NONE, NONE));
        assert_eq!((i.border_width, i.blur_px, i.lens_px), (0.0, 0.0, 0.0));
        assert_eq!(
            (i.saturation, i.lift.contrast, i.lift.brightness),
            (0.0, 0.0, 0.0)
        );
        assert_eq!(i.highlight, [zero_stop; 5]);
        assert_eq!(i.highlight_width_px, 0.0);
        assert_eq!((i.specular, i.glow), (zero_band, zero_band));
        assert_eq!((i.fallback_only, c.darken), (false, 0));
    }
    for c in quads {
        let i = &c.item;
        assert_eq!((i.bounds, i.radii, i.fill), (ZERO, [0.0; 4], NONE));
        assert_eq!((i.border_width, i.border, c.clip), (0.0, NONE, ZERO));
        assert_eq!(c.darken, 0);
    }
    for c in pictures {
        let i = &c.item;
        assert_eq!(
            (i.bounds, i.uv, i.radii, c.clip),
            (ZERO, ZERO, [0.0; 4], ZERO)
        );
        assert_eq!((i.opacity, i.texture.index(), i.generation), (0, 0, 0));
        assert_eq!((i.opaque, c.darken), (false, 0));
    }
    let zero_line = Line {
        from: [0.0; 2],
        to: [0.0; 2],
        width: 0.0,
        color: NONE,
    };
    for c in lines {
        assert_eq!((c.item, c.clip, c.darken), (zero_line, ZERO, 0));
    }
    for c in glyphs {
        let i = &c.item;
        assert_eq!((i.bounds, i.uv, i.color, c.clip), (ZERO, ZERO, NONE, ZERO));
        assert_eq!(c.darken, 0);
    }
    for c in color_glyphs {
        let i = &c.item;
        assert_eq!((i.bounds, i.uv, i.opacity, c.clip), (ZERO, ZERO, 0, ZERO));
        assert_eq!(c.darken, 0);
    }
}

#[test]
fn wipe_allocates_nothing() {
    let mut s = shown();
    fill_to_capacity(&mut s);
    assert_eq!(heap_ops(|| s.wipe()), 0);
}

#[test]
fn each_wipe_is_counted_for_the_tests_that_check_a_scene_was_wiped() {
    let mut s = shown();
    let before = wipes_on_this_thread();
    s.wipe();
    s.wipe();
    assert_eq!(wipes_on_this_thread() - before, 2);
}
