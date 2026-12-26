//! Passes held to the box they can change: the pixels a whole-canvas pass gives, and what they
//! cost.

use super::*;

/// Each mode, by its number in the format, and one the format does not define.
fn modes() -> [CompositeMode; 29] {
    std::array::from_fn(|n| CompositeMode::new(n as u8))
}

/// FNV-1a.
fn hash(bytes: &[u8]) -> u32 {
    let mix = |h: u32, b: &u8| (h ^ u32::from(*b)).wrapping_mul(0x0100_0193);
    bytes.iter().fold(0x811C_9DC5, mix)
}

/// Slanted outlines, so that every edge is antialiased: 1 most of the canvas, 2 a part of it that
/// leaves it on the left and at the top, 3 one that meets 2, 4 one that does not; glyph 5 is off
/// the canvas and glyph 0 has no outline.
fn slanted() -> Shapes {
    let shape = |points: &[(f32, f32)]| vec![points.to_vec()];
    Shapes(vec![
        Vec::new(),
        shape(&[(1.3, 0.6), (22.7, 2.2), (20.1, 19.4), (2.9, 17.8)]),
        shape(&[(-3.4, 8.1), (13.2, 5.7), (11.6, 24.3), (-1.2, 21.0)]),
        shape(&[(7.5, 3.3), (19.8, 6.4), (14.1, 14.9)]),
        shape(&[(15.2, 15.1), (21.7, 16.3), (18.4, 18.8)]),
        shape(&[(40.0, 3.0), (50.0, 3.0), (45.0, 9.0)]),
    ])
}

/// Two layers and a clip of an outline inside clips inside a layer, composited with `mode`, then
/// the same inside an empty clip, over a canvas that is painted already.
fn nested(mode: CompositeMode, bottom_up: bool) -> Vec<u8> {
    let mut glyphs = slanted();
    let mut r = raster(24, 20, flip(20)).with_outlines(&mut glyphs);
    if bottom_up {
        r = r.bottom_up();
    }
    let rainbow = |first: [u8; 3]| Gradient {
        geometry: Geometry::Linear {
            p0: (6.0, 4.0),
            p1: (15.0, 11.0),
        },
        line: ColorLine::new(
            [
                stop(0.0, first[0], first[1], first[2], 255),
                stop(0.4, 20, 200, 90, 120),
                stop(1.0, 40, 0, 255, 200),
            ],
            Extend::Reflect,
        ),
    };
    r.fill_glyph(gid(4), None, solid(255, 255, 255, 255));
    r.push_clip_glyph(gid(1));
    for source in [3, 4, 5, 0] {
        r.push_layer(CompositeMode::SrcOver);
        // The backdrop.
        r.push_clip_glyph(gid(2));
        r.paint_gradient(&rainbow([255, 40, 0]));
        r.pop_clip();
        r.push_layer(mode);
        // The source: a part of the clip, and in it a layer of its own.
        r.push_clip_glyph(gid(source));
        r.fill(solid(204, 102, 51, 153));
        r.push_layer(mode);
        r.push_clip_box(clip_box(9.5, 2.0, 17.25, 9.0));
        r.paint_gradient(&rainbow([10, 90, 240]));
        r.pop_clip();
        r.pop_layer_with_mode(mode);
        r.pop_clip();
        r.pop_layer_with_mode(mode);
        r.pop_layer_with_mode(CompositeMode::SrcOver);
    }
    r.pop_clip();
    assert!(!r.degraded());
    r.finish()
}

/// What the painter gave when each pass went over the whole canvas.
const WHOLE_CANVAS: [[u32; 2]; 29] = [
    [0x7010_168D, 0x466E_4759],
    [0xD180_7861, 0x5BF2_FA8B],
    [0xAA4F_2716, 0x94F3_761F],
    [0xB086_AF39, 0x3A44_6A00],
    [0x8EDF_E7E6, 0x872B_F6B9],
    [0x4505_F5D3, 0xFC46_A1FF],
    [0x20EB_478A, 0x9A20_7E73],
    [0xEAA5_E938, 0xD65D_1151],
    [0x822D_0508, 0x8BB6_5D03],
    [0x9988_D03F, 0x8F20_EAD7],
    [0x5134_E79A, 0x096A_1759],
    [0x7C5B_F99C, 0x7C82_616C],
    [0xE0DD_7CA8, 0x48A0_02ED],
    [0x0D38_609B, 0x6805_26CF],
    [0x00AC_05E5, 0x4B1D_BFC1],
    [0x5E31_3C28, 0xE653_09BA],
    [0x9B30_D20D, 0xDAD2_860B],
    [0xC5F6_B93B, 0xAC28_1034],
    [0x9F40_2D71, 0x1B75_8F47],
    [0x717C_897E, 0xBDF0_2742],
    [0x4453_4B2E, 0x7C08_363F],
    [0x5C68_78CC, 0x9AE2_E327],
    [0x769D_D974, 0x8D0D_1D55],
    [0xFF65_94D3, 0x4C74_56A4],
    [0x30AB_78BC, 0x776C_AFAF],
    [0xA255_5DAF, 0xB6E8_990B],
    [0xFD5E_D63A, 0x4678_BF1A],
    [0xE3AB_21D1, 0xAB5C_A3A6],
    [0x7010_168D, 0x466E_4759],
];

