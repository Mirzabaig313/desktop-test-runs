//! A frame draws new glyphs up to its budget, whole lines only, and the frames end.

mod costs;
mod endings;
mod random;
mod times;
mod turns;

use framebind_render::testing;

use super::super::*;
use super::*;
use crate::raster::png::tests::fonts::{CbdtGlyph, with_cbdt};
use crate::raster::tests::with_glyphs;
use crate::raster::work::tests::fonts::zigzag;
use crate::test_support::{font, full_bytes, glyph_of, latin_bytes, png_rgba};

const INK: Rgba = Rgba(0, 0, 0, 255);

/// The size of the pages of kanji: 300 cost about 3,700,000 units.
const PAGE_PX: f32 = 100.0;

/// Where the pages are drawn.
const AT: (f32, f32) = (4.0, 4.0);

/// The points of an outline that costs a glyph near the most a grey one may.
const HOSTILE_POINTS: usize = 3_800;

/// `n` kanji of the fixture font, every fifth and then those between, so that simple ones and
/// full ones are mixed.
fn kanji(n: usize) -> String {
    let font = font();
    let all: Vec<char> = ('\u{4E00}'..='\u{9FFF}')
        .filter(|c| glyph_of(&font, *c).is_some())
        .collect();
    let mixed = (0..5).flat_map(|k| all[k..].iter().step_by(5));
    let text: String = mixed.take(n).collect();
    assert_eq!(text.chars().count(), n);
    text
}

/// A font of 80 letters that are bitmaps of 64 px, each its own, and a text of them all.
fn emoji_page() -> (Font, String) {
    let base = latin_bytes();
    let latin = Font::from_bytes(base.clone(), 0).expect("the font loads");
    let mut letters: Vec<(u16, char)> = ('!'..='~')
        .chain('\u{C0}'..='\u{FF}')
        .filter_map(|c| Some((glyph_of(&latin, c)?, c)))
        .collect();
    letters.sort_unstable();
    letters.dedup_by_key(|(glyph, _)| *glyph);
    let letters = &letters[..80];
    let pngs: Vec<Vec<u8>> = (0..80_u32)
        .map(|k| {
            let pixel = |i: u32| [(i * 7 + k) as u8, (i / 64) as u8, k as u8, 255];
            png_rgba(64, 64, &(0..64 * 64).flat_map(pixel).collect::<Vec<u8>>())
        })
        .collect();
    let glyphs: Vec<_> = letters
        .iter()
        .zip(&pngs)
        .map(|((glyph, _), png)| CbdtGlyph::of(*glyph, png, 0, 60))
        .collect();
    let font = Font::from_bytes(with_cbdt(&base, 64, &glyphs), 0).expect("the font loads");
    (font, letters.iter().map(|(_, c)| *c).collect())
}

/// The fixture font with each character of `text` drawn as `points` points up and down.
fn hostile_font(text: &str, points: usize) -> Font {
    let font = font();
    let outline = zigzag(points, 1, 1_000, points);
    let glyphs: Vec<(u16, &[u8])> = text
        .chars()
        .map(|c| (glyph_of(&font, c).expect("the font has it"), &outline[..]))
        .collect();
    Font::from_bytes(with_glyphs(&full_bytes(), &glyphs), 0).expect("the font loads")
}

fn page(p: &mut TextPainter, text: &str, px: f32) -> TextLayout {
    p.layout(text, &TextStyle::new(px), Some(px * 22.0))
}

/// Everything the scene holds of text, and its layers.
fn everything(scene: &Scene) -> impl PartialEq + std::fmt::Debug + use<> {
    let all = testing::instances(scene);
    let grey = all.glyphs.iter();
    let grey: Vec<_> = grey.map(|g| (g.bounds, g.uv, g.color, g.clip)).collect();
    let color = all.color_glyphs.iter();
    let color: Vec<_> = color.map(|g| (g.bounds, g.uv, g.opacity, g.clip)).collect();
    (grey, color, scene.batches())
}

/// The glyphs in `scene`, grey and in colour.
fn drawn(scene: &Scene) -> usize {
    let all = testing::instances(scene);
    all.glyphs.len() + all.color_glyphs.len()
}

/// The pixels of both atlases.
fn atlas_pixels(p: &TextPainter) -> (Vec<u8>, Option<Vec<u8>>) {
    let color = p.color_atlas().map(|atlas| atlas.pixels().to_vec());
    (p.atlas().pixels().to_vec(), color)
}

