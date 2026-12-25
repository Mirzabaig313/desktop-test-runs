//! No copy of an outline's coverage is left to the allocator: each block that held one is wiped, to
//! the byte.

use super::kept::{KeptMasks, MIN_PAINTS, MaskKey};
use super::*;
use crate::atlas::wiped_by;
use crate::raster::wiped::WipedBytes;
use crate::wrap::list_wipes;

fn key(glyph: u32, area: Area) -> MaskKey {
    MaskKey::new(glyph, Affine::IDENTITY, area)
}

#[test]
fn kept_masks_wipe_every_list() {
    let area = Area::new(3..103, 5..15);
    let mut masks = KeptMasks::new(MIN_PAINTS, 20_000);
    masks.keep(key(1, area), area, &[1; 1_000]);
    // Room for 64 records of 24 bytes, the coverage, and 512 slots of 2 bytes.
    assert_eq!(masks.room_bytes(), [1_536, 1_000, 1_024]);
    assert_eq!(wiped_by(|| drop(masks)), 1_536 + 1_000 + 1_024);
}

#[test]
fn kept_masks_wipe_the_blocks_they_outgrow() {
    let area = Area::new(0..1, 0..1);
    let mut masks = KeptMasks::new(MIN_PAINTS, 0);
    let mut keep = |glyphs: std::ops::Range<u32>| {
        let (_, before) = list_wipes();
        for glyph in glyphs {
            masks.keep(key(glyph, area), area, &[1]);
        }
        list_wipes().1 - before
    };
    assert_eq!(keep(0..64), 0, "the first room holds 64 of a byte each");
    assert_eq!(keep(64..65), 1_536 + 64, "the records and the coverage");
    assert_eq!(keep(65..128), 0);
    assert_eq!(keep(128..129), 2 * (1_536 + 64));
    assert_eq!(masks.room_bytes(), [4 * 1_536, 4 * 64, 1_024]);
}

#[test]
fn a_copied_mask_is_wiped() {
    let mut glyphs = Shapes::rects(&[(0.0, 0.0, 2.0, 2.0)]);
    let mut r = raster(4, 4, flip(4))
        .with_paints(MIN_PAINTS)
        .with_outlines(&mut glyphs);
    r.fill_glyph(gid(1), None, solid(255, 0, 0, 255));
    // Its 2 x 2 px, and no outline.
    let again = wiped_by(|| r.fill_glyph(gid(1), None, solid(255, 0, 0, 255)));
    assert_eq!(again, 4);
}

/// The paths and the clips of a glyph draw in the blocks of the ones before them. A small one wipes
/// what it wrote itself, however long the block is.
#[test]
fn a_block_used_again_is_not_wiped_whole() {
    // A comb of 4,000 points over the canvas, and a square of 2 px.
    let comb = (0..4_000).map(|i| ((i / 40) as f32, (i % 2 * 100) as f32));
    let mut glyphs = Shapes::rects(&[(0.0, 0.0, 2.0, 2.0)]);
    glyphs.0.push(vec![comb.collect()]);
    let mut r = raster(100, 100, flip(100)).with_outlines(&mut glyphs);
    r.fill_glyph(gid(2), None, solid(255, 0, 0, 255));
    let list = r.commands.room_bytes();
    assert!(list >= 4_000 * 12 && r.zeros.capacity() >= 9_900);
    let small = wiped_by(|| r.fill_glyph(gid(1), None, solid(255, 0, 0, 255)));
    assert_eq!(small, 4, "the coverage of its 2 x 2 px");
    // The transform is finite and the points it gives are not: the outline is not usable.
    r.push_transform(scale(f32::MAX, f32::MAX));
    let broken = wiped_by(|| {
        for _ in 0..2 {
            r.fill_glyph(gid(1), None, solid(255, 0, 0, 255));
        }
    });
    assert!(r.degraded());
    assert_eq!(broken, 0, "neither covers a pixel");
    assert_eq!(r.commands.room_bytes(), list, "the list goes on");
    let canvas = 100 * 100 * size_of::<canvas::Pixel>();
    assert!(wiped_by(|| drop(r)) <= list + canvas);
}

/// A fill that the budget ends part way: what it drew is wiped at once, and is neither the clip nor
/// kept.
#[test]
fn a_stopped_fill_leaves_no_shape() {
    // A box of 4 x 5 px on the canvas takes 88 units: 36 up a side, 16 along the top, 36 down.
    let push = |units| {
        let mut glyphs = Shapes::rects(&[(1.0, 1.0, 5.0, 6.0)]);
        let work = ColorWork::new(units, u64::MAX);
        let mut r = raster(8, 8, flip(8))
            .with_paints(MIN_PAINTS)
            .with_work(&work)
            .with_outlines(&mut glyphs);
        let wiped = wiped_by(|| r.push_clip_glyph(gid(1)));
        (wiped, r.degraded(), r.masks.held_bytes(), r.clip_area())
    };
    let (outline, degraded, kept, area) = push(88);
    assert!(!degraded && kept > 0);
    assert_eq!(area, Area::new(1..5, 2..7));
    for units in [87, 52, 36, 0] {
        assert_eq!(push(units), (outline + 20, true, 0, Area::EMPTY), "{units}");
    }
}

#[test]
fn a_mask_is_wiped_when_its_clip_panics() {
    let around = Clip::new(Area::new(0..1, 0..1), WipedBytes::copy_of(&[255]), None);
    // A box that is not within the clip around it.
    let area = Area::new(0..4, 0..4);
    let clip = || Clip::new(area, WipedBytes::copy_of(&[255; 16]), Some(&around));
    let wiped = wiped_by(|| {
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(clip));
        assert!(unwound.is_err());
    });
    assert_eq!(wiped, 16);
}

/// Two outlines whose keys mix to the same: the one kept under the other's key has another box.
#[test]
fn a_mask_of_another_box_is_not_taken() {
    let draw = |planted: Option<Area>| {
        let mut glyphs = Shapes::rects(&[(6.0, 6.0, 9.0, 9.0)]);
        let mut r = raster(20, 20, flip(20))
            .with_paints(MIN_PAINTS)
            .with_outlines(&mut glyphs);
        r.push_clip_box(clip_box(4.0, 4.0, 12.0, 12.0));
        if let Some(area) = planted {
            let key = MaskKey::new(1, r.current(), r.clip_area());
            r.masks.keep(key, area, &vec![255; area.pixels()]);
        }
        r.fill_glyph(gid(1), None, solid(255, 0, 0, 255));
        r.pop_clip();
        r.finish()
    };
    let right = draw(None);
    // The clip is columns 4 to 12 of rows 8 to 16.
    for other in [Area::new(14..18, 2..6), Area::new(10..14, 10..14)] {
        assert!(draw(Some(other)) == right, "{other:?}");
    }
}