#[test]
fn nested_clips_and_layers_keep_their_pixels() {
    let got = modes().map(|mode| [false, true].map(|up| hash(&nested(mode, up))));
    assert_eq!(got, WHOLE_CANVAS, "{got:#010X?}");
}

/// The fixture's emoji at three sizes, painted when each pass went over the whole canvas.
const EMOJI: [u32; 3] = [0x843E_1662, 0x3554_F06E, 0x269E_F064];

#[test]
fn emoji_keep_their_pixels() {
    use crate::colr::{ColrGlyph, Records, draw};
    use crate::test_support::{NOTO_EMOJI, noto_colrv1_bytes};
    let bytes = noto_colrv1_bytes();
    let model = read_fonts::model::Font::new(bytes.clone(), 0).expect("model");
    let font = crate::Font::from_bytes(bytes, 0).expect("font");
    let mut scratch = crate::raster::outline::OutlineScratch::default();
    let got = [17.0, 32.0, 90.0].map(|px| {
        let pixels = NOTO_EMOJI.map(|emoji| {
            let glyph = crate::shape(&font, emoji, 48.0)[0].id;
            match draw(&model, glyph, px, &mut scratch, Records::Graph) {
                ColrGlyph::Drawn { rgba, .. } => rgba,
                other => panic!("{emoji} at {px}: {other:?}"),
            }
        });
        hash(&pixels.concat())
    });
    assert_eq!(got, EMOJI, "{got:#010X?}");
}

/// The work of the passes a drawing on a 100 px canvas makes.
fn passes(draw: impl FnOnce(&mut ColrRaster<'_>)) -> u64 {
    // 1 the canvas, 2 a box of 4 x 5 px, 3 a box of 6 x 2 px that shares 1 x 2 px with it.
    let mut glyphs = Shapes::rects(&[
        (0.0, 0.0, 100.0, 100.0),
        (10.0, 10.0, 14.0, 15.0),
        (13.0, 12.0, 19.0, 14.0),
    ]);
    let work = ColorWork::new(u64::MAX, u64::MAX);
    let mut r = raster(100, 100, flip(100))
        .with_work(&work)
        .with_outlines(&mut glyphs);
    draw(&mut r);
    assert!(!r.degraded());
    u64::MAX - work.passes.left()
}

/// The units that many quarters take.
fn quarters(quarters: u64) -> u64 {
    quarters.div_ceil(px_work::QUARTERS)
}

#[test]
fn small_clips_cost_their_own_pixels() {
    use px_work::{CLIP, PAINT, ROW, SOLID};
    // A clip of `pixels` in `rows`, and a solid fill of it.
    let filled = |pixels: u64, rows: u64| {
        quarters(pixels * CLIP + rows * ROW) + quarters(pixels * (PAINT + SOLID) + rows * ROW)
    };
    let red = || solid(255, 0, 0, 255);
    let clips = passes(|r| {
        for _ in 0..1_000 {
            r.fill_glyph(gid(2), None, red());
        }
    });
    let one = filled(20, 5);
    assert_eq!(clips, 1_000 * one);
    // A large outline within a small clip costs the small one's pixels, and the part of two that
    // meet costs theirs.
    let within = |inner| {
        let outer = passes(|r| r.push_clip_glyph(gid(2)));
        let both = passes(|r| {
            r.push_clip_glyph(gid(2));
            r.fill_glyph(gid(inner), None, red());
        });
        both - outer
    };
    assert_eq!(within(1), one);
    assert_eq!(within(3), filled(2, 2));
    // Nothing is passed over in a clip that lets nothing through.
    let nothing = passes(|r| {
        r.push_clip_glyph(gid(0));
        r.fill_glyph(gid(1), None, red());
        r.push_layer(CompositeMode::Multiply);
        r.fill(red());
        r.pop_layer();
        r.pop_clip();
    });
    assert_eq!(nothing, 0);
}

#[test]
fn layers_cost_their_clip_and_their_ink() {
    use px_work::{LAYER, ROW};
    let red = || solid(255, 0, 0, 255);
    // A layer in the small clip, its ink the 1 x 2 px the third box shares with it.
    let layer = |mode, painted: bool| {
        let draw = |r: &mut ColrRaster<'_>, layered: bool| {
            r.fill_glyph(gid(1), None, red());
            r.push_clip_glyph(gid(2));
            if layered {
                r.push_layer(mode);
            }
            if painted {
                r.fill_glyph(gid(3), None, red());
            }
            if layered {
                r.pop_layer();
            }
        };
        passes(|r| draw(r, true)) - passes(|r| draw(r, false))
    };
    let made = quarters(20 * LAYER + 5 * ROW);
    let over = |mode, pixels: u64, rows: u64| {
        made + quarters(pixels * composite::px_work(mode) + rows * ROW)
    };
    assert_eq!(
        layer(CompositeMode::SrcOver, true),
        over(CompositeMode::SrcOver, 2, 2)
    );
    assert_eq!(layer(CompositeMode::SrcOver, false), made);
    assert_eq!(
        layer(CompositeMode::Multiply, true),
        over(CompositeMode::Multiply, 2, 2)
    );
    // `SrcIn` also changes what lies outside its source: here, all the canvas holds.
    let all = over(CompositeMode::SrcIn, 10_000, 100);
    assert_eq!(layer(CompositeMode::SrcIn, true), all);
    assert_eq!(layer(CompositeMode::SrcIn, false), all);
}

