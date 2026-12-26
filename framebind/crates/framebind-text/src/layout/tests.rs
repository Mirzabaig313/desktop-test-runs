use super::room::UNPACKABLE_RETRY_FRAMES;
use super::*;
use crate::test_support::font;
use framebind_render::color::Rgba;
use framebind_render::scene::{Kind, Scene};
use framebind_render::testing;

use crate::atlas::Bitmap;

const WHITE: Rgba = Rgba(255, 255, 255, 255);

#[test]
fn draw_pushes_one_glyph_per_visible_shaped_glyph() {
    let mut p = TextPainter::new(font());
    let mut scene = Scene::default();
    p.draw(&mut scene, "Network", (10.0, 50.0), 32.0, WHITE);
    let inst = testing::instances(&scene);
    assert_eq!(inst.glyphs.len(), 7);
    assert!(!p.atlas_mut().take_uploads().is_empty());
}

#[test]
fn with_atlas_sets_the_atlas_size() {
    let mut p = TextPainter::with_atlas(font(), 64, 128);
    assert_eq!(p.atlas().size(), 64);
    let mut scene = Scene::default();
    p.draw(&mut scene, "Network", (10.0, 50.0), 32.0, WHITE);
    assert_eq!(p.atlas().size(), 128, "grows up to max");
    assert_eq!(testing::instances(&scene).glyphs.len(), 7);
}

#[test]
fn missing_glyph_renders_notdef() {
    let mut p = TextPainter::new(font());
    let mut scene = Scene::default();
    // The fixture font's `.notdef` (glyph 0) is empty: its `glyf` entry
    // has no bytes. The missing character shapes to it and draws nothing.
    assert_eq!(crate::shape(p.fonts.primary(), "\u{1F600}", 32.0)[0].id, 0);
    p.draw(&mut scene, "\u{1F600}", (0.0, 40.0), 32.0, WHITE);
    assert_eq!(testing::instances(&scene).glyphs.len(), 0);
}

#[test]
fn spaces_push_nothing() {
    let mut p = TextPainter::new(font());
    let mut scene = Scene::default();
    p.draw(&mut scene, "   ", (0.0, 40.0), 32.0, WHITE);
    assert_eq!(testing::instances(&scene).glyphs.len(), 0);
}

#[test]
fn glyph_bounds_are_aligned_and_match_uv_size() {
    let mut p = TextPainter::new(font());
    let mut scene = Scene::default();
    p.draw(&mut scene, "Mm", (10.4, 50.7), 24.0, WHITE);
    for g in testing::instances(&scene).glyphs {
        assert_eq!(g.bounds[0].fract(), 0.0);
        assert_eq!(g.bounds[1].fract(), 0.0);
        assert_eq!((g.bounds[2], g.bounds[3]), (g.uv[2], g.uv[3]));
    }
}

#[test]
fn same_text_twice_rasterises_once() {
    let mut p = TextPainter::new(font());
    let mut scene = Scene::default();
    p.draw(&mut scene, "Network", (10.0, 50.0), 32.0, WHITE);
    let first = p.atlas_mut().take_uploads().len();
    p.draw(&mut scene, "Network", (10.0, 50.0), 32.0, WHITE);
    assert!(first > 0);
    assert!(p.atlas_mut().take_uploads().is_empty());
}

use crate::test_support::{EMOJI_PPEM, emoji_collection, emoji_font_bytes, emoji_pixels};
use framebind_render::backend::{Atlas, TextureUpload};

const EMOJI_PX: f32 = EMOJI_PPEM as f32;

fn emoji_painter() -> TextPainter {
    TextPainter::with_collection(emoji_collection(&["color.ttf"]))
}

#[test]
fn color_glyph_goes_to_rgba_atlas() {
    let mut p = TextPainter::new(Font::from_bytes(emoji_font_bytes(true), 0).expect("font"));
    let mut scene = Scene::default();
    p.draw(
        &mut scene,
        "\u{1F600}",
        (10.0, 40.0),
        EMOJI_PX,
        Rgba(0, 255, 0, 255),
    );
    let inst = testing::instances(&scene);
    assert_eq!(inst.glyphs.len(), 0, "no grey glyph for an emoji");
    assert_eq!(inst.color_glyphs.len(), 1);
    let g = inst.color_glyphs[0];
    assert_eq!((g.bounds[2], g.bounds[3]), (8.0, 6.0));
    assert_eq!((g.uv[2], g.uv[3]), (8.0, 6.0));
    // The text color does not tint it.
    assert_eq!(g.opacity, 1.0);
    let atlas = p.color_atlas().expect("color atlas");
    assert_eq!(atlas.bytes_per_pixel(), 4);
    // The atlas holds the bitmap's straight RGBA texels where the uv says.
    let ups = p.take_uploads();
    let region = ups
        .iter()
        .find_map(|u| match u {
            TextureUpload::ColorRegion {
                x,
                y,
                w: 8,
                h: 6,
                data,
            } if (*x as f32, *y as f32) == (g.uv[0], g.uv[1]) => Some(data.clone()),
            _ => None,
        })
        .expect("the emoji's color region");
    assert_eq!(region, emoji_pixels());
    // Its stream starts with a color resize; the grey stream is untouched by it.
    let first_color = ups.iter().find(|u| u.atlas() == Some(Atlas::Color));
    assert!(matches!(first_color, Some(TextureUpload::ColorResize(_))));
    assert!(
        ups.iter()
            .filter(|u| u.atlas() == Some(Atlas::Grey))
            .all(|u| !matches!(u, TextureUpload::Region { w: 8, h: 6, .. }))
    );
    // Drawn again, it comes from the cache.
    p.draw(&mut scene, "\u{1F600}", (10.0, 40.0), EMOJI_PX, WHITE);
    assert!(p.take_uploads().is_empty());
}

#[test]
fn rgba_atlas_created_lazily() {
    let mut p = emoji_painter();
    let mut scene = Scene::default();
    p.draw(&mut scene, "Network", (0.0, 40.0), 24.0, WHITE);
    assert!(p.color_atlas().is_none(), "no color atlas for plain text");
    assert!(
        p.take_uploads()
            .iter()
            .all(|u| u.atlas() == Some(Atlas::Grey))
    );
    p.draw(&mut scene, "ok \u{1F44D}", (0.0, 80.0), EMOJI_PX, WHITE);
    let atlas = p.color_atlas().expect("made by the first emoji");
    // 1 MiB to start (512 px of RGBA), growing to at most 4 MiB.
    assert_eq!(atlas.size(), 512);
    assert_eq!(atlas.max_size(), 1024);
    // A new GPU texture gets both atlases again, each from a resize.
    p.take_uploads();
    p.reupload_all();
    let ups = p.take_uploads();
    assert!(ups.contains(&TextureUpload::Resize(p.atlas().size())));
    assert!(ups.contains(&TextureUpload::ColorResize(512)));
}

#[test]
fn mixed_text_emits_both_glyph_kinds() {
    let mut p = emoji_painter();
    let mut scene = Scene::default();
    let text = "Hi \u{1F600} \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} \u{1F1E9}\u{1F1EA}!";
    let layout = p.layout(
        text,
        &TextStyle {
            size: EMOJI_PX,
            ..TextStyle::default()
        },
        None,
    );
    p.draw_layout(&mut scene, &layout, (5.0, 5.0), Rgba(10, 20, 30, 128));
    let inst = testing::instances(&scene);
    // "H", "i", "!" are grey; 😀, the three people and the two regional indicators are
    // color (this test font has no ligatures).
    assert_eq!(inst.glyphs.len(), 3);
    assert_eq!(inst.color_glyphs.len(), 6);
    // Opacity follows the text color's alpha; grey glyphs keep their color.
    for g in &inst.color_glyphs {
        assert!((g.opacity - 128.0 / 255.0).abs() < 1e-6);
    }
    // Grey glyphs first, then the color glyphs, all in one layer.
    let kinds: Vec<Kind> = scene.batches().iter().map(|b| b.kind).collect();
    assert_eq!(kinds, [Kind::Glyph, Kind::ColorGlyph]);
    // Color glyphs are not placed by sub-pixel buckets: one atlas entry for all six.
    assert_eq!(p.color_atlas().expect("atlas").len(), 1);
}

#[test]
fn unpaintable_colr_font_draws_monochrome_outlines() {
    let mut p = TextPainter::with_collection(emoji_collection(&["colrv1.ttf"]));
    let mut scene = Scene::default();
    p.draw(
        &mut scene,
        "\u{1F600}\u{1F44D}",
        (0.0, 40.0),
        EMOJI_PX,
        WHITE,
    );
    let inst = testing::instances(&scene);
    // Its COLR table has no palette and cannot be painted: the outlines draw in the
    // text color instead, and never as .notdef or an empty box.
    assert_eq!(inst.color_glyphs.len(), 0);
    assert_eq!(inst.glyphs.len(), 2);
    assert!(p.color_atlas().is_none());
    let fonts = glyph_ids(&mut p, "\u{1F600}");
    assert!(fonts.iter().all(|&(f, id)| f != 0 && id != 0), "{fonts:?}");
}

#[test]
fn atlas_generation_covers_both_atlases() {
    let mut p = TextPainter::with_collection(emoji_collection(&["color.ttf"]));
    let start = p.atlas_generation();
    let mut scene = Scene::default();
    p.draw(&mut scene, "\u{1F600}", (0.0, 40.0), EMOJI_PX, WHITE);
    assert_eq!(
        p.atlas_generation(),
        start,
        "making the color atlas moves nothing"
    );
    // Fill the color atlas with stale entries at many sizes, then force a repack.
    let mut px = 40.0;
    let mut repacked = false;
    for frame in 0..400 {
        p.atlas_mut().begin_frame();
        p.draw(&mut scene, "\u{1F600}", (0.0, 40.0), px, WHITE);
        px += 7.0;
        if p.atlas_generation() != start {
            repacked = frame > 0;
            break;
        }
    }
    assert!(repacked, "a color repack changes the combined generation");
    assert_eq!(p.atlas().generation(), 0, "the grey atlas did not move");
}

fn glyph_ids(p: &mut TextPainter, text: &str) -> Vec<(u32, u16)> {
    let l = p.layout(text, &TextStyle::default(), None);
    l.lines
        .iter()
        .flat_map(|x| x.glyphs.iter().map(|g| (g.font, g.id)))
        .collect()
}

