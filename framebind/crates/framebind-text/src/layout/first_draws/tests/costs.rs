//! What a new glyph is counted as, whatever comes of it.

use super::*;
use crate::atlas::Bitmap;
use crate::raster::fill::FillGrid;
use crate::raster::outline::OutlineScratch;
use crate::raster::png::tests::encode::{Deflate, Spec, png};
use crate::raster::png::tests::spec;
use crate::raster::png::{Checksums, decode_with};
use crate::raster::strike::{Decoded, bgra_pixels};
use crate::raster::work::MAX_GLYPH_WORK;
use crate::raster::work::tests::hostile::hostile_outlines;
use crate::test_support::latin_glyph;

/// The units one frame spends on `text`, one glyph, at `px`.
fn cost(font: Font, text: &str, px: f32) -> u64 {
    let mut p = TextPainter::new(font);
    let layout = p.layout(text, &TextStyle::new(px), None);
    frame(&mut p, &layout, FirstDraws::Frame);
    assert_eq!(p.rasterised(), 1);
    p.frame_work.spent()
}

/// A glyph that is refused costs what was done until then, and no more than one may.
#[test]
fn a_refused_glyph_is_counted() {
    let text = kanji(1);
    // Refused where it is filled, after it was read.
    let filled = cost(hostile_font(&text, 6_000), &text, 32.0);
    let most = Work::of_glyph(32.0).left();
    let range = most * 9 / 10..=most + NEW_GLYPH_WORK;
    assert!(range.contains(&filled), "{filled} of {most}");
    // Whatever it is refused for.
    for hostile in hostile_outlines() {
        let bytes = (hostile.font)(hostile.most() + 1);
        let font = Font::from_bytes(bytes, 0).expect("the font loads");
        let units = cost(font, "O", 32.0);
        let what = hostile.what;
        assert!(units <= most + NEW_GLYPH_WORK, "{what}: {units}");
    }
    assert!(cost(font(), &text, 32.0) < MAX_GLYPH_WORK / 20);
}

/// The bitmap of a colour glyph is counted: its file, its rows and each scaled pixel.
#[test]
fn a_bitmap_is_counted() {
    let png = png_rgba(64, 64, &[200; 64 * 64 * 4]);
    let glyph = CbdtGlyph::of(latin_glyph('O'), &png, 0, 60);
    let bytes = with_cbdt(&latin_bytes(), 64, std::slice::from_ref(&glyph));
    let cost = |px: f32| {
        let font = Font::from_bytes(bytes.clone(), 0).expect("the font loads");
        cost(font, "O", px)
    };
    // The outline the glyph falls back to, read for its box.
    let mut scratch = OutlineScratch::default();
    let font = Font::from_bytes(bytes.clone(), 0).expect("the font loads");
    font.call(|model| too_big_for_grey(model, glyph.glyph, 64.0, 0.0, 2_048, &mut scratch));
    let outline = scratch.take_spent();
    assert!(outline > 0);
    // One strike and its one subtable, at 10; 3 a byte of the file; 1 a byte of the rows, each
    // with its filter byte.
    let read = outline + 2 * 10 + 3 * png.len() as u64 + 64 * (64 * 4 + 1);
    // The atlas takes 4 bytes a unit, which is one pixel.
    assert_eq!(cost(64.0), read + 64 * 64 + NEW_GLYPH_WORK);
    // At half the size a pixel is made of 9 and costs 2 more: 64 rows of 32, then 32 of 32.
    let scaled = (64 * 32 + 32 * 32) * (2 + 9);
    assert_eq!(cost(32.0), read + scaled + 32 * 32 + NEW_GLYPH_WORK);
}