#[test]
fn an_outline_painted_again_is_read_once() {
    // Each glyph's outline in turn, in a layer.
    let round = |r: &mut ColrRaster<'_>| {
        r.push_layer(CompositeMode::Xor);
        for glyph in [1, 2, 3, 4, 5, 0] {
            r.fill_glyph(gid(glyph), None, solid(204, 102, 51, 153));
        }
        r.pop_layer();
    };
    let draw = |rounds: usize, work: &ColorWork| {
        let mut glyphs = slanted();
        let mut r = raster(24, 20, flip(20))
            .with_paints(kept::MIN_PAINTS)
            .with_work(work)
            .with_outlines(&mut glyphs);
        for _ in 0..rounds {
            round(&mut r);
        }
        assert!(!r.degraded());
        r.finish()
    };
    let work = || ColorWork::new(u64::MAX, u64::MAX);
    let (once, twice) = (work(), work());
    let first = draw(1, &once);
    let both = draw(2, &twice);
    assert_ne!(first, both);
    assert_eq!(once.outlines.left(), twice.outlines.left());
    // The second round's pixels are those of outlines read again.
    let mut glyphs = slanted();
    let mut r = raster(24, 20, flip(20)).with_outlines(&mut glyphs);
    round(&mut r);
    round(&mut r);
    assert_eq!(r.finish(), both);
}

#[test]
fn masks_are_kept_up_to_their_bound() {
    use kept::{KEPT_PAINT_BYTES, KEPT_PX_BYTES, KeptMasks, MIN_PAINTS, MaskKey};
    let area = Area::new(3..103, 5..15);
    let key = |glyph| MaskKey::new(glyph, Affine::IDENTITY, area);
    let mut masks = KeptMasks::new(MIN_PAINTS, 20_000);
    for glyph in 0..100 {
        masks.keep(key(glyph), area, &[glyph as u8; 1_000]);
    }
    let bound = MIN_PAINTS as usize * KEPT_PAINT_BYTES + 20_000 * KEPT_PX_BYTES;
    assert!(masks.held_bytes() <= bound && masks.held_bytes() + 1_100 > bound);
    let kept = (0..100).filter(|g| masks.find(key(*g)).is_some()).count();
    assert_eq!(kept, 51, "the first ones");
    assert_eq!(masks.find(key(50)), Some((area, &[50; 1_000][..])));
    // Another place, another box and another outline are not it.
    let moved = Affine {
        e: 1.0,
        ..Affine::IDENTITY
    };
    assert!(masks.find(MaskKey::new(50, moved, area)).is_none());
    let cut = Area::new(3..103, 5..14);
    assert!(
        masks
            .find(MaskKey::new(50, Affine::IDENTITY, cut))
            .is_none()
    );
    assert!(masks.find(key(100)).is_none());
    // A glyph of few paints keeps none.
    let mut masks = KeptMasks::new(MIN_PAINTS - 1, 20_000);
    masks.keep(key(0), area, &[1; 1_000]);
    assert!(masks.find(key(0)).is_none() && masks.held_bytes() == 0);
}