/// One frame that draws `layout`.
fn frame(p: &mut TextPainter, layout: &TextLayout, draws: FirstDraws) -> Scene {
    let mut scene = Scene::default();
    p.begin_frame(draws);
    p.draw_layout(&mut scene, layout, AT, INK);
    p.take_uploads();
    scene
}

/// The frames of a budget each that `layout` takes until none is owed, each checked: it starts
/// its last glyph below the budget, and one that owes draws a new one.
fn frames(p: &mut TextPainter, layout: &TextLayout, most: usize) -> Vec<Scene> {
    let mut scenes = Vec::new();
    loop {
        let before = p.rasterised();
        scenes.push(frame(p, layout, FirstDraws::Frame));
        assert!(p.frame_work.before_last[0] < FRAME_GLYPH_WORK);
        if !p.owes_glyphs() {
            return scenes;
        }
        assert!(p.frame_work.spent() >= FRAME_GLYPH_WORK);
        assert!(p.rasterised() > before, "a frame that owes draws one");
        assert!(scenes.len() < most, "the frames end");
    }
}

/// The frames that a budget each gives, worked out from what each new glyph of `layout` costs
/// a painter without one, in the order they are drawn.
fn counted_frames(p: &mut TextPainter, layout: &TextLayout) -> usize {
    let run = Run {
        px: layout.px,
        weight: layout.weight,
        zoom: None,
        color: INK,
        is_field: false,
        goes_first: false,
    };
    let (mut frames, mut spent, mut last) = (1, 0, 0);
    p.begin_frame(FirstDraws::All);
    for line in &layout.lines {
        let at = (AT.0, AT.1 + line.baseline);
        for glyph in line.glyphs.chunks(1) {
            p.push_glyphs(&mut Scene::default(), glyph, at, run, None);
            let cost = p.frame_work.spent() - last;
            last += cost;
            if cost > 0 && spent >= FRAME_GLYPH_WORK {
                frames += 1;
                spent = 0;
            }
            spent += cost;
        }
    }
    frames
}

/// What every page keeps to: the frames the counts say, the last one as an unbounded one draws
/// it, the same frames again, and no work once it is there. Returns the frames.
fn assert_page(font: impl Fn() -> Font, text: &str, px: f32) -> usize {
    let new = || TextPainter::new(font());
    let mut all = new();
    let layout = page(&mut all, text, px);
    let whole = frame(&mut all, &layout, FirstDraws::All);
    assert!(!all.owes_glyphs());

    let mut p = new();
    let scenes = frames(&mut p, &layout, 2_000);
    assert_eq!(scenes.len(), counted_frames(&mut new(), &layout));
    let last = scenes.last().expect("a frame");
    assert_eq!(everything(last), everything(&whole));
    assert!(atlas_pixels(&p) == atlas_pixels(&all), "the same pixels");

    let again = frames(&mut new(), &layout, 2_000);
    let again = again.iter().map(everything);
    assert!(scenes.iter().map(everything).eq(again), "the same frames");

    let drawn = p.rasterised();
    frame(&mut p, &layout, FirstDraws::Frame);
    assert!(!p.owes_glyphs());
    // Those without room are tried again now, as in any later frame.
    if p.unpackable.is_empty() {
        assert_eq!((p.rasterised(), p.frame_work.spent()), (drawn, 0));
    }
    scenes.len()
}

#[test]
fn a_page_of_kanji_comes_in_counted_frames() {
    for (px, least) in [(51.0, 2), (PAGE_PX, 3)] {
        let count = assert_page(font, &kanji(300), px);
        println!("300 kanji at {px} px: {count} frames");
        assert!(count >= least);
    }
}

#[test]
fn a_page_of_emoji_comes_in_counted_frames() {
    let (_, text) = emoji_page();
    let count = assert_page(|| emoji_page().0, &text, 51.0);
    println!("80 emoji at 51 px: {count} frames");
    assert!(count > 1);
}

/// 40 of the glyphs that `a_thousand_hostile_glyphs_come` draws in a release build.
#[test]
fn a_page_of_hostile_glyphs_comes() {
    let text = kanji(40);
    let count = assert_page(|| hostile_font(&text, HOSTILE_POINTS), &text, 32.0);
    println!("40 hostile glyphs at 32 px: {count} frames");
    assert!(count > 10);
}