/// The real system emoji font, when there is one: macOS's Apple Color Emoji (sbix), or the
/// file `UI_TEXT_EMOJI_FONT` names (e.g. a CBDT Noto Color Emoji). Never checked in.
#[test]
#[ignore = "reads a large system font file"]
fn system_emoji_font_draws_in_color() {
    let path = std::env::var_os("UI_TEXT_EMOJI_FONT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "/System/Library/Fonts/Apple Color Emoji.ttc".into());
    let Ok(font) = Font::load_file(&path) else {
        eprintln!("skipped: no emoji font at {}", path.display());
        return;
    };
    let mut p = TextPainter::new(font);
    let mut scene = Scene::default();
    p.draw(&mut scene, "\u{1F600}\u{1F44D}", (0.0, 60.0), 48.0, WHITE);
    let inst = testing::instances(&scene);
    assert_eq!(inst.color_glyphs.len(), 2, "{} grey", inst.glyphs.len());
    // About one em tall, standing on the baseline (y = 60).
    for g in &inst.color_glyphs {
        let [_, y, _, h] = g.bounds;
        assert!((24.0..=72.0).contains(&h), "{:?}", g.bounds);
        assert!(y < 60.0 && y + h > 50.0, "{:?}", g.bounds);
    }
    let ups = p.take_uploads();
    let colorful = ups.iter().any(|u| match u {
        TextureUpload::ColorRegion { data, .. } => data
            .chunks(4)
            .any(|t| t[3] > 0 && (t[0] != t[1] || t[1] != t[2])),
        _ => false,
    });
    assert!(colorful, "the emoji pixels are not grey");
}

/// The straight RGBA texels of the color region uploaded for `g` (a color glyph instance).
fn color_texels(
    ups: &[TextureUpload],
    g: &framebind_render::instances::ColorGlyphInstance,
) -> Vec<u8> {
    let (w, h) = (g.uv[2] as u32, g.uv[3] as u32);
    ups.iter()
        .find_map(|u| match u {
            TextureUpload::ColorRegion {
                x,
                y,
                w: rw,
                h: rh,
                data,
            } if (*x as f32, *y as f32, *rw, *rh) == (g.uv[0], g.uv[1], w, h) => Some(data.clone()),
            _ => None,
        })
        .expect("the glyph's color region")
}

#[test]
fn downscaled_bitmaps_have_no_dark_fringes() {
    // An opaque red disc on transparent black, in a strike 3x the drawn size.
    let side = 30u32;
    let disc = red_disc(side);
    let font = crate::test_support::sbix_font_bytes(96, side, side, &disc);
    let mut p = TextPainter::new(Font::from_bytes(font, 0).expect("font"));
    let mut scene = Scene::default();
    p.draw(&mut scene, "\u{1F600}", (0.0, 40.0), 32.0, WHITE);
    let inst = testing::instances(&scene);
    assert_eq!(inst.color_glyphs.len(), 1);
    let g = inst.color_glyphs[0];
    assert!(
        (9.0..=11.0).contains(&g.uv[2]),
        "about 10 px wide: {:?}",
        g.uv
    );
    let texels = color_texels(&p.take_uploads(), &g);
    let mut edge = 0;
    for t in texels.chunks(4) {
        if t[3] == 0 {
            continue;
        }
        if t[3] < 255 {
            edge += 1;
        }
        // Straight color stays the disc's red; only alpha falls off at the edge.
        assert!(t[0] >= 253 && t[1] <= 2 && t[2] <= 2, "fringe texel {t:?}");
    }
    assert!(edge > 0, "the edge is anti-aliased");
}

#[test]
fn cbdt_glyphs_decode_with_their_bearings() {
    for big in [false, true] {
        let font = crate::test_support::cbdt_font_bytes(big, 2, 5);
        let font = Font::from_bytes(font, 0).expect("font");
        assert_eq!(font.color_format(), ColorFormat::Bitmap);
        let mut p = TextPainter::new(font);
        let mut scene = Scene::default();
        p.draw(&mut scene, "\u{1F600}", (10.0, 40.0), EMOJI_PX, WHITE);
        let inst = testing::instances(&scene);
        assert_eq!(
            inst.color_glyphs.len(),
            1,
            "format {}",
            if big { 18 } else { 17 }
        );
        let g = inst.color_glyphs[0];
        // Two pixels right of the pen, its top five above the baseline.
        assert_eq!(g.bounds, [12.0, 35.0, 8.0, 6.0]);
        assert_eq!(color_texels(&p.take_uploads(), &g), emoji_pixels());
    }
}

/// A font with `COLR` versions 0 and 1: 😀 is "O" with a version 1 paint (red at half alpha) and
/// a version 0 layer (the foreground), 👍 is "I" with a red version 0 layer, and 🎉 is "H" with a
/// version 0 layer in the foreground.
fn both_versions_font() -> Font {
    Font::from_bytes(crate::test_support::both_versions_font_bytes(), 0).expect("font")
}

#[test]
fn colr_glyphs_paint_from_version_1_else_0() {
    let font = both_versions_font();
    assert_eq!(font.color_format(), ColorFormat::Layers);
    let mut p = TextPainter::new(font);
    let mut scene = Scene::default();
    // Text color green: it must not show through a foreground layer.
    p.draw(
        &mut scene,
        "\u{1F600}\u{1F44D}\u{1F389}",
        (0.0, 40.0),
        32.0,
        Rgba(0, 255, 0, 255),
    );
    let inst = testing::instances(&scene);
    assert_eq!((inst.color_glyphs.len(), inst.glyphs.len()), (3, 0));
    let ups = p.take_uploads();
    let inside = |g, alpha: std::ops::RangeInclusive<u8>| -> Vec<[u8; 3]> {
        color_texels(&ups, g)
            .chunks(4)
            // Only the inside, not the antialiased edge.
            .filter(|t| alpha.contains(&t[3]))
            .map(|t| [t[0], t[1], t[2]])
            .collect()
    };
    let only = |colors: &[[u8; 3]], color: [u8; 3]| {
        !colors.is_empty() && colors.iter().all(|&c| c == color)
    };
    // 😀 has a version 1 paint, so it is red at half alpha, not the version 0 foreground.
    let face = inside(&inst.color_glyphs[0], 120..=136);
    assert!(only(&face, [255, 0, 0]), "{face:?}");
    assert!(inside(&inst.color_glyphs[0], 250..=255).is_empty());
    // 👍 has version 0 layers only.
    let thumbs = inside(&inst.color_glyphs[1], 250..=255);
    assert!(only(&thumbs, [255, 0, 0]), "{thumbs:?}");
    let party = inside(&inst.color_glyphs[2], 250..=255);
    assert!(only(&party, [0, 0, 0]), "{party:?}");
    assert!(!p.emoji_without_color());
}

#[test]
fn unpaintable_colr_outlines_are_not_reported() {
    // Only an emoji that draws nothing at all is reported (see
    // `bad_colr_falls_back_to_outline_then_diagnostic`); these outlines draw.
    let mut p = TextPainter::with_collection(emoji_collection(&["colrv1.ttf"]));
    let mut scene = Scene::default();
    p.draw(&mut scene, "plain", (0.0, 40.0), EMOJI_PX, WHITE);
    assert!(!p.emoji_without_color());
    p.draw(&mut scene, "\u{1F600}", (0.0, 40.0), EMOJI_PX, WHITE);
    assert!(!p.emoji_without_color());
    // A color emoji font never reports it.
    let mut p = emoji_painter();
    p.draw(&mut scene, "\u{1F600}", (0.0, 40.0), EMOJI_PX, WHITE);
    assert!(!p.emoji_without_color());
}

use crate::test_support::{NOTO_COLRV1, NOTO_EMOJI, noto_colrv1_bytes, with_colr_patched};

/// The size the COLRv1 tests draw at, with the baseline at y = [`BASELINE`].
const NOTO_PX: f32 = 48.0;
const BASELINE: f32 = 60.0;

/// A painter whose only emoji family is the Noto COLRv1 subset.
fn noto_painter() -> TextPainter {
    TextPainter::with_collection(emoji_collection(&[NOTO_COLRV1]))
}

/// Draws `text` at [`NOTO_PX`] and returns the color glyphs it pushed with their straight
/// RGBA texels, and how many grey glyphs it pushed.
fn draw_colored(
    p: &mut TextPainter,
    text: &str,
) -> (
    Vec<(framebind_render::instances::ColorGlyphInstance, Vec<u8>)>,
    usize,
) {
    let mut scene = Scene::default();
    p.draw(&mut scene, text, (0.0, BASELINE), NOTO_PX, WHITE);
    let inst = testing::instances(&scene);
    let ups = p.take_uploads();
    let color = inst
        .color_glyphs
        .iter()
        .map(|g| (*g, color_texels(&ups, g)))
        .collect();
    (color, inst.glyphs.len())
}

/// Hue in degrees of a straight RGB texel, or `None` when it is nearly grey.
fn hue(t: &[u8]) -> Option<f32> {
    let [r, g, b] = [t[0], t[1], t[2]].map(f32::from);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    if max - min < 48.0 {
        return None;
    }
    let d = max - min;
    let h = if max == r {
        60.0 * ((g - b) / d)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    Some(h.rem_euclid(360.0))
}

/// The centre of the most common 10° hue bin among the opaque, colorful texels.
fn dominant_hue(texels: &[u8]) -> f32 {
    let mut bins = [0usize; 36];
    for t in texels.chunks(4).filter(|t| t[3] == 255) {
        if let Some(h) = hue(t) {
            bins[(h / 10.0) as usize % 36] += 1;
        }
    }
    let best = (0..36).max_by_key(|&i| bins[i]).unwrap_or(0);
    best as f32 * 10.0 + 5.0
}

fn is_red(h: f32) -> bool {
    !(15.0..=345.0).contains(&h)
}

#[test]
fn colrv1_emoji_draw_in_color() {
    let mut p = noto_painter();
    for emoji in NOTO_EMOJI {
        let (color, grey) = draw_colored(&mut p, emoji);
        assert_eq!((color.len(), grey), (1, 0), "{emoji}: one color glyph");
        let (g, texels) = &color[0];
        let [x, y, w, h] = g.bounds;
        assert_eq!((w, h), (g.uv[2], g.uv[3]), "{emoji}");
        assert!(w > 0.0 && h > 0.0, "{emoji}: not empty");
        let atlas = p.color_atlas().expect("color atlas").size() as f32;
        assert!(g.uv[0] + w <= atlas && g.uv[1] + h <= atlas, "{emoji}");
        // About one em, standing on the baseline with its descender below it.
        assert!(
            (NOTO_PX * 0.8..=NOTO_PX * 1.4).contains(&h),
            "{emoji}: {:?}",
            g.bounds
        );
        assert!(
            y < BASELINE - NOTO_PX * 0.6 && y + h > BASELINE,
            "{emoji}: {:?}",
            g.bounds
        );
        assert!(
            (-3.0..=NOTO_PX * 0.5).contains(&x),
            "{emoji}: {:?}",
            g.bounds
        );
        let (w, h) = (w as usize, h as usize);
        assert_eq!(texels.len(), w * h * 4);
        // The 1 px padding: nothing is cut off at the edges.
        for (i, t) in texels.chunks(4).enumerate() {
            let (tx, ty) = (i % w, i / w);
            if tx == 0 || ty == 0 || tx == w - 1 || ty == h - 1 {
                assert_eq!(t[3], 0, "{emoji}: edge texel ({tx}, {ty}) is painted");
            }
        }
        let opaque: Vec<[u8; 3]> = texels
            .chunks(4)
            .filter(|t| t[3] == 255)
            .map(|t| [t[0], t[1], t[2]])
            .collect();
        assert!(
            opaque.len() * 5 > w * h,
            "{emoji}: mostly painted, {} of {}",
            opaque.len(),
            w * h
        );
        let mut distinct = opaque.clone();
        distinct.sort_unstable();
        distinct.dedup();
        assert!(distinct.len() >= 2, "{emoji}: {distinct:?}");
        // Straight alpha: a transparent texel carries no color.
        assert!(
            texels.chunks(4).all(|t| t[3] > 0 || t[..3] == [0, 0, 0]),
            "{emoji}"
        );
    }
    assert!(!p.emoji_without_color());
}

#[test]
fn dominant_colors_match() {
    let mut p = noto_painter();
    let mut texels = |emoji: &str| draw_colored(&mut p, emoji).0.remove(0).1;
    let smile = dominant_hue(&texels("\u{1F600}"));
    assert!((30.0..=60.0).contains(&smile), "😀 is yellow: {smile}");
    let heart = dominant_hue(&texels("\u{2764}\u{FE0F}"));
    assert!(is_red(heart), "❤️ is red: {heart}");
    let rocket = texels("\u{1F680}");
    let opaque: Vec<&[u8]> = rocket.chunks(4).filter(|t| t[3] == 255).collect();
    let light_grey = opaque
        .iter()
        .filter(|t| hue(t).is_none() && t[0] >= 150)
        .count();
    let red = opaque.iter().filter(|t| hue(t).is_some_and(is_red)).count();
    assert!(
        light_grey * 10 > opaque.len(),
        "🚀 has white or grey: {light_grey}"
    );
    assert!(red * 50 > opaque.len(), "🚀 has red: {red}");
}

#[test]
fn zwj_family_draws_one_glyph() {
    let mut p = noto_painter();
    let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
    let ids = glyph_ids(&mut p, family);
    assert_eq!(ids.len(), 1, "one ligature: {ids:?}");
    let (color, grey) = draw_colored(&mut p, family);
    assert_eq!((color.len(), grey), (1, 0));
    // The ligature glyph, not the first person's.
    let one = glyph_ids(&mut p, "\u{1F468}");
    assert_ne!(ids[0].1, one[0].1, "family {ids:?} vs person {one:?}");
}

#[test]
fn skin_tone_modifier_changes_colors() {
    let mut p = noto_painter();
    let plain = glyph_ids(&mut p, "\u{1F44D}");
    let toned = glyph_ids(&mut p, "\u{1F44D}\u{1F3FD}");
    assert_eq!((plain.len(), toned.len()), (1, 1), "{plain:?} {toned:?}");
    assert_ne!(plain[0].1, toned[0].1, "the modifier picks another glyph");
    let mean = |texels: &[u8]| {
        let opaque: Vec<&[u8]> = texels.chunks(4).filter(|t| t[3] == 255).collect();
        let n = opaque.len().max(1) as f32;
        [0, 1, 2].map(|c| opaque.iter().map(|t| f32::from(t[c])).sum::<f32>() / n)
    };
    let a = mean(&draw_colored(&mut p, "\u{1F44D}").0[0].1);
    let b = mean(&draw_colored(&mut p, "\u{1F44D}\u{1F3FD}").0[0].1);
    let distance = a
        .iter()
        .zip(&b)
        .map(|(x, y)| (x - y).powi(2))
        .sum::<f32>()
        .sqrt();
    assert!(distance > 30.0, "{a:?} vs {b:?}");
}

#[test]
fn keycap_draws() {
    let mut p = noto_painter();
    let keycap = "1\u{FE0F}\u{20E3}";
    let ids = glyph_ids(&mut p, keycap);
    assert_eq!(ids.len(), 1, "{ids:?}");
    let (color, grey) = draw_colored(&mut p, keycap);
    assert_eq!((color.len(), grey), (1, 0));
    // Not the plain digit: the keycap has its square around it.
    let digit = char_glyph(
        &Font::from_bytes(noto_colrv1_bytes(), 0).expect("font"),
        '1',
    );
    assert_ne!(ids[0].1, digit);
}

#[test]
fn colrv1_drawn_once_per_size() {
    let mut p = noto_painter();
    let mut scene = Scene::default();
    p.draw(&mut scene, "\u{1F600}", (0.0, BASELINE), NOTO_PX, WHITE);
    assert_eq!(p.rasterised, 1);
    p.draw(
        &mut scene,
        "\u{1F600}\u{1F600}",
        (0.0, BASELINE),
        NOTO_PX,
        WHITE,
    );
    assert_eq!(p.rasterised, 1, "from the atlas");
    p.draw(&mut scene, "\u{1F600}", (0.0, BASELINE), 32.0, WHITE);
    assert_eq!(p.rasterised, 2, "a new size");
    p.draw(&mut scene, "\u{1F600}", (3.3, BASELINE), 32.0, WHITE);
    assert_eq!(p.rasterised, 2, "one entry for every sub-pixel position");
    assert_eq!(p.color_atlas().expect("color atlas").len(), 2);
}

/// The COLR header field at `at` (an Offset32) set to `value`.
fn set_u32(colr: &mut [u8], at: usize, value: u32) {
    colr[at..at + 4].copy_from_slice(&value.to_be_bytes());
}

fn get_u32(colr: &[u8], at: usize) -> usize {
    u32::from_be_bytes([colr[at], colr[at + 1], colr[at + 2], colr[at + 3]]) as usize
}

/// The COLRv1 header's baseGlyphListOffset and clipListOffset.
const BASE_GLYPH_LIST: usize = 14;
const CLIP_LIST: usize = 22;

#[test]
fn bad_colr_falls_back_to_outline_then_diagnostic() {
    let noto = noto_colrv1_bytes();
    // A header ttf-parser cannot read, and paint offsets that lead nowhere (the table
    // reads, but nothing paints).
    let unreadable = with_colr_patched(&noto, |colr| {
        set_u32(colr, BASE_GLYPH_LIST, 0xFFFF_FF00);
    });
    let unpainted = with_colr_patched(&noto, |colr| {
        let list = get_u32(colr, BASE_GLYPH_LIST);
        let count = get_u32(colr, list);
        for r in 0..count {
            set_u32(colr, list + 4 + 6 * r + 2, 0x00FF_FFFF);
        }
    });
    for bytes in [unreadable, unpainted] {
        let mut p = TextPainter::new(Font::from_bytes(bytes, 0).expect("font"));
        let (color, grey) = draw_colored(&mut p, "\u{1F600}");
        // Noto's base glyphs have empty outlines: nothing to draw, so it is reported.
        assert_eq!((color.len(), grey), (0, 0));
        assert!(p.color_atlas().is_none());
        assert!(p.emoji_without_color(), "reported");
        assert!(!p.emoji_without_color(), "once");
    }
    // A COLRv1 glyph that paints nothing but has an outline: the outline draws, in the
    // text color, and nothing is reported.
    let (base, _) = crate::test_support::emoji_base(&[]);
    let o = crate::test_support::latin_glyph('O');
    let colr = crate::test_support::colr_v1_list_table(&[(o, 0x00FF_FFFF)]);
    let cpal = crate::test_support::cpal_table(&[[255, 0, 0, 255]]);
    let with_colr = crate::test_support::with_table(&base, b"COLR", &colr);
    let font = Font::from_bytes(
        crate::test_support::with_table(&with_colr, b"CPAL", &cpal),
        0,
    )
    .expect("font");
    assert_eq!(font.color_format(), ColorFormat::ColrV1);
    let mut p = TextPainter::new(font);
    let (color, grey) = draw_colored(&mut p, "\u{1F600}");
    assert_eq!((color.len(), grey), (0, 1));
    assert!(!p.emoji_without_color());
}

#[test]
fn colrv1_without_a_clip_list_uses_the_painted_bounds() {
    let mut p = noto_painter();
    let (clipped, _) = draw_colored(&mut p, "\u{1F600}");
    let bytes = with_colr_patched(&noto_colrv1_bytes(), |colr| set_u32(colr, CLIP_LIST, 0));
    let mut p = TextPainter::new(Font::from_bytes(bytes, 0).expect("font"));
    let (color, grey) = draw_colored(&mut p, "\u{1F600}");
    assert_eq!((color.len(), grey), (1, 0));
    let (g, texels) = &color[0];
    let w = g.bounds[2] as usize;
    let h = texels.len() / 4 / w;
    for (i, t) in texels.chunks(4).enumerate() {
        let (tx, ty) = (i % w, i / w);
        if tx == 0 || ty == 0 || tx == w - 1 || ty == h - 1 {
            assert_eq!(t[3], 0, "edge texel ({tx}, {ty}) is painted");
        }
    }
    // The outlines' boxes are at least as big as the font's clip box, and not much bigger.
    let c = clipped[0].0.bounds;
    assert!(
        g.bounds[2] >= c[2] - 2.0 && g.bounds[2] <= c[2] * 1.5,
        "{:?} vs {c:?}",
        g.bounds
    );
    assert!(
        g.bounds[3] >= c[3] - 2.0 && g.bounds[3] <= c[3] * 1.5,
        "{:?} vs {c:?}",
        g.bounds
    );
    assert!(dominant_hue(texels) >= 30.0 && dominant_hue(texels) <= 60.0);
}

#[test]
fn emoji_without_color_stays_false_for_colrv1() {
    let mut p = noto_painter();
    let mut scene = Scene::default();
    for emoji in NOTO_EMOJI {
        p.draw(&mut scene, emoji, (0.0, BASELINE), NOTO_PX, WHITE);
        p.draw(&mut scene, emoji, (0.0, BASELINE), 20.0, WHITE);
    }
    assert!(p.color_atlas().is_some());
    assert!(!p.emoji_without_color());
}

/// Prints how long one 48 px COLRv1 emoji takes to rasterise (run in release with
/// `--nocapture`; there is no timed assertion).
#[test]
fn colrv1_rasterise_time() {
    let font = Font::from_bytes(noto_colrv1_bytes(), 0).expect("font");
    let mut scratch = RasterScratch::default();
    let rounds = if cfg!(debug_assertions) { 1 } else { 50 };
    let mut total = std::time::Duration::ZERO;
    let mut drawn = 0;
    for emoji in NOTO_EMOJI {
        let ids = crate::shape(&font, emoji, NOTO_PX);
        let glyph = ids[0].id;
        let start = std::time::Instant::now();
        for _ in 0..rounds {
            let look = weight::Raster::default();
            let request = RasterRequest {
                glyph,
                px: NOTO_PX,
                bucket: 0,
                weight: weight::REGULAR,
                format: ColorFormat::ColrV1,
                max_grey_px: MAX_GREY_ATLAS_PX,
            };
            let raster = rasterise(&font, &mut scratch, &request, &look);
            assert!(matches!(raster, Some(Raster::Color(_))), "{emoji}");
        }
        let each = start.elapsed() / rounds;
        println!("COLRv1 {emoji} at {NOTO_PX} px: {each:?}");
        total += each;
        drawn += 1;
    }
    println!("COLRv1 mean at {NOTO_PX} px: {:?}", total / drawn);
}

#[test]
fn oversized_grey_glyph_is_never_rasterised() {
    // A 64 px atlas and a 200 px "M": it can never fit, so it is not rasterised into a
    // bitmap at all, and is remembered so the check is not redone every frame.
    let mut p = TextPainter::with_atlas(font(), 64, 64);
    let mut scene = Scene::default();
    let mut frame = |p: &mut TextPainter| {
        p.atlas_mut().begin_frame();
        p.draw(&mut scene, "M", (0.0, 300.0), 200.0, WHITE);
    };
    frame(&mut p);
    assert_eq!(p.rasterised, 0);
    assert_eq!(p.unpackable.len(), 1, "remembered as too big");
    for _ in 0..5 {
        frame(&mut p);
    }
    assert_eq!(p.rasterised, 0);
    // Small text still draws.
    p.draw(&mut scene, "M", (0.0, 40.0), 20.0, WHITE);
    assert_eq!(testing::instances(&scene).glyphs.len(), 1);
    // The size is judged from the outline before any bitmap is made.
    let m = crate::shape(&font(), "M", 200.0)[0].id;
    let fixture = font();
    let mut scratch = OutlineScratch::default();
    let mut too_big = |glyph, px| {
        fixture
            .call(|model| too_big_for_grey(model, glyph, px, 0.0, 64, &mut scratch))
            .expect("the font reads")
    };
    assert!(too_big(m, 200.0));
    assert!(!too_big(m, 20.0));
    let space = crate::shape(&font(), " ", 200.0)[0].id;
    assert!(!too_big(space, 200.0), "nothing to draw");
}

#[test]
fn wipe_frees_the_kept_outline_scratch() {
    let mut p = TextPainter::new(font());
    let mut scene = Scene::default();
    p.draw(&mut scene, "Network", (0.0, 40.0), 48.0, WHITE);
    assert!(p.raster.outlines.held_bytes() > 0);
    p.wipe();
    assert_eq!(p.raster.outlines.held_bytes(), 0);
}

#[test]
fn grey_glyphs_that_do_not_fit_a_full_atlas_are_not_rasterised_every_frame() {
    // A 32 px atlas fits only a few 14 px glyphs; the rest are rasterised once, then
    // skipped until the atlas changes or a while has passed.
    let mut p = TextPainter::with_atlas(font(), 32, 32);
    let mut scene = Scene::default();
    let text = "ABCDEFGHIJKLMNOP";
    let mut frame = |p: &mut TextPainter| {
        p.atlas_mut().begin_frame();
        p.draw(&mut scene, text, (0.0, 40.0), 14.0, WHITE);
    };
    frame(&mut p);
    let first = p.rasterised;
    assert_eq!(first, text.len());
    assert!(p.atlas().len() < text.len(), "some do not fit");
    let misses = text.len() - p.atlas().len();
    for _ in 0..5 {
        frame(&mut p);
    }
    // Tried again every other frame (frames 3 and 5), not every frame.
    assert_eq!(
        p.rasterised,
        first + 2 * misses,
        "the misses are remembered"
    );
    // A new texture is a fresh chance for them.
    p.reupload_all();
    frame(&mut p);
    assert!(p.rasterised > first);
}

#[test]
fn color_font_glyph_too_big_for_its_outline_is_never_rasterised() {
    // A COLRv1 "O" whose paint graph the budget refuses, so only its outline could be
    // drawn, at a size whose outline no 64 px atlas holds.
    let o = crate::test_support::latin_glyph('O');
    let paints = crate::test_support::composite_bomb(14);
    let bytes = crate::test_support::colr_font_with(&[(o, 0)], &paints, &[], &[], &[]);
    let font = Font::from_bytes(bytes, 0).expect("font");
    assert_eq!(font.color_format(), ColorFormat::ColrV1);
    let mut p = TextPainter::with_atlas(font, 64, 64);
    let mut scene = Scene::default();
    for _ in 0..4 {
        p.atlas_mut().begin_frame();
        p.draw(&mut scene, "O", (0.0, 300.0), 200.0, WHITE);
    }
    assert_eq!(p.rasterised, 0);
    assert_eq!(p.unpackable.len(), 1);
}

#[test]
fn grey_misses_get_another_try_after_two_frames() {
    // A full 32 px atlas: the letters that missed it are drawn alone from then on, so the
    // first letters go stale and make room, and the misses appear within three frames.
    let mut p = TextPainter::with_atlas(font(), 32, 32);
    // About seven of these 14 px letters fit at once.
    let letters: Vec<char> = "ABCDEFGHIJ".chars().collect();
    let key = |c: char| GlyphKey {
        font_id: 0,
        glyph: crate::shape(&font(), &c.to_string(), 14.0)[0].id,
        px_q: 56,
        subpx_x: 0,
        weight: crate::weight::REGULAR,
    };
    let mut scene = Scene::default();
    p.atlas_mut().begin_frame();
    for &c in &letters {
        p.draw(&mut scene, &c.to_string(), (0.0, 40.0), 14.0, WHITE);
    }
    let missed: Vec<char> = letters
        .iter()
        .copied()
        .filter(|&c| !p.atlas().contains(key(c)))
        .collect();
    assert!(!missed.is_empty(), "some do not fit");
    let mut drawn = 0;
    for _ in 0..3 {
        p.atlas_mut().begin_frame();
        let mut scene = Scene::default();
        for &c in &missed {
            p.draw(&mut scene, &c.to_string(), (0.0, 40.0), 14.0, WHITE);
        }
        drawn = testing::instances(&scene).glyphs.len();
    }
    assert_eq!(drawn, missed.len(), "{missed:?}");
}

#[test]
fn unpackable_color_glyph_is_not_rasterised_every_frame() {
    // A 64 px wide emoji and a color atlas of at most 64 px: it never fits.
    let pixels = vec![200; 64 * 6 * 4];
    let font = crate::test_support::sbix_font_bytes(EMOJI_PPEM, 64, 6, &pixels);
    let mut p = TextPainter::new(Font::from_bytes(font, 0).expect("font"));
    p.color_atlas_sizes = (64, 64);
    let mut scene = Scene::default();
    let mut frame = |p: &mut TextPainter| {
        p.atlas_mut().begin_frame();
        p.draw(&mut scene, "\u{1F600}", (0.0, 40.0), EMOJI_PX, WHITE);
    };
    frame(&mut p);
    assert_eq!(p.rasterised, 1);
    for _ in 0..5 {
        frame(&mut p);
    }
    assert_eq!(p.rasterised, 1, "remembered as unpackable");
    // A new texture (or a repack) may have room: try again, once.
    p.reupload_all();
    frame(&mut p);
    frame(&mut p);
    assert_eq!(p.rasterised, 2);
    // And now and then, in case stale entries can be evicted by now.
    for _ in 0..UNPACKABLE_RETRY_FRAMES {
        frame(&mut p);
    }
    assert_eq!(p.rasterised, 3);
}

/// Lays `text` out at `px` and `weight` with `p` and draws it at (10, 60): its scene.
fn draw_at(p: &mut TextPainter, text: &str, px: f32, weight: u16) -> Scene {
    let style = TextStyle {
        size: px,
        weight,
        ..TextStyle::default()
    };
    let l = p.layout(text, &style, None);
    assert_eq!(l.weight(), weight);
    let mut scene = Scene::default();
    p.draw_layout(&mut scene, &l, (10.0, 60.0), WHITE);
    scene
}

#[test]
fn each_weight_has_its_own_glyphs() {
    use crate::weight::{BOLD, REGULAR};
    // A static face: drawn emboldened from 600, as it is below.
    let mut p = TextPainter::new(font());
    let glyph =
        |p: &mut TextPainter, w: u16| testing::instances(&draw_at(p, "M", 48.0, w)).glyphs[0];
    let regular = glyph(&mut p, REGULAR);
    assert_eq!(p.rasterised, 1);
    let bold = glyph(&mut p, BOLD);
    assert_eq!(p.rasterised, 2, "not the 400 glyph again");
    // A 24th of 48 px in all: about 2 px wider and taller, growing right and up.
    for (b, r) in [
        (bold.bounds[2], regular.bounds[2]),
        (bold.bounds[3], regular.bounds[3]),
    ] {
        assert!((b - r - 2.0).abs() <= 1.0, "{bold:?} {regular:?}");
    }
    assert_eq!(bold.bounds[0], regular.bounds[0]);
    let medium = glyph(&mut p, 500);
    assert_eq!(p.rasterised, 3, "a glyph of its own");
    assert_eq!(medium.bounds, regular.bounds, "not emboldened below 600");
    assert_eq!(p.atlas().len(), 3);
    let m = crate::shape(&font(), "M", 48.0)[0].id;
    for w in [REGULAR, 500, BOLD] {
        let key = GlyphKey {
            font_id: 0,
            glyph: m,
            px_q: 192,
            subpx_x: 0,
            weight: w,
        };
        assert!(p.atlas().contains(key), "{w}");
    }
    // Each comes from the atlas from now on.
    glyph(&mut p, BOLD);
    glyph(&mut p, REGULAR);
    assert_eq!(p.rasterised, 3);
    // Plain `draw` is at the regular weight.
    p.draw(&mut Scene::default(), "M", (10.0, 60.0), 48.0, WHITE);
    assert_eq!(p.rasterised, 3);
}

#[test]
fn variable_glyphs_are_drawn_on_their_axis() {
    use crate::test_support::{M_SHIFT_AT_900, variable_latin_bytes};
    let font = Font::from_bytes(variable_latin_bytes(), 0).expect("font");
    let mut p = TextPainter::new(font);
    let glyph =
        |p: &mut TextPainter, w: u16| testing::instances(&draw_at(p, "M", 50.0, w)).glyphs[0];
    // At 900 every point of "M" moves right by 120 units: 6 px at 50 px. The 400 glyph is
    // drawn after it, so it shows that the scaler does not keep 900's coordinates.
    let heavy = glyph(&mut p, 900);
    let regular = glyph(&mut p, 400);
    let shift = f32::from(M_SHIFT_AT_900) * 50.0 / 1000.0;
    assert_eq!(heavy.bounds[0] - regular.bounds[0], shift);
    // The axis reaches 900, so nothing is emboldened.
    assert_eq!(heavy.bounds[2..], regular.bounds[2..]);
    assert_eq!(p.rasterised, 2);
}

#[test]
fn color_glyphs_do_not_change_with_the_weight() {
    use crate::test_support::colr_font_bytes;
    use crate::weight::{MAX, REGULAR};
    for bytes in [emoji_font_bytes(true), colr_font_bytes(0)] {
        let mut p = TextPainter::new(Font::from_bytes(bytes, 0).expect("font"));
        let mut emoji = |w: u16| {
            let scene = draw_at(&mut p, "\u{1F600}", EMOJI_PX, w);
            testing::instances(&scene).color_glyphs[0].bounds
        };
        assert_eq!(emoji(MAX), emoji(REGULAR));
    }
}

#[test]
fn clear_glyphs_empties_atlas_and_draw_rasterises_again() {
    let mut p = TextPainter::new(font());
    let mut scene = Scene::default();
    p.draw(&mut scene, "Network 日本", (10.0, 50.0), 32.0, WHITE);
    let drawn = testing::instances(&scene).glyphs.len();
    let rasterised = p.rasterised;
    assert!(!p.atlas().is_empty());
    let generation = p.atlas_generation();
    p.clear_glyphs();
    assert!(p.atlas().is_empty(), "no glyph of what was shown is kept");
    // The texture is blanked by a clear, not by a full region of zeros. The new atlas's
    // resize, not taken yet, stays ahead of it.
    let ups = p.take_uploads();
    assert_eq!(
        ups,
        [
            TextureUpload::Resize(p.atlas().size()),
            TextureUpload::Clear
        ]
    );
    assert_ne!(p.atlas_generation(), generation);
    let mut again = Scene::default();
    p.draw(&mut again, "Network 日本", (10.0, 50.0), 32.0, WHITE);
    assert_eq!(
        testing::instances(&again).glyphs.len(),
        drawn,
        "drawn as before"
    );
    assert_eq!(p.rasterised, 2 * rasterised, "rasterised again");
    assert!(!p.atlas().is_empty());
}

/// Every field of each quad, to compare two scenes exactly.
fn fields(g: &[framebind_render::instances::GlyphInstance]) -> Vec<[[f32; 4]; 4]> {
    g.iter()
        .map(|g| [g.bounds, g.uv, g.color, g.clip])
        .collect()
}

/// The glyph quads of `text` at 32 px, drawn by `draw` into a fresh scene.
fn quads(
    p: &mut TextPainter,
    text: &str,
    draw: impl FnOnce(&mut TextPainter, &mut Scene, &TextLayout),
) -> Vec<framebind_render::instances::GlyphInstance> {
    let style = TextStyle {
        size: 32.0,
        ..TextStyle::default()
    };
    let layout = p.layout(text, &style, None);
    let mut scene = Scene::default();
    draw(p, &mut scene, &layout);
    testing::instances(&scene).glyphs
}

#[test]
fn scale_one_is_draw_layout_exactly() {
    let mut p = TextPainter::new(font());
    let at = (10.3, 50.7);
    let plain = quads(&mut p, "Network", |p, s, l| p.draw_layout(s, l, at, WHITE));
    let scaled = quads(&mut p, "Network", |p, s, l| {
        p.draw_layout_scaled(s, l, at, 1.0, WHITE);
    });
    // `draw` is another path to the same glyphs: it never goes through the scaled form.
    let baseline = p
        .layout(
            "Network",
            &TextStyle {
                size: 32.0,
                ..TextStyle::default()
            },
            None,
        )
        .lines[0]
        .baseline;
    let mut scene = Scene::default();
    p.draw(&mut scene, "Network", (at.0, at.1 + baseline), 32.0, WHITE);
    let reference = testing::instances(&scene).glyphs;
    assert_eq!(plain.len(), 7);
    assert_eq!(fields(&plain), fields(&scaled));
    assert_eq!(fields(&plain), fields(&reference));
    // Placed on whole pixels from the origin's own fraction, as the unscaled draw does.
    assert!(
        plain
            .iter()
            .all(|g| g.bounds[0].fract() == 0.0 && g.bounds[1].fract() == 0.0)
    );
}

#[test]
fn a_scaled_layout_scales_each_quad_about_the_origin() {
    let mut p = TextPainter::new(font());
    let unit = quads(&mut p, "Network\nok", |p, s, l| {
        p.draw_layout(s, l, (0.0, 0.0), WHITE);
    });
    let (ox, oy, k) = (40.25, 90.5, 0.5);
    let scaled = quads(&mut p, "Network\nok", |p, s, l| {
        p.draw_layout_scaled(s, l, (ox, oy), k, WHITE);
    });
    assert_eq!(scaled.len(), unit.len());
    for (u, g) in unit.iter().zip(&scaled) {
        let want = [
            ox + k * u.bounds[0],
            oy + k * u.bounds[1],
            k * u.bounds[2],
            k * u.bounds[3],
        ];
        assert_eq!(g.bounds, want);
        assert_eq!(g.uv, u.uv, "the raster is sampled whole");
        assert_eq!(g.color, u.color);
    }
}

#[test]
fn a_moving_scale_makes_no_new_raster() {
    let mut p = TextPainter::new(font());
    let style = TextStyle {
        size: 32.0,
        ..TextStyle::default()
    };
    let layout = p.layout("Network", &style, None);
    let mut scene = Scene::default();
    p.draw_layout_scaled(&mut scene, &layout, (0.0, 0.0), 0.9, WHITE);
    let made = p.rasterised;
    assert!(made > 0);
    // Up to, not including, 1: a scale of exactly 1 is `draw_layout`, which places glyphs at
    // the origin's own sub-pixel offsets and so may make a raster of its own.
    for step in 0..10 {
        let scale = 0.9 + 0.01 * step as f32;
        let origin = (3.17 * step as f32, 5.61 * step as f32);
        p.draw_layout_scaled(&mut scene, &layout, origin, scale, WHITE);
    }
    assert_eq!(p.rasterised, made, "the same glyphs at every step");
}

#[test]
fn a_bad_scale_or_origin_draws_no_layout() {
    let mut p = TextPainter::new(font());
    for (origin, scale) in [
        ((0.0, 0.0), f32::NAN),
        ((0.0, 0.0), f32::INFINITY),
        ((0.0, 0.0), 0.0),
        ((0.0, 0.0), -1.0),
        ((f32::NAN, 0.0), 0.5),
    ] {
        let g = quads(&mut p, "Network", |p, s, l| {
            p.draw_layout_scaled(s, l, origin, scale, WHITE);
        });
        assert!(g.is_empty(), "{origin:?} at {scale}");
    }
}

/// `wipe` is the one call for what a lock or a move to the background drops of the text: the
/// paragraphs (`clear_text_caches`) and both atlases, each with a clear queued for its GPU
/// texture (`clear_glyphs`).
#[test]
fn wipe_is_clear_text_caches_and_clear_glyphs() {
    let grey = TextPainter::new(font());
    let color = TextPainter::new(Font::from_bytes(emoji_font_bytes(true), 0).expect("font"));
    for (mut p, text, target) in [
        (grey, "Network 日本", Atlas::Grey),
        (color, "\u{1F600}", Atlas::Color),
    ] {
        let style = TextStyle::new(EMOJI_PX);
        let layout = p.layout(text, &style, None);
        let mut scene = Scene::default();
        p.draw_layout(&mut scene, &layout, (10.0, 50.0), WHITE);
        let atlas = |p: &TextPainter| {
            if target == Atlas::Grey {
                p.atlas().is_empty()
            } else {
                p.color_atlas().is_none_or(GlyphAtlas::is_empty)
            }
        };
        assert!(p.cached_paragraphs() > 0, "{target:?}: the layout was kept");
        assert!(!atlas(&p), "{target:?}: its glyphs were rasterised");
        drop(p.take_uploads());
        p.wipe();
        assert_eq!(p.cached_paragraphs(), 0, "{target:?}: the paragraphs go");
        assert!(atlas(&p), "{target:?}: the glyphs go");
        let ups = p.take_uploads();
        assert!(
            ups.contains(&TextureUpload::clear(target)),
            "{target:?}: the GPU texture is blanked"
        );
    }
}

/// Whether the font's model has no shaping data yet: harfrust keeps its caches of code points
/// and glyphs in a slot of the model that no call clears. Asking fills an empty slot with a
/// value harfrust cannot read, so this ends a test that shapes with the font again.
fn shaping_data_is_empty(font: &Font) -> bool {
    use std::cell::Cell;
    let built = Cell::new(false);
    font.call(|model| {
        let fill = || -> Box<dyn std::any::Any + Send + Sync> {
            built.set(true);
            Box::new(())
        };
        let _ = read_fonts::model::_font_interop::_get_or_init_shaping_data(model, fill);
    })
    .expect("the font reads");
    built.get()
}

/// The wipe builds each font's model again: the caches harfrust keeps inside it (the last code
/// points and glyphs it shaped) go with the old model, and the next layout makes them anew.
#[test]
fn the_wipe_builds_the_fonts_model_again() {
    let mut p = TextPainter::new(font());
    p.layout("hunter2", &TextStyle::new(17.0), None);
    let primary = p.fonts().font(0).expect("the primary font");
    assert!(!shaping_data_is_empty(primary), "shaping filled its caches");
    let before = crate::font::renewals();
    p.wipe();
    assert_eq!(crate::font::renewals(), before + 1);
    let primary = p.fonts().font(0).expect("the primary font");
    assert!(
        shaping_data_is_empty(primary),
        "the old model's caches are gone"
    );
}

/// The wipe frees the tables keyed by what was shown (each glyph and icon drawn, a hash of
/// each paragraph laid out, the glyphs that did not fit), so their memory goes back to the
/// allocator, which wipes it: a cleared table keeps its old keys in place.
#[test]
fn the_wipe_frees_every_keyed_table() {
    const SQUARE: IconData = IconData::new("square", 24.0, &["M4 4h16v16H4z"], None);
    let mut p = TextPainter::new(font());
    let layout = p.layout("Network 日本", &TextStyle::new(32.0), None);
    let mut scene = Scene::default();
    p.draw_layout(&mut scene, &layout, (10.0, 50.0), WHITE);
    let square = Rect {
        x: 10.0,
        y: 100.0,
        w: 24.0,
        h: 24.0,
    };
    assert_eq!(p.draw_icon(&mut scene, &SQUARE, square, WHITE), None);
    p.unpackable.reserve(1);
    let (glyphs, icons) = p.atlas().table_capacities();
    assert!(glyphs > 0 && icons > 0 && p.paras_mut().capacity() > 0);
    assert!(p.unpackable.capacity() > 0);
    p.wipe();
    assert_eq!(p.atlas().table_capacities(), (0, 0), "glyph and icon keys");
    assert_eq!(p.paras_mut().capacity(), 0, "paragraph hashes");
    assert_eq!(p.unpackable.capacity(), 0, "glyphs that did not fit");
}

// The rasteriser corpus: the glyph pixels of each class, pinned by hash. A class's pin moves
// only with a change that moves its pixels, and the doc of the pins says which test accepted
// each one.

/// One rasterised glyph as the painter keeps it: its size, its bearings and its bytes
/// (coverage, or straight RGBA for a color glyph). No `Debug`: it holds pixels.
struct GlyphRecord {
    w: u32,
    h: u32,
    left: i32,
    top: i32,
    bytes: Vec<u8>,
}

/// One glyph of a corpus font: its id, size in px, sub-pixel bucket and weight.
#[derive(Clone, Copy)]
struct CorpusCase {
    glyph: u16,
    px: f32,
    bucket: u8,
    weight: u16,
}

/// A font and the glyphs of it a class records.
struct CorpusSet {
    font: Font,
    cases: Vec<CorpusCase>,
}

/// The classes of glyph the corpus records, each with its own pin. CFF outlines are recorded
/// by the Mac-only `cff_outlines_are_pinned` (no CFF font is checked in).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RasterClass {
    Outline,
    Bold,
    Variable,
    ColrV1,
    ColrV0,
    Strike,
}

const RASTER_CLASSES: [RasterClass; 6] = [
    RasterClass::Outline,
    RasterClass::Bold,
    RasterClass::Variable,
    RasterClass::ColrV1,
    RasterClass::ColrV0,
    RasterClass::Strike,
];

/// The sizes, in px, of the grey outline classes.
const CORPUS_PX: [f32; 6] = [11.0, 14.5, 17.0, 24.0, 48.0, 96.0];
/// The sizes of the Japanese glyphs and of the CFF classes.
const CORPUS_CJK_PX: [f32; 2] = [17.0, 48.0];
/// The Latin glyphs of the outline classes, besides the "ffi" ligature and `.notdef`.
const CORPUS_LATIN: [char; 7] = ['H', 'a', 'g', '@', 'e', 'i', 'W'];
/// The Japanese glyphs, from the scene set's `MPLUS1p-Regular.ttf`.
const CORPUS_JAPANESE: [char; 5] = ['あ', 'ア', '漢', '字', '。'];

fn char_glyph(font: &Font, c: char) -> u16 {
    crate::test_support::glyph_of(font, c)
        .unwrap_or_else(|| panic!("U+{:04X} is in the font", u32::from(c)))
}

/// The Latin fixture's corpus glyphs: [`CORPUS_LATIN`], the "ffi" ligature (one glyph in
/// `MPLUS1p-Latin`) and `.notdef`.
fn latin_corpus_glyphs(font: &Font) -> Vec<u16> {
    let mut ids: Vec<u16> = CORPUS_LATIN.iter().map(|&c| char_glyph(font, c)).collect();
    let ffi = crate::shape(font, "ffi", 17.0);
    assert_eq!(ffi.len(), 1, "\"ffi\" shapes to one ligature glyph");
    ids.push(ffi[0].id);
    ids.push(0);
    ids
}

/// Every glyph of `glyphs` at each of `sizes`, in each sub-pixel bucket, at `weight`.
fn grey_cases(glyphs: &[u16], sizes: &[f32], weight: u16) -> Vec<CorpusCase> {
    let mut cases = Vec::new();
    for &px in sizes {
        for &glyph in glyphs {
            for bucket in 0..SUBPIXEL_BUCKETS {
                cases.push(CorpusCase {
                    glyph,
                    px,
                    bucket,
                    weight,
                });
            }
        }
    }
    cases
}

/// Color glyphs are drawn in bucket 0 only (`push_glyphs`).
fn color_cases(glyphs: &[u16], sizes: &[f32]) -> Vec<CorpusCase> {
    grey_cases(glyphs, sizes, weight::REGULAR)
        .into_iter()
        .filter(|c| c.bucket == 0)
        .collect()
}

/// The Latin fixture and the gallery's full font (the scene set's) at `weight`: on these
/// static faces 700 is synthetic bold.
fn static_outline_sets(weight: u16) -> Vec<CorpusSet> {
    let latin = crate::test_support::latin_font();
    let cases = grey_cases(&latin_corpus_glyphs(&latin), &CORPUS_PX, weight);
    let full = font();
    let japanese: Vec<u16> = CORPUS_JAPANESE
        .iter()
        .map(|&c| char_glyph(&full, c))
        .collect();
    let full_cases = grey_cases(&japanese, &CORPUS_CJK_PX, weight);
    vec![
        CorpusSet { font: latin, cases },
        CorpusSet {
            font: full,
            cases: full_cases,
        },
    ]
}

/// The variable fixture off its default, at 700 and 250, with "M" (the glyph its `gvar`
/// moves) added to the Latin glyphs.
fn variable_sets() -> Vec<CorpusSet> {
    use crate::test_support::variable_latin_bytes;
    let font = Font::from_bytes(variable_latin_bytes(), 0).expect("font");
    let mut glyphs = latin_corpus_glyphs(&font);
    glyphs.push(char_glyph(&font, 'M'));
    let mut cases = grey_cases(&glyphs, &CORPUS_PX, 700);
    cases.extend(grey_cases(&glyphs, &CORPUS_PX, 250));
    vec![CorpusSet { font, cases }]
}

/// Three glyphs of the Noto COLRv1 subset (a face, a gradient-filled rocket and the rainbow).
fn colr_v1_sets() -> Vec<CorpusSet> {
    let font = Font::from_bytes(noto_colrv1_bytes(), 0).expect("font");
    let glyphs: Vec<u16> = [NOTO_EMOJI[0], NOTO_EMOJI[5], NOTO_EMOJI[8]]
        .iter()
        .map(|e| crate::shape(&font, e, 32.0)[0].id)
        .collect();
    let cases = color_cases(&glyphs, &[32.0, 64.0]);
    vec![CorpusSet { font, cases }]
}

/// `COLR` version 0 records in a version 0 and a version 1 table: "O" (one layer in the
/// foreground) and "I" (one red layer).
fn colr_v0_sets() -> Vec<CorpusSet> {
    use crate::test_support::{colr_font_bytes, latin_glyph};
    let glyphs = [latin_glyph('O'), latin_glyph('I')];
    [0, 1]
        .map(|version| CorpusSet {
            font: Font::from_bytes(colr_font_bytes(version), 0).expect("font"),
            cases: color_cases(&glyphs, &[17.0, 32.0, 48.0]),
        })
        .into()
}

/// An opaque red disc on transparent black, `side` px square, straight RGBA (the strike of
/// `downscaled_bitmaps_have_no_dark_fringes` and of the strike class).
fn red_disc(side: u32) -> Vec<u8> {
    (0..side * side)
        .flat_map(|i| {
            let (x, y) = ((i % side) as f32 + 0.5, (i / side) as f32 + 0.5);
            let r = side as f32 / 2.0;
            if (x - r).powi(2) + (y - r).powi(2) <= r * r {
                [255, 0, 0, 255]
            } else {
                [0, 0, 0, 0]
            }
        })
        .collect()
}

/// Color strikes: `CBDT` formats 17 and 18 and the `sbix` emoji at their strike's size, the
/// `sbix` emoji at a third of it, and the disc of 30 px at 96 ppem drawn at 32 px.
fn strike_sets() -> Vec<CorpusSet> {
    use crate::test_support::{cbdt_font_bytes, latin_glyph, sbix_font_bytes};
    let o = latin_glyph('O');
    let at = |bytes: Vec<u8>, sizes: &[f32]| CorpusSet {
        font: Font::from_bytes(bytes, 0).expect("font"),
        cases: color_cases(&[o], sizes),
    };
    vec![
        at(cbdt_font_bytes(false, 2, 5), &[EMOJI_PX]),
        at(cbdt_font_bytes(true, 2, 5), &[EMOJI_PX]),
        at(emoji_font_bytes(true), &[EMOJI_PX, EMOJI_PX / 3.0]),
        at(sbix_font_bytes(96, 30, 30, &red_disc(30)), &[32.0]),
    ]
}

fn corpus_sets(class: RasterClass) -> Vec<CorpusSet> {
    match class {
        RasterClass::Outline => static_outline_sets(weight::REGULAR),
        RasterClass::Bold => static_outline_sets(weight::BOLD),
        RasterClass::Variable => variable_sets(),
        RasterClass::ColrV1 => colr_v1_sets(),
        RasterClass::ColrV0 => colr_v0_sets(),
        RasterClass::Strike => strike_sets(),
    }
}

/// The bytes of `uv` in the last uploaded region of its atlas that holds it (a glyph's own
/// region, or a larger one that holds it: the old atlas after a grow, or the whole atlas).
fn region_texels(ups: &[TextureUpload], color: bool, uv: Rect) -> Vec<u8> {
    let (ux, uy, uw, uh) = (uv.x as u32, uv.y as u32, uv.w as u32, uv.h as u32);
    let bpp = if color { 4 } else { 1 };
    let found = ups.iter().rev().find_map(|u| match (u, color) {
        (TextureUpload::Region { x, y, w, h, data }, false)
        | (TextureUpload::ColorRegion { x, y, w, h, data }, true)
            if *x <= ux && *y <= uy && ux + uw <= x + w && uy + uh <= y + h =>
        {
            Some((*x, *y, *w, data))
        }
        _ => None,
    });
    let (x, y, w, data) = found.expect("the glyph's region was uploaded");
    let row = (w * bpp) as usize;
    let mut out = Vec::with_capacity((uw * uh * bpp) as usize);
    for r in 0..uh {
        let start = (uy - y + r) as usize * row + ((ux - x) * bpp) as usize;
        out.extend_from_slice(&data[start..start + (uw * bpp) as usize]);
    }
    out
}

/// The atlas key of `case` in a painter's only font (id 0), as `push_glyphs` makes it.
fn corpus_key(case: CorpusCase) -> GlyphKey {
    GlyphKey {
        font_id: 0,
        glyph: case.glyph,
        px_q: (case.px * 4.0).round() as u16,
        subpx_x: case.bucket,
        weight: case.weight,
    }
}

/// Rasterises `case` of the painter's only font (id 0) as a draw would on an atlas miss, and
/// reads its bytes back from the atlas uploads.
fn record_glyph(p: &mut TextPainter, case: CorpusCase) -> GlyphRecord {
    let format = p.color_format(0);
    let Found::Entry(entry, color) = p.entry(corpus_key(case), format, case.px, false) else {
        panic!("the glyph fits");
    };
    let (w, h) = (entry.uv.w as u32, entry.uv.h as u32);
    let ups = p.take_uploads();
    let bytes = if w == 0 || h == 0 {
        Vec::new()
    } else {
        region_texels(&ups, color, entry.uv)
    };
    GlyphRecord {
        w,
        h,
        left: entry.left,
        top: entry.top,
        bytes,
    }
}

/// Each set's glyphs rasterised through a fresh painter of its font, in order.
fn record_sets(sets: Vec<CorpusSet>) -> Vec<GlyphRecord> {
    let mut out = Vec::new();
    for set in sets {
        let mut p = TextPainter::new(set.font);
        out.extend(set.cases.iter().map(|&c| record_glyph(&mut p, c)));
    }
    out
}

fn raster_corpus(class: RasterClass) -> Vec<GlyphRecord> {
    record_sets(corpus_sets(class))
}

/// FNV-1a (64-bit) over each record's size, bearings, byte count and bytes.
fn corpus_hash(records: &[GlyphRecord]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut eat = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for r in records {
        eat(&r.w.to_le_bytes());
        eat(&r.h.to_le_bytes());
        eat(&r.left.to_le_bytes());
        eat(&r.top.to_le_bytes());
        eat(&(r.bytes.len() as u64).to_le_bytes());
        eat(&r.bytes);
    }
    hash
}

/// The target triple this build runs on, as `rustc -vV` prints its host for the targets the
/// framework's tests run on (the tests cannot read Cargo's `TARGET`): this crate's twin of the
/// gallery's `host_triple` (`tests/scene_set/golden/lines.rs`), which it cannot import. On a
/// target it does not name exactly, the name matches no row, so the pins fail with the message
/// to record them and never pass silently.
fn host_triple() -> String {
    let vendor = if cfg!(target_vendor = "apple") {
        "apple"
    } else if cfg!(windows) {
        "pc"
    } else {
        "unknown"
    };
    let os = if cfg!(target_os = "macos") {
        "darwin"
    } else {
        std::env::consts::OS
    };
    let env = [
        ("gnu", cfg!(target_env = "gnu")),
        ("musl", cfg!(target_env = "musl")),
        ("msvc", cfg!(target_env = "msvc")),
    ]
    .into_iter()
    .find_map(|(name, on)| on.then(|| format!("-{name}")))
    .unwrap_or_default();
    format!("{}-{vendor}-{os}{env}", std::env::consts::ARCH)
}

/// The classes whose pixels go through the platform's libm, so whose hash can differ between
/// targets: COLR v1 (`f64::hypot` for a curve's segment count in `colr/path`, `atan2` for sweep
/// gradients in `colr/gradient.rs`). The others use basic float operations only.
const LIBM_CLASSES: &str = "ColrV1 (hypot, atan2)";

/// Fails naming the target, each class and its hash (never a pixel) when `got` is not
/// `pinned`, or when this target has no pins (`pinned` is `None`).
fn assert_hashes(got: &[(String, u64)], pinned: Option<&[(String, u64)]>) {
    if pinned == Some(got) {
        return;
    }
    let triple = host_triple();
    for (name, hash) in got {
        eprintln!("{triple} {name}: {hash:#018x}");
    }
    match pinned {
        None => panic!(
            "no raster pins for target {triple}: record the hashes printed above as its row, \
             after the classes that call libm ({LIBM_CLASSES}) are checked against a pinned \
             target's pixels"
        ),
        Some(_) => panic!(
            "raster hashes moved on target {triple} (printed above); classes that call libm: \
             {LIBM_CLASSES}"
        ),
    }
}

/// One hash per class, by the target triple they were recorded on (macOS 27.3 for the Apple
/// row, Debian 13 for the Linux row and Windows Server 2025 for the Windows row, 2026-12-26). A
/// pin is re-recorded only by a change that moves the class's pixels, in every row. A target with
/// no row fails with the message to record one. The three rows are equal, so every byte of the
/// corpus is, the classes that call libm included.
///
/// The pixels were swash's, and each class was accepted against swash's live output by a test
/// that left the tree with swash:
/// - Outline, Bold and Variable: the grey outline path drew every glyph (256, 256 and 480) with
///   no byte different from swash's and every size and bearing equal, so the hashes are swash's.
/// - ColrV0: the crate's own painter, every byte within 2 of swash's (swash blends each layer in
///   8 bits and truncates twice), size and place equal; re-recorded from 0xe996_a490_a72b_bfc9.
/// - Strike: the crate's own PNG decoder, every byte equal to swash's at a strike's size and
///   within 2 scaled (the largest difference found was 0), size and place equal; the hash is
///   swash's.
/// - ColrV1: the crate's own painter (the paint graph's pixels never were swash's).
const RASTER_CORPUS_PINS: [(&str, [(RasterClass, u64); 6]); 3] = [
    (
        "aarch64-apple-darwin",
        [
            (RasterClass::Outline, 0xa515_655b_e6c5_e2ca),
            (RasterClass::Bold, 0x100c_d8ae_b3e6_fa52),
            (RasterClass::Variable, 0xe4f9_3cf8_0412_2c96),
            (RasterClass::ColrV1, 0xe23c_ad6f_fd2f_d9df),
            (RasterClass::ColrV0, 0xaf81_f5de_65ff_50c9),
            (RasterClass::Strike, 0x6af8_308a_3a8a_4d06),
        ],
    ),
    (
        "x86_64-pc-windows-msvc",
        [
            (RasterClass::Outline, 0xa515_655b_e6c5_e2ca),
            (RasterClass::Bold, 0x100c_d8ae_b3e6_fa52),
            (RasterClass::Variable, 0xe4f9_3cf8_0412_2c96),
            (RasterClass::ColrV1, 0xe23c_ad6f_fd2f_d9df),
            (RasterClass::ColrV0, 0xaf81_f5de_65ff_50c9),
            (RasterClass::Strike, 0x6af8_308a_3a8a_4d06),
        ],
    ),
    (
        "x86_64-unknown-linux-gnu",
        [
            (RasterClass::Outline, 0xa515_655b_e6c5_e2ca),
            (RasterClass::Bold, 0x100c_d8ae_b3e6_fa52),
            (RasterClass::Variable, 0xe4f9_3cf8_0412_2c96),
            (RasterClass::ColrV1, 0xe23c_ad6f_fd2f_d9df),
            (RasterClass::ColrV0, 0xaf81_f5de_65ff_50c9),
            (RasterClass::Strike, 0x6af8_308a_3a8a_4d06),
        ],
    ),
];

#[test]
fn raster_corpus_hashes_are_pinned() {
    let got: Vec<(String, u64)> = RASTER_CLASSES
        .iter()
        .map(|&c| (format!("{c:?}"), corpus_hash(&raster_corpus(c))))
        .collect();
    let triple = host_triple();
    let pinned: Option<Vec<(String, u64)>> = RASTER_CORPUS_PINS
        .iter()
        .find(|row| row.0 == triple)
        .map(|row| row.1.iter().map(|&(c, h)| (format!("{c:?}"), h)).collect());
    assert_hashes(&got, pinned.as_deref());
}

#[test]
fn a_target_without_raster_pins_fails() {
    let got = [("ColrV1".to_string(), 1)];
    let missing = std::panic::catch_unwind(|| assert_hashes(&got, None));
    let message = missing.expect_err("no row fails");
    let message = message.downcast_ref::<String>().expect("a message");
    assert!(message.contains(&host_triple()), "{message}");
    assert!(message.contains("no raster pins"), "{message}");
    let moved = std::panic::catch_unwind(|| assert_hashes(&got, Some(&[("ColrV1".into(), 2)])));
    let message = moved.expect_err("a moved hash fails");
    let message = message.downcast_ref::<String>().expect("a message");
    assert!(message.contains(LIBM_CLASSES), "{message}");
}

/// The corpus records what it claims: every glyph but `.notdef` draws, color classes in RGBA,
/// bold differs from the regular outlines, and the variable face's "M" at 700 from its default.
/// (At 250 the fixture's `gvar`, one tuple peaking at 900, moves nothing: those records pin the
/// varied-coordinates path drawing the default outline.)
#[test]
fn raster_corpus_draws_what_each_class_claims() {
    let mut hashes = Vec::new();
    for class in RASTER_CLASSES {
        let sets = corpus_sets(class);
        let glyphs: Vec<u16> = sets
            .iter()
            .flat_map(|s| s.cases.iter().map(|c| c.glyph))
            .collect();
        let records = record_sets(sets);
        let color = matches!(
            class,
            RasterClass::ColrV1 | RasterClass::ColrV0 | RasterClass::Strike
        );
        let bpp = if color { 4 } else { 1 };
        for (r, glyph) in records.iter().zip(&glyphs) {
            assert_eq!(r.bytes.len(), (r.w * r.h * bpp) as usize, "{class:?}");
            assert!(
                *glyph == 0 || (r.w > 0 && r.h > 0),
                "{class:?}: a blank glyph"
            );
        }
        hashes.push((class, corpus_hash(&records)));
    }
    let hash_of = |c: RasterClass| hashes.iter().find(|h| h.0 == c).expect("class").1;
    assert_ne!(hash_of(RasterClass::Bold), hash_of(RasterClass::Outline));
    // "M" at 700 is moved by the `gvar`: not the default outline.
    let font = Font::from_bytes(crate::test_support::variable_latin_bytes(), 0).expect("font");
    let m = char_glyph(&font, 'M');
    let mut p = TextPainter::new(font);
    let at = |p: &mut TextPainter, weight| {
        let case = CorpusCase {
            glyph: m,
            px: 48.0,
            bucket: 0,
            weight,
        };
        let r = record_glyph(p, case);
        (r.w, r.h, r.left, r.top, r.bytes)
    };
    assert_ne!(at(&mut p, 700), at(&mut p, weight::REGULAR));
}

/// The bytes of a system font file, or `None`, with the reason printed, where it does not exist
/// (a machine that is not a Mac). Any other read error fails.
fn system_font(path: &str) -> Option<Vec<u8>> {
    match std::fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("skipped: no {path} (a macOS system font)");
            None
        }
        Err(e) => panic!("{path}: {e}"),
    }
}