/// What the kinds of a bitmap differ in: a PNG's block with codes of its own, a PNG that is not
/// RGBA, and one that is no PNG.
#[test]
fn each_kind_of_bitmap_is_counted() {
    let rows: Vec<u8> = (0..64 * 64 * 4).map(|i| (i % 251) as u8).collect();
    let counted = |spec: &Spec<'_>| {
        let (file, work) = (png(spec), Work::unbounded());
        assert!(decode_with(&file, 64, 64, Checksums::Verify, &work).is_ok());
        // 3 a byte of the file, 1 a byte of the rows, each with its filter byte.
        work.spent() - 3 * file.len() as u64 - 64 * (spec.pitch() as u64 + 1)
    };
    let rgba = spec(64, 64, 6, 8, &rows);
    assert_eq!(counted(&rgba), 0);
    let dynamic = Spec {
        deflate: Deflate::Dynamic,
        ..spec(64, 64, 6, 8, &rows)
    };
    assert_eq!(counted(&dynamic), 3_000);
    let grey = spec(64, 64, 0, 8, &rows[..64 * 64]);
    assert_eq!(counted(&grey), 64 * 64 * 4);
    let work = Work::unbounded();
    let read = bgra_pixels(&rows, (64, 64), &work);
    assert!(matches!(read, Decoded::Rgba(_)));
    assert_eq!(work.spent(), 64 * 64 * 4);
}

/// An icon is counted as a glyph is: its fill, what is flat, and its pixels put in the atlas.
#[test]
fn an_icon_is_counted() {
    const SQUARE: IconData = IconData::new("square", 24.0, &["M4 4h16v16H4z"], None);
    let mut p = TextPainter::new(font());
    p.begin_frame(FirstDraws::Frame);
    let at = Rect {
        x: 10.0,
        y: 10.0,
        w: 48.0,
        h: 48.0,
    };
    assert_eq!(p.draw_icon(&mut Scene::default(), &SQUARE, at, INK), None);
    let work = Work::unbounded();
    assert!(icon::rasterise(&SQUARE, 48, &mut FillGrid::default(), &work).is_ok());
    assert!(work.spent() > 0);
    let pixels = 48 * 48 / 4;
    assert_eq!(p.frame_work.spent(), work.spent() + NEW_GLYPH_WORK + pixels);
}

/// Puts a bitmap of 60 px in `atlas`: what that cost.
fn put(atlas: &mut GlyphAtlas, icon: u32) -> u64 {
    let bitmap = Bitmap {
        w: 60,
        h: 60,
        left: 0,
        top: 0,
        data: vec![1; 60 * 60],
    };
    assert!(atlas.insert(IconKey { icon, px: 1 }, bitmap).is_some());
    atlas.take_work()
}

/// A queue of uploads that nobody takes is made one, and that is counted too.
#[test]
fn a_queue_made_one_is_counted() {
    let mut atlas = GlyphAtlas::new(64, 64);
    let pixels = 60 * 60 / 4;
    assert_eq!(put(&mut atlas, 0), pixels);
    for _ in 0..3 {
        atlas.begin_frame();
    }
    // One entry looked at and dropped, the atlas packed again, and then more than two atlases of
    // bytes in the queue: the two bitmaps and the atlas between them.
    let queued = 60 * 60 + 64 * 64 + 60 * 60;
    assert_eq!(
        put(&mut atlas, 1),
        pixels + 5 + 64 * 64 / 2 + queued / 2,
        "{queued} bytes"
    );
}

/// An atlas that grows or is packed again is counted to the glyph that needed the room.
#[test]
fn making_room_is_counted() {
    let mut atlas = GlyphAtlas::new(64, 128);
    let put = |atlas: &mut GlyphAtlas, icon: u32| {
        atlas.take_uploads();
        put(atlas, icon)
    };
    let pixels = 60 * 60 / 4;
    assert_eq!(put(&mut atlas, 0), pixels);
    // An atlas of 128 px made.
    assert_eq!(put(&mut atlas, 1), pixels + 128 * 128 / 8);
    assert_eq!(put(&mut atlas, 2), pixels);
    assert_eq!(put(&mut atlas, 3), pixels);
    for _ in 0..3 {
        atlas.begin_frame();
    }
    atlas.get(IconKey { icon: 0, px: 1 });
    // Four looked at, the one in use packed again.
    assert_eq!(put(&mut atlas, 4), pixels + 4 * 5 + 50 + 128 * 128 / 2);
}

/// A font that retires while its glyph is read is charged the most the glyph could have cost.
#[test]
fn a_retirement_is_counted() {
    let mut p = TextPainter::new(font());
    let layout = partly_cached(&mut p, "ba", 1);
    crate::font::panic_on_call(0);
    frame(&mut p, &layout, FirstDraws::Frame);
    assert!(p.fonts.primary().is_retired());
    assert_eq!(p.frame_work.spent(), Work::of_glyph(32.0).left());
}