/// They need more room than the atlas has, too.
#[test]
#[ignore = "slow in a debug build: run in release"]
fn a_thousand_hostile_glyphs_come() {
    let text = kanji(1_000);
    let count = assert_page(|| hostile_font(&text, HOSTILE_POINTS), &text, 32.0);
    println!("1,000 hostile glyphs at 32 px: {count} frames");
    assert!(count > 300);
}

/// A frame holds whole lines, from the top.
#[test]
fn a_line_that_waits_draws_nothing() {
    let mut all = TextPainter::new(font());
    let layout = page(&mut all, &kanji(300), PAGE_PX);
    let whole = frame(&mut all, &layout, FirstDraws::All);
    let mut p = TextPainter::new(font());
    let first = frame(&mut p, &layout, FirstDraws::Frame);
    assert!(p.owes_glyphs());
    let placed = |scene: &Scene| -> Vec<_> {
        let glyphs = testing::instances(scene).glyphs;
        glyphs.iter().map(|g| (g.bounds, g.uv)).collect()
    };
    let (first, whole) = (placed(&first), placed(&whole));
    let ends = layout.lines.iter().scan(0, |end, line| {
        *end += line.glyphs.len();
        Some(*end)
    });
    let ends: Vec<usize> = ends.collect();
    assert!(ends.contains(&first.len()), "whole lines: {}", first.len());
    assert!(first.len() < whole.len());
    assert_eq!(first[..], whole[..first.len()]);
}

/// Spends the budget of the frame that has begun.
fn spend_all(p: &mut TextPainter) {
    p.frame_work.spend(WINDOW_GLYPH_WORK);
}

/// The layout of `text`, whose first `cached` characters are in the atlas already.
fn partly_cached(p: &mut TextPainter, text: &str, cached: usize) -> TextLayout {
    let known: String = text.chars().take(cached).collect();
    let layout = p.layout(&known, &TextStyle::new(32.0), None);
    frame(p, &layout, FirstDraws::All);
    p.layout(text, &TextStyle::new(32.0), None)
}

#[test]
fn a_field_draws_the_glyphs_it_has() {
    let mut p = TextPainter::new(font());
    let layout = partly_cached(&mut p, "abcXYZ", 3);
    for (is_field, shown) in [(false, 0), (true, 3)] {
        p.begin_frame(FirstDraws::Frame);
        spend_all(&mut p);
        let mut scene = Scene::default();
        if is_field {
            p.draw_field_layout(&mut scene, &layout, AT, 1.0, INK, &mut TextTurn::default());
        } else {
            p.draw_layout(&mut scene, &layout, AT, INK);
        }
        assert_eq!(drawn(&scene), shown);
        assert!(p.owes_glyphs(), "either way the rest is owed");
    }
    assert_eq!(drawn(&frame(&mut p, &layout, FirstDraws::Frame)), 6);
    assert!(!p.owes_glyphs());
}

/// What is drawn after a line that is left out is placed as if the line were not there.
#[test]
fn a_waiting_line_leaves_no_layer() {
    let mut p = TextPainter::new(font());
    let layout = partly_cached(&mut p, "abcXYZ", 3);
    p.begin_frame(FirstDraws::Frame);
    spend_all(&mut p);
    let mut scene = Scene::default();
    p.draw_layout(&mut scene, &layout, AT, INK);
    assert!(scene.is_empty());
    // Over where the letters would be, it needs no layer of its own.
    let bounds = Rect {
        x: 0.0,
        y: 0.0,
        w: 200.0,
        h: 80.0,
    };
    scene.push_color_glyph(ColorGlyph {
        bounds,
        uv: bounds,
        opacity: 255,
    });
    scene.push_glyph(Glyph {
        bounds: Rect { x: 300.0, ..bounds },
        uv: bounds,
        color: INK,
    });
    assert_eq!(scene.batches().len(), 2, "one layer, a batch of each kind");
}

/// A window whose text is all new gets the larger budget, and it is one too.
#[test]
fn a_window_frame_draws_more() {
    let mut p = TextPainter::new(font());
    let layout = page(&mut p, &kanji(300), PAGE_PX);
    let whole = frame(&mut p, &layout, FirstDraws::Window);
    assert_eq!((drawn(&whole), p.owes_glyphs()), (300, false));
    let text = kanji(40);
    let mut p = TextPainter::new(hostile_font(&text, HOSTILE_POINTS));
    let layout = page(&mut p, &text, 32.0);
    frame(&mut p, &layout, FirstDraws::Window);
    assert!(p.owes_glyphs());
    assert!(p.frame_work.spent() >= WINDOW_GLYPH_WORK);
    assert!(p.frame_work.before_last[0] < WINDOW_GLYPH_WORK);
}