/// A `CFF ` font (Android's CJK fallback, Noto Sans CJK, is one too).
const HIRAGINO_GB: &str = "/System/Library/Fonts/Hiragino Sans GB.ttc";
/// A `CFF2` font with an `fvar`; face [`SF_DEVANAGARI`] is ".SF Devanagari".
const SF_INDIA: &str = "/System/Library/Fonts/SFIndia.ttc";
const SF_DEVANAGARI: u32 = 1;
const CFF_GLYPHS: [char; 5] = ['漢', '字', 'あ', 'A', 'g'];
const CFF2_GLYPHS: [char; 4] = ['क', 'ष', 'अ', 'ह'];
/// [`corpus_hash`] of the `CFF ` class: face 0 of [`HIRAGINO_GB`], [`CFF_GLYPHS`] at
/// [`CORPUS_CJK_PX`] in each bucket. The pixels were swash's, and the outline path drew all 40
/// glyphs with no byte different from swash's, so the hash is swash's.
const CFF_OUTLINES_HASH: u64 = 0x28f4_757f_4bb1_ef22;
/// The same for face [`SF_DEVANAGARI`] of [`SF_INDIA`] and [`CFF2_GLYPHS`]. The pixels were
/// swash's, drawn directly while the pre-pass refused a `CFF2` face with an `fvar`; the outline
/// path draws all 32 glyphs with no byte different from swash's, so the hash is swash's.
const CFF2_OUTLINES_HASH: u64 = 0x613f_f7f1_99c7_3aa3;

/// Face 0 of [`HIRAGINO_GB`] with [`CFF_GLYPHS`] at [`CORPUS_CJK_PX`] in each bucket, or `None`
/// where the font does not exist.
fn cff_sets() -> Option<Vec<CorpusSet>> {
    let bytes = system_font(HIRAGINO_GB)?;
    let font = Font::from_bytes(bytes, 0).expect("Hiragino Sans GB loads");
    let glyphs = CFF_GLYPHS.map(|c| char_glyph(&font, c));
    let cases = grey_cases(&glyphs, &CORPUS_CJK_PX, weight::REGULAR);
    Some(vec![CorpusSet { font, cases }])
}

#[test]
#[ignore = "reads macOS system fonts"]
fn cff_outlines_are_pinned() {
    let Some(sets) = cff_sets() else {
        return;
    };
    let records = record_sets(sets);
    assert!(records.iter().all(|r| r.w > 0 && r.h > 0), "a blank glyph");
    let got = [("Cff".to_string(), corpus_hash(&records))];
    assert_hashes(&got, Some(&[("Cff".to_string(), CFF_OUTLINES_HASH)]));
}

/// Face [`SF_DEVANAGARI`] of [`SF_INDIA`], a variable `CFF2` face, or `None` where the font does
/// not exist.
fn cff2_font() -> Option<Font> {
    let bytes = system_font(SF_INDIA)?;
    Some(Font::from_bytes(bytes, SF_DEVANAGARI).expect("a variable CFF2 face loads"))
}