/// A line that moves sideways by parts of a pixel needs its letters at other positions: until
/// they are drawn it shows the ones it has, less than a pixel off.
#[test]
fn a_line_moving_sideways_stays() {
    let mut p = TextPainter::new(font());
    let layout = p.layout("Network", &TextStyle::new(32.0), None);
    frame(&mut p, &layout, FirstDraws::All);
    let draw = |p: &mut TextPainter, x: f32| {
        let mut scene = Scene::default();
        p.draw_layout(&mut scene, &layout, (x, 4.0), INK);
        testing::instances(&scene).glyphs
    };
    p.begin_frame(FirstDraws::Frame);
    spend_all(&mut p);
    let moved = draw(&mut p, 4.5);
    assert_eq!(moved.len(), 7);
    assert!(p.owes_glyphs(), "its own positions are owed");
    p.begin_frame(FirstDraws::Frame);
    let own = draw(&mut p, 4.5);
    assert!(!p.owes_glyphs());
    assert!(moved.iter().zip(&own).any(|(a, b)| a.uv != b.uv));
    for (a, b) in moved.iter().zip(&own) {
        assert!((a.bounds[0] - b.bounds[0]).abs() <= 1.0);
        assert_eq!(a.bounds[1], b.bounds[1]);
    }
}

/// A line that the clip shows a part of draws the letters that can show, and pays for no other.
#[test]
fn letters_outside_the_clip_are_not_drawn() {
    let text = kanji(300);
    let style = TextStyle::new(40.0);
    for scale in [1.0, 0.5] {
        let clip = Rect {
            x: 3_000.0,
            y: 0.0,
            w: 800.0,
            h: 100.0,
        };
        let draw = |p: &mut TextPainter| {
            let layout = p.layout(&text, &style, None);
            let mut scene = Scene::default();
            scene.push_clip(clip);
            p.begin_frame(FirstDraws::Frame);
            p.draw_layout_scaled(&mut scene, &layout, (0.0, 4.0), scale, INK);
            scene
        };
        let mut p = TextPainter::new(font());
        let scene = draw(&mut p);
        assert!(!p.owes_glyphs());
        // Those in the clip, and the 4 em on each side.
        let within = (800.0 / (40.0 * scale)) as usize;
        let looked_at = within..=within + 2 * 4 + 2;
        assert!(looked_at.contains(&p.rasterised()), "{}", p.rasterised());
        let mut whole = TextPainter::new(font());
        whole.draw_every_line = true;
        while drawn(&draw(&mut whole)) == 0 || whole.owes_glyphs() {}
        let places = |scene: &Scene| -> Vec<_> {
            let glyphs = testing::instances(scene).glyphs;
            glyphs.iter().map(|g| (g.bounds, g.clip)).collect()
        };
        assert_eq!(places(&scene), places(&draw(&mut whole)));
    }
}

/// An icon is drawn whatever is left, and counts.
#[test]
fn an_icon_counts_and_never_waits() {
    const SQUARE: IconData = IconData::new("square", 24.0, &["M4 4h16v16H4z"], None);
    let mut p = TextPainter::new(font());
    p.begin_frame(FirstDraws::Frame);
    spend_all(&mut p);
    let spent = p.frame_work.spent();
    let mut scene = Scene::default();
    let at = Rect {
        x: 10.0,
        y: 10.0,
        w: 24.0,
        h: 24.0,
    };
    assert_eq!(p.draw_icon(&mut scene, &SQUARE, at, INK), None);
    assert_eq!(drawn(&scene), 1);
    assert!(p.frame_work.spent() > spent);
    assert!(!p.owes_glyphs());
}

/// The second scene of a frame, built because the atlas was packed again, has what the first
/// left of the budget.
#[test]
fn a_second_scene_shares_the_budget() {
    let mut p = TextPainter::new(font());
    let layout = page(&mut p, &kanji(300), PAGE_PX);
    let first = frame(&mut p, &layout, FirstDraws::Frame);
    let rasterised = p.rasterised();
    let mut second = Scene::default();
    p.draw_layout(&mut second, &layout, AT, INK);
    assert_eq!(p.rasterised(), rasterised);
    assert_eq!(everything(&second), everything(&first));
    assert!(p.owes_glyphs());
}