/// Face [`SF_DEVANAGARI`] of [`SF_INDIA`] with [`CFF2_GLYPHS`] at [`CORPUS_CJK_PX`] in each
/// bucket, or `None` where the font does not exist.
fn cff2_sets() -> Option<Vec<CorpusSet>> {
    let font = cff2_font()?;
    let glyphs = CFF2_GLYPHS.map(|c| char_glyph(&font, c));
    let cases = grey_cases(&glyphs, &CORPUS_CJK_PX, weight::REGULAR);
    Some(vec![CorpusSet { font, cases }])
}

#[test]
#[ignore = "reads macOS system fonts"]
fn cff2_outlines_are_pinned() {
    let Some(sets) = cff2_sets() else {
        return;
    };
    let records = record_sets(sets);
    assert!(records.iter().all(|r| r.w > 0 && r.h > 0), "a blank glyph");
    let got = [("Cff2".to_string(), corpus_hash(&records))];
    assert_hashes(&got, Some(&[("Cff2".to_string(), CFF2_OUTLINES_HASH)]));
}

#[test]
#[ignore = "reads macOS system fonts"]
fn a_variable_cff2_face_draws_at_two_weights() {
    let Some(font) = cff2_font() else {
        return;
    };
    let glyphs = CFF2_GLYPHS.map(|c| char_glyph(&font, c));
    assert_eq!(
        font.call(weight::has_wght_axis),
        Some(true),
        "a usable wght axis"
    );
    let mut p = TextPainter::new(font);
    let mut at = |weight| -> Vec<GlyphRecord> {
        let cases = grey_cases(&glyphs, &CORPUS_CJK_PX, weight);
        cases.iter().map(|&c| record_glyph(&mut p, c)).collect()
    };
    let (regular, heavy) = (at(weight::REGULAR), at(weight::BOLD));
    for records in [&regular, &heavy] {
        assert!(records.iter().all(|r| r.w > 0 && r.h > 0), "a blank glyph");
    }
    assert_ne!(corpus_hash(&regular), corpus_hash(&heavy));
}

/// The committed `COLR` version 0 fixture (`tests/fixtures/MPLUS1p-Latin-COLRv0.ttf`): the
/// Latin fixture with "O" as four overlapping layers ("O" in blue at alpha 128, "g" in opaque
/// green, "@" in red at alpha 160 and "W" in the foreground, so edges and overlaps blend) and "I"
/// as one layer in opaque green.
fn colr_v0_fixture_bytes() -> Vec<u8> {
    use crate::test_support::{colr_table, cpal_table, latin_bytes, latin_glyph, with_table};
    let (o, i) = (latin_glyph('O'), latin_glyph('I'));
    let layers = [
        (o, 0),
        (latin_glyph('g'), 1),
        (latin_glyph('@'), 2),
        (latin_glyph('W'), 0xFFFF),
    ];
    let colr = colr_table(0, &[(o, &layers), (i, &[(i, 1)])]);
    let palette = [[0, 0, 255, 128], [0, 200, 0, 255], [255, 0, 0, 160]];
    let with_colr = with_table(&latin_bytes(), b"COLR", &colr);
    with_table(&with_colr, b"CPAL", &cpal_table(&palette))
}

/// [`corpus_hash`] of the painter's records for [`colr_v0_fixture_bytes`]: "O" as four
/// overlapping see-through layers and "I" as one layer, at 17, 32 and 48 px. The corpus class
/// `ColrV0` has single layers only, so this pins the blend of layers over each other. Its "O" is
/// the four-layer glyph of [`LAYER_COUNTS_HASH`], which was accepted against swash's live
/// output; its "I" is one opaque layer, as the `ColrV0` class has.
const OVERLAPPING_LAYERS_HASH: u64 = 0x2ba8_7c1e_76f4_54af;

#[test]
fn overlapping_layers_are_pinned() {
    use crate::test_support::latin_glyph;
    let font = Font::from_bytes(colr_v0_fixture_bytes(), 0).expect("font");
    let glyphs = [latin_glyph('O'), latin_glyph('I')];
    let cases = color_cases(&glyphs, &[17.0, 32.0, 48.0]);
    let records = record_sets(vec![CorpusSet { font, cases }]);
    assert!(records.iter().all(|r| r.w > 0 && r.h > 0), "a blank glyph");
    assert_eq!(corpus_hash(&records), OVERLAPPING_LAYERS_HASH);
}

/// The Latin fixture with "O" as the first `layers` (1 to 4) of four overlapping version 0
/// layers: "O" in blue at alpha 128, "g" in opaque green, "@" in red at alpha 160 and "W" in
/// the foreground, so edges and overlaps blend.
fn overlapping_layers_bytes(layers: usize) -> Vec<u8> {
    use crate::test_support::{colr_table, cpal_table, latin_bytes, latin_glyph, with_table};
    let o = latin_glyph('O');
    let all = [
        (o, 0),
        (latin_glyph('g'), 1),
        (latin_glyph('@'), 2),
        (latin_glyph('W'), 0xFFFF),
    ];
    let colr = colr_table(0, &[(o, &all[..layers])]);
    let palette = [[0, 0, 255, 128], [0, 200, 0, 255], [255, 0, 0, 160]];
    let with_colr = with_table(&latin_bytes(), b"COLR", &colr);
    with_table(&with_colr, b"CPAL", &cpal_table(&palette))
}

/// [`corpus_hash`] of the painter's records of "O" in [`overlapping_layers_bytes`] with 1, 2, 3
/// and 4 layers, each at 11, 17, 24, 32, 48 and 96 px (24 glyphs). Recorded from the painter in
/// the same run as a test against swash's live output (which left the tree with swash) that
/// showed each alpha of the same glyphs within 2 per layer of swash's, swash's never higher
/// (swash truncates its blend twice in each layer), and each premultiplied color channel within
/// the same bound, with size and place equal.
const LAYER_COUNTS_HASH: u64 = 0xc003_bfab_8a8d_faa2;

#[test]
fn layer_counts_are_pinned() {
    use crate::test_support::latin_glyph;
    let mut records = Vec::new();
    for layers in 1..=4 {
        let set = CorpusSet {
            font: Font::from_bytes(overlapping_layers_bytes(layers), 0).expect("font"),
            cases: color_cases(&[latin_glyph('O')], &[11.0, 17.0, 24.0, 32.0, 48.0, 96.0]),
        };
        records.extend(record_sets(vec![set]));
    }
    assert!(records.iter().all(|r| r.w > 0 && r.h > 0), "a blank glyph");
    assert_eq!(corpus_hash(&records), LAYER_COUNTS_HASH);
}

/// Two see-through layers of the same stem blend as source-over: red at alpha 128 under blue at
/// alpha 128 gives alpha 191.25 and, straight, (85, 0, 170) where both cover. A pin recorded
/// from the painter's own output would pass a wrong blend that was recorded; this does not.
#[test]
fn two_layers_blend_as_source_over() {
    use crate::test_support::{colr_table, cpal_table, latin_bytes, latin_glyph, with_table};
    let i = latin_glyph('I');
    let colr = colr_table(0, &[(i, &[(i, 0), (i, 1)])]);
    let palette = [[255, 0, 0, 128], [0, 0, 255, 128]];
    let bytes = with_table(
        &with_table(&latin_bytes(), b"COLR", &colr),
        b"CPAL",
        &cpal_table(&palette),
    );
    let set = CorpusSet {
        font: Font::from_bytes(bytes, 0).expect("font"),
        cases: color_cases(&[i], &[96.0]),
    };
    let records = record_sets(vec![set]);
    // The stem's inside, where both layers cover every pixel fully: the pixels of the highest
    // alpha (an edge pixel is covered only in part).
    let top = records[0]
        .bytes
        .chunks(4)
        .map(|p| p[3])
        .max()
        .expect("pixels");
    let inside: Vec<&[u8]> = records[0].bytes.chunks(4).filter(|p| p[3] == top).collect();
    assert!(inside.len() > 100, "{} pixels", inside.len());
    for p in inside {
        let near = |got: u8, want: i32| (i32::from(got) - want).abs() <= 3;
        assert!(
            near(p[3], 191) && near(p[0], 85) && near(p[1], 0) && near(p[2], 170),
            "{p:?}"
        );
    }
}

/// The strike fixture's "O" at 11, 16, 17, 20.5, 24, 40 and 64 px and the `CBDT` font's at 17
/// and 48 px (9 glyphs): the scaled sizes the strike class does not have. [`corpus_hash`] of
/// the strike path's records, recorded in the same run as a test against swash's live output
/// (which left the tree with swash) that found every byte within 2 of swash's, size and place
/// equal.
const SCALED_STRIKES_HASH: u64 = 0xc214_966d_ef17_265a;

#[test]
fn scaled_strike_sizes_are_pinned() {
    use crate::test_support::{cbdt_font_bytes, latin_glyph};
    let o = latin_glyph('O');
    let at = |bytes: Vec<u8>, sizes: &[f32]| CorpusSet {
        font: Font::from_bytes(bytes, 0).expect("font"),
        cases: color_cases(&[o], sizes),
    };
    let sets = vec![
        at(
            strike_fixture_bytes(),
            &[11.0, 16.0, 17.0, 20.5, 24.0, 40.0, 64.0],
        ),
        at(cbdt_font_bytes(false, 2, 5), &[17.0, 48.0]),
    ];
    let records = record_sets(sets);
    assert!(records.iter().all(|r| r.w > 0 && r.h > 0), "a blank glyph");
    assert_eq!(corpus_hash(&records), SCALED_STRIKES_HASH);
}

/// The committed fixture is what [`colr_v0_fixture_bytes`] makes; `UPDATE_COLR_V0_FIXTURE=1`
/// writes it again.
#[test]
fn colr_v0_fixture_is_its_builders_output() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/MPLUS1p-Latin-COLRv0.ttf"
    );
    let built = colr_v0_fixture_bytes();
    if std::env::var_os("UPDATE_COLR_V0_FIXTURE").is_some() {
        std::fs::write(path, &built).expect("the fixture is written");
    }
    let committed = std::fs::read(path).expect("the fixture is committed");
    assert!(
        committed == built,
        "the fixture differs from its builder's output"
    );
    let font = Font::from_bytes(committed, 0).expect("the fixture loads");
    assert_eq!(font.color_format(), ColorFormat::Layers);
}

/// The committed strike fixture (`tests/fixtures/MPLUS1p-Latin-CBDT.ttf`): the Latin fixture
/// with "I" and "O" as a red disc of 32 px in one `CBDT` strike at 32 ppem, placed 28 px above
/// the baseline. The PNG is filtered with Paeth and compressed with Huffman codes of its own.
fn strike_fixture_bytes() -> Vec<u8> {
    use crate::raster::png::tests::encode::{Deflate, Spec, png};
    use crate::raster::png::tests::fonts::{CbdtGlyph, with_cbdt};
    use crate::test_support::{latin_bytes, latin_glyph};
    let rows = red_disc(32);
    let disc = png(&Spec {
        w: 32,
        h: 32,
        color_type: 6,
        depth: 8,
        rows: &rows,
        filters: &[4],
        deflate: Deflate::Dynamic,
        idat_chunks: 1,
        palette: &[],
        trns: &[],
    });
    let mut glyphs = [latin_glyph('I'), latin_glyph('O')].map(|g| CbdtGlyph::of(g, &disc, 0, 28));
    glyphs.sort_by_key(|g| g.glyph);
    with_cbdt(&latin_bytes(), 32, &glyphs)
}

/// The committed `sbix` strike fixture (`tests/fixtures/MPLUS1p-Latin-sbix.ttf`): the Latin
/// fixture with "I" and "O" as the disc of [`strike_fixture_bytes`] in one `sbix` strike at 32
/// ppem with an origin offset of 0, and a `name` table whose one record names the family
/// "Apple Color Emoji", so the `sbix` placement rule of that font applies (the font is the
/// Latin fixture, not Apple's).
fn sbix_fixture_bytes() -> Vec<u8> {
    use crate::raster::png::tests::encode::{Deflate, Spec, png};
    use crate::raster::png::tests::fonts::{SbixEntry, font_of, name_table, sbix_strikes, tables};
    use crate::test_support::{latin_bytes, latin_glyph, latin_num_glyphs};
    let rows = red_disc(32);
    let disc = png(&Spec {
        w: 32,
        h: 32,
        color_type: 6,
        depth: 8,
        rows: &rows,
        filters: &[4],
        deflate: Deflate::Dynamic,
        idat_chunks: 1,
        palette: &[],
        trns: &[],
    });
    let entries = [latin_glyph('I'), latin_glyph('O')].map(|g| SbixEntry::png(g, &disc));
    let mut tables = tables(&latin_bytes());
    tables.retain(|t| &t.0 != b"name");
    tables.push((*b"name", name_table("Apple Color Emoji")));
    tables.push((
        *b"sbix",
        sbix_strikes(latin_num_glyphs(), &[(32, &entries)]),
    ));
    font_of(tables)
}

/// A committed strike fixture is what its builder makes (`UPDATE_STRIKE_FIXTURE=1` writes it
/// again), and draws "I" and "O" in colour from its disc.
fn assert_strike_fixture(file: &str, built: Vec<u8>) {
    let path = format!("{}/tests/fixtures/{file}", env!("CARGO_MANIFEST_DIR"));
    if std::env::var_os("UPDATE_STRIKE_FIXTURE").is_some() {
        std::fs::write(&path, &built).expect("the fixture is written");
    }
    let committed = std::fs::read(&path).expect("the fixture is committed");
    assert!(
        committed == built,
        "{file} differs from its builder's output"
    );
    let font = Font::from_bytes(committed, 0).expect("the fixture loads");
    assert_eq!(font.color_format(), ColorFormat::Bitmap);
    let mut p = TextPainter::new(font);
    let mut scene = Scene::default();
    p.draw(&mut scene, "IO", (0.0, 40.0), 32.0, WHITE);
    let inst = testing::instances(&scene);
    assert_eq!(inst.color_glyphs.len(), 2, "both glyphs draw in color");
    let texels = color_texels(&p.take_uploads(), &inst.color_glyphs[0]);
    assert_eq!(texels, red_disc(32), "the disc's pixels");
}

#[test]
fn strike_fixtures_are_their_builders_output() {
    assert_strike_fixture("MPLUS1p-Latin-CBDT.ttf", strike_fixture_bytes());
    assert_strike_fixture("MPLUS1p-Latin-sbix.ttf", sbix_fixture_bytes());
}

/// The version 0 glyphs that draw nothing: a record of no layers and layers whose outline has no
/// point draw blank, and a layer in a color of alpha 0 draws a transparent box.
#[test]
fn empty_layers_draw_blank_or_transparent() {
    use crate::test_support::{colr_table, cpal_table, latin_bytes, latin_glyph, with_table};
    let (o, space) = (latin_glyph('O'), latin_glyph(' '));
    let none: [(u16, u16); 0] = [];
    let fonts = [
        (colr_table(0, &[(o, &none[..])]), [0, 0, 0, 0]),
        (
            colr_table(0, &[(o, &[(space, 0), (space, 0)])]),
            [255, 0, 0, 255],
        ),
        (colr_table(0, &[(o, &[(o, 0)])]), [255, 0, 0, 0]),
    ];
    for (n, (colr, color)) in fonts.into_iter().enumerate() {
        let bytes = with_table(
            &with_table(&latin_bytes(), b"COLR", &colr),
            b"CPAL",
            &cpal_table(&[color]),
        );
        let font = Font::from_bytes(bytes, 0).expect("font");
        let set = CorpusSet {
            font,
            cases: color_cases(&[o], &[17.0, 48.0]),
        };
        for r in record_sets(vec![set]) {
            if n < 2 {
                assert_eq!((r.w, r.h, r.bytes.len()), (0, 0, 0), "font {n}");
            } else {
                assert!(r.w > 0 && r.h > 0, "font {n}");
                assert!(r.bytes.iter().all(|&b| b == 0), "font {n}: not transparent");
            }
        }
    }
}

const APPLE_EMOJI_FILE: &str = "/System/Library/Fonts/Apple Color Emoji.ttc";
/// The SHA-256 of [`APPLE_EMOJI_FILE`] the pins below were recorded from (macOS 27.3).
const APPLE_EMOJI_SHA256: &str = "12bc8221a908c5bcf05f0fce940d3c3f6e9d09d8d806ffe31a969b4ac9be8f9e";
/// Per face of that file, the hash of every glyph's strike bitmap at the sizes of
/// [`apple_emoji_sizes`]: each drawn glyph's size, place and bytes, in glyph then size order, as
/// [`apple_emoji_hash`] folds them. 46,800 bitmaps a face (3,172 more draw nothing). Recorded
/// in the same run as a test against swash's live output (which left the tree with swash)
/// that found each bitmap equal in size and place, and equal in every byte at a strike's own
/// size and within 2 scaled (the largest difference found was 0).
const APPLE_EMOJI_HASHES: [u64; 2] = [0x9096_2baf_f883_1c8f, 0x3e28_e69e_fd1a_ef4a];

/// Apple Color Emoji's strike sizes and, besides them, 17, 20.5, 33 and 200 px.
fn apple_emoji_sizes() -> Vec<f32> {
    let mut sizes = vec![20.0, 26.0, 32.0, 40.0, 48.0, 52.0, 64.0, 96.0, 160.0];
    sizes.extend([17.0, 20.5, 33.0, 200.0]);
    sizes
}

/// The hash of every drawn colour bitmap of `font` at `sizes`: the records' own hashes, folded
/// in order with xor then FNV's prime.
fn apple_emoji_hash(font: &Font, sizes: &[f32]) -> (u64, usize) {
    use crate::raster::{Raster, RasterScratch, rasterise};
    let glyphs = font
        .call(|m| u16::try_from(m.num_glyphs()).unwrap_or(u16::MAX))
        .expect("the font reads");
    let mut scratch = RasterScratch::default();
    let look = weight::Raster::default();
    let (mut hash, mut drawn) = (0xcbf2_9ce4_8422_2325_u64, 0);
    for glyph in 0..glyphs {
        for &px in sizes {
            let request =
                crate::test_support::request_at_32px(glyph, weight::REGULAR, ColorFormat::Bitmap);
            let request = crate::raster::RasterRequest {
                px,
                max_grey_px: MAX_GREY_ATLAS_PX,
                ..request
            };
            let Some(Raster::Color(b)) = rasterise(font, &mut scratch, &request, &look) else {
                continue;
            };
            drawn += 1;
            let record = GlyphRecord {
                w: b.w,
                h: b.h,
                left: b.left,
                top: b.top,
                bytes: b.data,
            };
            hash ^= corpus_hash(&[record]);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    (hash, drawn)
}

/// Apple Color Emoji's two faces at every glyph and size of [`apple_emoji_sizes`], pinned. The
/// pins are of one version of the file, so they are checked only against the file whose SHA-256
/// is [`APPLE_EMOJI_SHA256`]: another file (a macOS update) is skipped, with the reason printed.
/// Run it in release.
#[test]
#[ignore = "reads a large system font file; run in release"]
fn apple_emoji_strikes_are_pinned() {
    let Some(bytes) = system_font(APPLE_EMOJI_FILE) else {
        return;
    };
    let sha = sha256_hex(&bytes);
    if sha != APPLE_EMOJI_SHA256 {
        eprintln!("skipped: the file is {sha}, the pins were recorded from {APPLE_EMOJI_SHA256}");
        return;
    }
    let data = crate::font::FontData::from(bytes);
    for (face, want) in (0..2).zip(APPLE_EMOJI_HASHES) {
        let font = Font::from_data(data.clone(), face).expect("the face loads");
        let (hash, drawn) = apple_emoji_hash(&font, &apple_emoji_sizes());
        assert_eq!(drawn, 46_800, "face {face}");
        assert_eq!(hash, want, "face {face}");
    }
}

const SYSTEM_EMOJI: [&str; 4] = ["\u{1F600}", "\u{1F44D}", "\u{1F389}", "\u{1F680}"];
const SYSTEM_EMOJI_PX: [f32; 3] = [20.0, 32.0, 48.0];
/// Apple Color Emoji's `(w, h, left, top)` of [`SYSTEM_EMOJI`] at each of [`SYSTEM_EMOJI_PX`]
/// (its `sbix` strikes, placed by swash's rule).
const APPLE_EMOJI_BOUNDS: [[(u32, u32, i32, i32); 4]; 3] = [
    [(20, 20, 0, 17); 4],
    [(32, 32, 0, 28); 4],
    [(48, 48, 0, 42); 4],
];

#[test]
#[ignore = "reads a large system font file"]
fn system_emoji_bounds_are_pinned() {
    let custom = std::env::var_os("UI_TEXT_EMOJI_FONT");
    let path = custom
        .clone()
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "/System/Library/Fonts/Apple Color Emoji.ttc".into());
    let Some(bytes) = system_font(&path.to_string_lossy()) else {
        return;
    };
    let font = Font::from_bytes(bytes, 0).expect("the emoji font loads");
    let ids: Vec<u16> = SYSTEM_EMOJI
        .iter()
        .map(|e| crate::shape(&font, e, 32.0)[0].id)
        .collect();
    let mut p = TextPainter::new(font);
    let bounds = SYSTEM_EMOJI_PX.map(|px| {
        let mut row = [(0, 0, 0, 0); 4];
        for (b, &glyph) in row.iter_mut().zip(&ids) {
            let case = CorpusCase {
                glyph,
                px,
                bucket: 0,
                weight: weight::REGULAR,
            };
            let r = record_glyph(&mut p, case);
            assert_eq!(r.bytes.len(), (r.w * r.h * 4) as usize, "in color");
            *b = (r.w, r.h, r.left, r.top);
        }
        row
    });
    if custom.is_some() {
        eprintln!("skipped: the pins are Apple Color Emoji's; UI_TEXT_EMOJI_FONT gives {bounds:?}");
        return;
    }
    assert_eq!(bounds, APPLE_EMOJI_BOUNDS);
}

/// The Text page's paragraphs (`framebind-gallery`'s `scene_set/text_page.rs`, copied: this
/// crate cannot depend on the gallery).
const TEXT_PAGE: [&str; 3] = [
    "The first paragraph of the fixture page holds plain sentences of ordinary length. They \
     wrap at the edge of the column and break only between words, as body text does.",
    "A second paragraph follows with different words, so the atlas holds more than one set of \
     shapes: numbers such as 1234567890, punctuation, and a few longer words like \
     configuration and measurement.",
    "The third paragraph is short.",
];

/// The mean time of one atlas miss over `cases` of `font`: each round clears the atlas, then
/// asks the painter for every case, as a draw does on a miss (the face read, the weight, the
/// size check, the rasterising and the atlas insert; not the shaping or the upload).
fn miss_time(font: Font, cases: &[CorpusCase], rounds: u32) -> std::time::Duration {
    let mut p = TextPainter::new(font);
    let format = p.color_format(0);
    let mut total = std::time::Duration::ZERO;
    for _ in 0..rounds {
        p.clear_glyphs();
        drop(p.take_uploads());
        let before = p.rasterised;
        let start = std::time::Instant::now();
        for &c in cases {
            let missed = p.entry(corpus_key(c), format, c.px, false);
            assert!(matches!(missed, Found::Entry(..)), "the glyph fits");
        }
        total += start.elapsed();
        assert_eq!(p.rasterised - before, cases.len(), "every case missed");
        drop(p.take_uploads());
    }
    total / (rounds * cases.len() as u32)
}

/// Runs `misses` strike misses with each stage timed (a pass apart from the timing of the whole,
/// so that one has no clock reads in it), and prints the time per miss of each stage: the chunk
/// walk and CRC-32, the inflater (its Adler-32 included, and printed apart), the filters, the
/// conversion to RGBA, the scaling and the wipes of the buffers when they are dropped.
fn print_stages<T>(run: impl FnOnce() -> T, misses: u32) {
    crate::raster::png::stage_times();
    crate::raster::png::time_stages(true);
    run();
    crate::raster::png::time_stages(false);
    let names = [
        "chunks+CRC",
        "inflate",
        "of which Adler",
        "unfilter",
        "RGBA",
        "resample",
        "wipes",
    ];
    let times = crate::raster::png::stage_times();
    let line: Vec<String> = names
        .iter()
        .zip(times)
        .map(|(name, ns)| format!("{name} {:.2} us", ns as f64 / f64::from(misses) / 1000.0))
        .collect();
    println!("    per miss: {}", line.join(", "));
}

/// A `side` x `side` strike of smooth color, so its PNG is not trivially small.
fn gradient(side: u32) -> Vec<u8> {
    (0..side * side)
        .flat_map(|i| {
            let (x, y) = (i % side, i / side);
            [(x * 255 / side) as u8, (y * 255 / side) as u8, 128, 255]
        })
        .collect()
}

/// Prints the time of one glyph miss for outline glyphs (the Text page's glyphs at 17 and
/// 48 px), strike glyphs (PNG decode, and decode plus scale) and COLRv1 glyphs. Run it with
/// `cargo test -p framebind-text --release glyph_miss_time -- --ignored --nocapture`.
#[test]
#[ignore = "a benchmark: run in release with --nocapture"]
fn glyph_miss_time() {
    use crate::test_support::{latin_glyph, sbix_font_bytes};
    let rounds = if cfg!(debug_assertions) { 1 } else { 50 };
    let full = font();
    let mut text_ids: Vec<u16> = TEXT_PAGE
        .iter()
        .flat_map(|t| crate::shape(&full, t, 17.0).into_iter().map(|g| g.id))
        .collect();
    text_ids.sort_unstable();
    text_ids.dedup();
    for px in CORPUS_CJK_PX {
        let cases = grey_cases(&text_ids, &[px], weight::REGULAR);
        let each = miss_time(font(), &cases, rounds);
        println!(
            "outline, Text page, {} glyphs at {px} px: {each:?}",
            cases.len()
        );
    }
    let o = latin_glyph('O');
    let strike = || sbix_font_bytes(136, 136, 136, &gradient(136));
    for px in [136.0, 48.0] {
        let font = Font::from_bytes(strike(), 0).expect("font");
        let cases = color_cases(&[o], &[px]);
        let each = miss_time(font, &cases, rounds);
        println!("strike, sbix 136 ppem PNG at {px} px: {each:?}");
        let font = Font::from_bytes(strike(), 0).expect("font");
        print_stages(|| miss_time(font, &cases, rounds), rounds);
    }
    if let Some(bytes) = system_font("/System/Library/Fonts/Apple Color Emoji.ttc") {
        let font = Font::from_bytes(bytes.clone(), 0).expect("font");
        let ids: Vec<u16> = SYSTEM_EMOJI
            .iter()
            .map(|e| crate::shape(&font, e, 48.0)[0].id)
            .collect();
        let cases = color_cases(&ids, &[48.0]);
        let each = miss_time(font, &cases, rounds);
        println!("strike, Apple Color Emoji, 4 glyphs at 48 px: {each:?}");
        let font = Font::from_bytes(bytes, 0).expect("font");
        print_stages(
            || miss_time(font, &cases, rounds),
            rounds * ids.len() as u32,
        );
    }
    let noto = Font::from_bytes(noto_colrv1_bytes(), 0).expect("font");
    let ids: Vec<u16> = NOTO_EMOJI
        .iter()
        .map(|e| crate::shape(&noto, e, 48.0)[0].id)
        .collect();
    let each = miss_time(noto, &color_cases(&ids, &[48.0]), rounds);
    println!(
        "COLRv1, Noto subset, {} glyphs at 48 px: {each:?}",
        ids.len()
    );
}

/// Prints what `TextPainter::wipe` costs a painter over each font, and what the first layout
/// after it costs, against the same without the model's renewal (`clear_text_caches` and
/// `clear_glyphs`, which `wipe` is made of): the renewal parses the font's model again, and the
/// layout after it builds harfrust's caches and the weight instances anew. Run it with
/// `cargo test -p framebind-text --release wipe_and_first_layout_time -- --ignored --nocapture`.
#[test]
#[ignore = "a benchmark: run in release with --nocapture"]
fn wipe_and_first_layout_time() {
    let fonts: [(&str, Option<Vec<u8>>, &str); 4] = [
        (
            "M+ 1p, full",
            Some(crate::test_support::full_bytes()),
            TEXT_PAGE[0],
        ),
        (
            "SF (SFNS.ttf)",
            system_font("/System/Library/Fonts/SFNS.ttf"),
            "The quick brown fox jumps over the lazy dog, 0123456789.",
        ),
        (
            "Arial Unicode",
            system_font("/System/Library/Fonts/Supplemental/Arial Unicode.ttf"),
            "The quick brown fox jumps over the lazy dog, 0123456789.",
        ),
        (
            "Apple Color Emoji",
            system_font("/System/Library/Fonts/Apple Color Emoji.ttc"),
            "\u{1F600}\u{1F44D}\u{1F389}\u{1F680}",
        ),
    ];
    let rounds = if cfg!(debug_assertions) { 1 } else { 200 };
    for (name, bytes, text) in fonts {
        let Some(bytes) = bytes else { continue };
        let font = Font::from_bytes(bytes, 0).expect("font");
        let mut painter = TextPainter::new(font);
        let style = TextStyle::new(17.0);
        // [wipe, layout after it] for the full wipe, then for the same without the renewal.
        let mut totals = [[std::time::Duration::ZERO; 2]; 2];
        for _ in 0..rounds {
            for (which, full) in [true, false].into_iter().enumerate() {
                painter.layout(text, &style, None);
                let t = std::time::Instant::now();
                if full {
                    painter.wipe();
                } else {
                    painter.clear_text_caches();
                    painter.clear_glyphs();
                }
                totals[which][0] += t.elapsed();
                let t = std::time::Instant::now();
                painter.layout(text, &style, None);
                totals[which][1] += t.elapsed();
            }
        }
        let us = |d: std::time::Duration| d.as_secs_f64() * 1e6 / f64::from(rounds);
        println!(
            "{name}: wipe {:.1} us, layout after {:.1} us; without the renewal: {:.1} us and {:.1} us",
            us(totals[0][0]),
            us(totals[0][1]),
            us(totals[1][0]),
            us(totals[1][1]),
        );
    }
}

fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend(((data.len() as u64) * 8).to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 64];
        for (i, c) in block.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7]
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [
                t1.wrapping_add(t2),
                v[0],
                v[1],
                v[2],
                v[3].wrapping_add(t1),
                v[4],
                v[5],
                v[6],
            ];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(v[i]);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

/// Eight lines of different letters, far enough apart (160 px at 16 px, the skip's margin being
/// 64) that only the lines a clip reaches are near it.
fn spread_lines(p: &mut TextPainter) -> TextLayout {
    let style = TextStyle::new(16.0).with_line_height(10.0);
    p.layout("A\nB\nC\nD\nE\nF\nG\nH", &style, None)
}

/// The grey glyphs `layout` draws at `at` under `clip`.
fn drawn_under(p: &mut TextPainter, layout: &TextLayout, clip: Rect, at: (f32, f32)) -> usize {
    let mut scene = Scene::default();
    scene.push_clip(clip);
    p.draw_layout(&mut scene, layout, at, WHITE);
    testing::instances(&scene).glyphs.len()
}

#[test]
fn lines_outside_the_clip_rasterise_nothing() {
    let mut p = TextPainter::new(font());
    let layout = p.layout("Network", &TextStyle::new(16.0), None);
    p.atlas_mut().take_uploads();
    let clip = Rect {
        x: 100.0,
        y: 100.0,
        w: 200.0,
        h: 100.0,
    };
    let above = (150.0, -200.0);
    let below = (150.0, 400.0);
    let left = (-300.0, 140.0);
    let right = (500.0, 140.0);
    for at in [above, below, left, right] {
        assert_eq!(drawn_under(&mut p, &layout, clip, at), 0, "{at:?}");
        assert_eq!(p.rasterised(), 0, "{at:?}");
        assert!(p.atlas_mut().take_uploads().is_empty(), "{at:?}");
    }
    // The clip moves over the text placed right of it, and it is drawn.
    let moved = Rect { x: 450.0, ..clip };
    assert_eq!(drawn_under(&mut p, &layout, moved, right), 7);
    assert!(p.rasterised() > 0);
}

#[test]
fn only_the_lines_near_the_clip_are_looked_up() {
    let mut p = TextPainter::new(font());
    let layout = spread_lines(&mut p);
    let first = Rect {
        x: 0.0,
        y: 0.0,
        w: 100.0,
        h: layout.line_px,
    };
    assert_eq!(drawn_under(&mut p, &layout, first, (0.0, 0.0)), 1);
    assert_eq!(p.rasterised(), 1);
    // Scrolled: the fifth line is where the first was.
    let at = (0.0, -4.0 * layout.line_px);
    assert_eq!(drawn_under(&mut p, &layout, first, at), 1);
    assert_eq!(p.rasterised(), 2);
}

#[test]
fn a_scaled_layout_outside_the_clip_rasterises_nothing() {
    let mut p = TextPainter::new(font());
    let layout = p.layout("Network", &TextStyle::new(16.0), None);
    let mut scene = Scene::default();
    scene.push_clip(Rect {
        x: 0.0,
        y: 0.0,
        w: 100.0,
        h: 100.0,
    });
    p.draw_layout_scaled(&mut scene, &layout, (0.0, 400.0), 2.0, WHITE);
    p.draw_layout_scaled(&mut scene, &layout, (400.0, 0.0), 0.5, WHITE);
    // At this scale the line's margin ends above the clip; scaled more, it reaches into it.
    p.draw_layout_scaled(&mut scene, &layout, (0.0, -200.0), 2.0, WHITE);
    assert_eq!(p.rasterised(), 0);
    p.draw_layout_scaled(&mut scene, &layout, (0.0, -40.0), 4.0, WHITE);
    assert!(p.rasterised() > 0);
}

/// The primitives of the scene and their order.
fn everything(scene: &Scene) -> impl PartialEq + std::fmt::Debug + use<> {
    let inst = testing::instances(scene);
    let color: Vec<_> = inst
        .color_glyphs
        .iter()
        .map(|g| (g.bounds, g.uv, g.clip, g.opacity))
        .collect();
    (fields(&inst.glyphs), color, scene.batches())
}

#[test]
fn the_skip_changes_no_primitive() {
    let mut p = TextPainter::new(font());
    let text = "Alpha beta\ngamma delta\nepsilon\nzeta eta\ntheta iota\nkappa";
    let layout = p.layout(text, &TextStyle::new(16.0).with_line_height(2.0), None);
    // Partly inside: a band through the middle lines that cuts their glyphs.
    let clip = Rect {
        x: 20.0,
        y: 100.0,
        w: 30.0,
        h: 80.0,
    };
    for scale in [1.0, 0.7, 2.5] {
        let draw = |p: &mut TextPainter| {
            let mut scene = Scene::default();
            scene.push_clip(clip);
            p.draw_layout_scaled(&mut scene, &layout, (3.3, 7.6), scale, WHITE);
            scene
        };
        p.draw_every_line = true;
        let all = draw(&mut p);
        p.draw_every_line = false;
        let skipping = draw(&mut p);
        assert!(!testing::instances(&all).glyphs.is_empty(), "{scale}");
        assert_eq!(everything(&skipping), everything(&all), "{scale}");
    }
}

#[test]
fn a_glyph_reaching_three_em_out_of_its_line_is_drawn() {
    const EM: f32 = 16.0;
    let at = (200.0, 200.0);
    let mut p = TextPainter::new(font());
    let layout = p.layout("M", &TextStyle::new(EM), None);
    let line = &layout.lines[0];
    let key = GlyphKey {
        font_id: line.glyphs[0].font,
        glyph: line.glyphs[0].id,
        px_q: 64,
        subpx_x: 0,
        weight: 400,
    };
    let baseline = at.1 + line.baseline.floor();
    let width = line.width.ceil();
    let reach = 3.0 * EM;
    let ink = |x: f32, y: f32| Rect {
        x,
        y,
        w: 4.0,
        h: 4.0,
    };
    // The ink's offset from the pen (left, top), and a clip that only that ink reaches: above,
    // below, left and right of the line.
    let cases = [
        ((0, 48), ink(at.0, baseline - reach)),
        ((0, -40), ink(at.0, baseline + reach - 4.0)),
        ((-48, 8), ink(at.0 - reach, baseline - 8.0)),
        (
            (width as i32 + 44, 8),
            ink(at.0 + width + reach - 4.0, baseline - 8.0),
        ),
    ];
    for ((left, top), clip) in cases {
        p.clear_glyphs();
        let bitmap = Bitmap {
            w: 8,
            h: 8,
            left,
            top,
            data: vec![255; 64],
        };
        assert!(p.atlas.insert(key, bitmap).is_some());
        assert_eq!(drawn_under(&mut p, &layout, clip, at), 1, "{left} {top}");
    }
}

#[test]
fn a_glyph_placed_far_from_its_line_start_is_drawn() {
    let mut p = TextPainter::new(font());
    let mut layout = p.layout("MM", &TextStyle::new(16.0), None);
    // As a large negative kern or mark offset would leave it.
    layout.lines[0].glyphs[1].x = -300.0;
    layout.lines[0].glyphs[1].y = 250.0;
    let clip = Rect {
        x: 90.0,
        y: 440.0,
        w: 40.0,
        h: 40.0,
    };
    assert_eq!(drawn_under(&mut p, &layout, clip, (400.0, 200.0)), 1);
}

#[test]
fn with_no_clip_every_line_is_drawn() {
    let mut p = TextPainter::new(font());
    let layout = spread_lines(&mut p);
    let mut scene = Scene::default();
    p.draw_layout(&mut scene, &layout, (-5000.0, 90_000.0), WHITE);
    p.draw_layout_scaled(&mut scene, &layout, (-5000.0, 90_000.0), 2.0, WHITE);
    assert_eq!(testing::instances(&scene).glyphs.len(), 16);
}

#[test]
fn a_line_whose_box_is_not_finite_is_not_skipped() {
    let clip = Rect {
        x: 0.0,
        y: 0.0,
        w: 10.0,
        h: 10.0,
    };
    for bad in [f32::NAN, f32::INFINITY] {
        let mut p = TextPainter::new(font());
        let mut layout = p.layout("M", &TextStyle::new(16.0), None);
        layout.lines[0].baseline = bad;
        drawn_under(&mut p, &layout, clip, (500.0, 500.0));
        assert_eq!(p.rasterised(), 1, "{bad}");
    }
}
