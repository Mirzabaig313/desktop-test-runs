//! Entries for the fuzz targets in `fuzz/`: thin functions that take bytes and call the
//! crate-private decoders of outside input. The module exists only when cargo-fuzz builds with
//! `--cfg fuzzing`, so the public-API list and the stable build never see it.

use std::time::{Duration, Instant};

use framebind_render::color::Rgba;
use framebind_render::scene::Scene;

use crate::colr::{self, ColrGlyph};
use crate::fallback::FontCollection;
use crate::font::{ColorFormat, Font, MAX_COLLECTION_FACES, find_postscript};
use crate::fonts_xml;
use crate::layout::{MAX_GREY_ATLAS_PX, SUBPIXEL_BUCKETS, TextPainter};
use crate::raster::outline::OutlineScratch;
use crate::raster::png::{Checksums, MAX_STRIKE_SIDE_PX};
use crate::raster::strike::{self, StrikeGlyph};
use crate::raster::work::Work;
use crate::raster::{Raster, RasterRequest, RasterScratch, rasterise};
use crate::shape::{ShapeConfig, ShapedGlyph, Shaper, shape_run};
use crate::weight;
use crate::wrap::{TextLayout, TextStyle};

/// The most color glyphs one input draws: a font file can hold thousands, and one input must
/// stay fast.
const MAX_GLYPHS: u16 = 16;

/// The longest a grey glyph may take to draw. One at its budget takes about 1 ms in a release build
/// on an Apple M4 (`raster/work`); the fuzzer's build is instrumented and runs beside other work.
/// This is the one place that reads a clock: the budget counts, and here is seen that its count
/// follows the time.
const MAX_GREY_GLYPH_TIME: Duration = Duration::from_millis(30);

/// The longest a colour glyph may take: real emoji need far more than a grey glyph.
const MAX_COLOR_GLYPH_TIME: Duration = Duration::from_secs(4);

/// What `draw` gives, once it is seen to take at most `most`. A slow draw is tried twice more, and
/// the fastest counts: the first may have waited for the machine.
fn draw_in_time<T>(most: Duration, what: &str, mut draw: impl FnMut() -> T) -> T {
    let mut fastest = Duration::MAX;
    let mut drawn = None;
    for _ in 0..3 {
        let start = Instant::now();
        drawn = Some(draw());
        fastest = fastest.min(start.elapsed());
        if fastest <= most {
            break;
        }
    }
    assert!(fastest <= most, "{what} took {fastest:?}");
    drawn.expect("drawn at least once")
}

/// The language preferences `fonts_xml` tries on every file that parses.
const LANGS: [Option<&str>; 4] = [None, Some("ja-JP"), Some("zh-Hant-HK"), Some("und")];

/// Parses `bytes` as an Android `fonts.xml`. A file that parses holds at most the documented
/// number of families and fonts per family, and no font entry has an empty or oversized file name.
/// Then it goes through the public `FontCollection::from_fonts_xml` as the host calls it, with a
/// loader that has no file: family selection and the `lang` ordering run, and the result is
/// always the "bad font list" error because the primary font cannot be read.
pub fn fonts_xml(bytes: &[u8]) {
    let Ok(xml) = std::str::from_utf8(bytes) else {
        return;
    };
    let Ok(families) = fonts_xml::parse(xml) else {
        return;
    };
    assert!(families.len() <= fonts_xml::MAX_FAMILIES);
    for family in &families {
        assert!(family.fonts.len() <= fonts_xml::MAX_FONTS_PER_FAMILY);
        for font in &family.fonts {
            assert!(!font.file.is_empty() && font.file.len() <= fonts_xml::MAX_FILE_NAME);
        }
    }
    for lang in LANGS {
        let collection = FontCollection::from_fonts_xml(xml, lang, |_| None::<Vec<u8>>);
        assert!(collection.is_err());
    }
}

/// The pixel size, from 0.5 up to 1023.5 in halves: the layout accepts any positive finite size,
/// and `rasterise` (`layout/mod.rs`) draws a color glyph only below `MAX_COLOR_ATLAS_PX` (1024 px)
/// and returns a blank one at or above it.
fn px_of(raw: u16) -> f32 {
    f32::from(raw % 2047 + 1) / 2.0
}

/// Whether a panic at `file` is in `framebind-text`'s own source (the pre-pass, the load probe,
/// the raw readers) and not in a dependency such as read-fonts or harfrust.
fn in_own_source(file: &str) -> bool {
    file.contains("framebind-text/src/")
}

/// Set by the hook of [`open_font_containing_panics`] when a panic is in `framebind-text`.
static OWN_PANIC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Face `index` of `bytes` as `Font::from_bytes` opens it. `Font::from_bytes` catches a panic of
/// its pre-pass and of the load probe and refuses the font, but the fuzzer's own hook aborts the
/// process at the panic, before that unwind, so with it every refused hostile font would end the
/// run. A hook that prints the panic and returns is in place for the open, and it notes whether
/// the panic is in `framebind-text`'s own source. A panic in a dependency (read-fonts, harfrust)
/// stays caught, as production catches it, and is printed to the run's output. A panic in the
/// framework's own code is a bug the catch only contains: the function asserts after the open
/// that there was none, under the fuzzer's hook, so it saves an artifact. The swap of the
/// process's hook is not safe for two threads at once; it relies on libFuzzer calling the entry
/// from one thread.
fn open_font_containing_panics(bytes: &[u8], index: u32) -> Result<Font, crate::font::TextError> {
    use std::sync::atomic::Ordering;
    let fuzzer_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|info| {
        eprintln!("{info}");
        if info.location().is_some_and(|at| in_own_source(at.file())) {
            OWN_PANIC.store(true, Ordering::Relaxed);
        }
    }));
    let font = Font::from_bytes(bytes.to_vec(), index);
    std::panic::set_hook(fuzzer_hook);
    assert!(
        !OWN_PANIC.swap(false, Ordering::Relaxed),
        "a panic in framebind-text's own code, caught by the open"
    );
    font
}

/// The glyph count of `font`, as the model reports it (0 when the font is retired).
fn glyph_count(font: &Font) -> u16 {
    font.call(|model| u16::try_from(model.num_glyphs()).unwrap_or(u16::MAX))
        .unwrap_or(0)
}

/// Opens `bytes` as the framework opens a font (`Font::from_bytes`, which checks the counts
/// before any parser reads the file) and, when `color_format` says COLRv1, `COLR` layers or
/// strikes (the cases in which `rasterise` calls `colr::draw`, with the records it paints
/// there), draws glyphs from glyph `start` on, at the pixel size `px_raw` gives, through the
/// font's model at the regular weight and one kept outline scratch, as `rasterise` does, until
/// [`MAX_GLYPHS`] of them were color glyphs (anything but `ColrGlyph::NotColor`, so a record
/// whose paint does not read counts). A glyph that draws has a canvas of
/// `w * h * 4` bytes, and no side of it is over the canvas limit, and none takes longer than
/// [`MAX_COLOR_GLYPH_TIME`]. The draw runs inside the
/// model's panic boundary as in production, but the fuzzer's own panic hook aborts at a panic
/// before that boundary catches it: a panic in read-fonts or the painter is a finding, even
/// though production would retire the font.
pub fn colr(bytes: &[u8], px_raw: u16, start: u16) {
    let Ok(font) = open_font_containing_panics(bytes, 0) else {
        return;
    };
    let records = match font.color_format() {
        ColorFormat::ColrV1 => colr::Records::Graph,
        ColorFormat::Layers | ColorFormat::Bitmap => colr::Records::Layers,
        ColorFormat::Mono | ColorFormat::UnreadableColr => return,
    };
    let glyphs = glyph_count(&font);
    let px = px_of(px_raw);
    let mut scratch = OutlineScratch::default();
    let mut drawn = 0;
    for step in 0..u32::from(glyphs) {
        if drawn == MAX_GLYPHS {
            break;
        }
        // Not `u16` arithmetic: `start + step` can pass `u16::MAX`.
        let glyph = ((u32::from(start) + step) % u32::from(glyphs)) as u16;
        let what = format!("colour glyph {glyph} at {px} px");
        let Some(result) = draw_in_time(MAX_COLOR_GLYPH_TIME, &what, || {
            font.call_at(weight::REGULAR, |model| {
                colr::draw(model, glyph, px, &mut scratch, records)
            })
        }) else {
            return;
        };
        if !matches!(result, ColrGlyph::NotColor) {
            drawn += 1;
        }
        if let ColrGlyph::Drawn { w, h, rgba, .. } = result {
            assert!(w <= colr::MAX_SIDE && h <= colr::MAX_SIDE);
            assert_eq!(rgba.len(), w as usize * h as usize * 4);
        }
    }
}

/// The PostScript names `font_open` looks for. The first is the fixture font's own, so the scan
/// can match; the others never match (an empty name, and one that Apple's CoreText lists).
const POSTSCRIPT_NAMES: [&str; 3] = ["MPLUS1p-Regular", "", ".PingFangUITextSC-Regular"];

/// The text `font_open` lays out: Latin, a mark, Japanese and an emoji, so a font's `cmap`
/// coverage, its shaping tables and its line metrics are read.
const OPEN_TEXT: &str = "Hg\u{301} \u{65e5}\u{672c} \u{1F600}";

/// Opens face `index` of `bytes` as the framework opens a font, then makes the reads a loaded
/// font gets: the PostScript name lookup (which reads the file without a font model, for every
/// input, a font that opens or not), the colour format, the family-name test, the `cmap` coverage
/// scan (`FontCollection::single`) and a layout of [`OPEN_TEXT`] at three weights, which reads
/// the line metrics and shapes. A panic in any of these is a finding, though production would
/// refuse or retire the font (see [`open_font_containing_panics`] for the open itself).
pub fn font_open(bytes: &[u8], index: u8) {
    for name in POSTSCRIPT_NAMES {
        let found = find_postscript(bytes, name);
        assert!(found.is_none_or(|i| i < MAX_COLLECTION_FACES));
    }
    let Ok(font) = open_font_containing_panics(bytes, u32::from(index)) else {
        return;
    };
    let _ = font.color_format();
    let _ = font.is_apple_color_emoji();
    let mut painter = TextPainter::with_collection(FontCollection::single(font));
    for weight in [weight::MIN, weight::REGULAR, weight::MAX] {
        let style = TextStyle::new(16.0).with_weight(weight);
        let layout = painter.layout(OPEN_TEXT, &style, Some(80.0));
        assert!(layout.width.is_finite() && layout.height.is_finite());
    }
}

/// The text `shape` lays out is at most this many bytes of the input: a layout of a long text
/// at a large size is slow, and the font is what is under test.
const MAX_TEXT_BYTES: usize = 512;

/// The width `shape` wraps at, in px: narrow, so a text wraps into several lines.
const WRAP_WIDTH_PX: f32 = 160.0;

/// Opens `bytes` and shapes `text` (lossy UTF-8) in it at the size `px_raw` gives and `weight`,
/// first straight through the shaper (the clusters of the run never go back, and each is a
/// character boundary of the text), then as the painter lays it out in a collection of the one
/// font and draws it into a scene, which rasterises every glyph shown, and once more through
/// `TextPainter::draw`, which shapes with the direction guessed from the text. A layout has finite
/// sizes, lines whose byte ranges ascend inside the text on character boundaries, glyphs of
/// font 0 with finite positions, and caret stops that never go back. A glyph id past the font's
/// glyph count is not checked: a `GSUB` lookup can name one, and the rasteriser draws it as a
/// missing glyph. A panic is a finding (the fuzzer's own hook aborts at it, before the model's
/// panic boundary would have retired the font).
pub fn shape(bytes: &[u8], text: &[u8], px_raw: u16, weight: u16) {
    let Ok(font) = open_font_containing_panics(bytes, 0) else {
        return;
    };
    let text = String::from_utf8_lossy(&text[..text.len().min(MAX_TEXT_BYTES)]).into_owned();
    let px = px_of(px_raw);
    assert_clusters_ascend(&font, &text, px, weight);
    let mut painter = TextPainter::with_collection(FontCollection::single(font));
    let style = TextStyle::new(px).with_weight(weight);
    let layout = painter.layout(&text, &style, Some(WRAP_WIDTH_PX));
    assert_layout_holds(&layout, &text);
    let mut scene = Scene::default();
    let black = Rgba(0, 0, 0, 255);
    painter.draw_layout(&mut scene, &layout, (4.0, 4.0), black);
    // `draw` shapes at the regular weight with the direction guessed from the text, so a right
    // to left text takes the shaper's other path.
    painter.draw(&mut scene, &text, (4.0, 4.0), px, black);
}

/// What a layout of `text` in a one-font collection promises.
fn assert_layout_holds(layout: &TextLayout, text: &str) {
    assert!(layout.width.is_finite() && layout.height.is_finite());
    let mut end = 0;
    for line in &layout.lines {
        assert!(end <= line.range.start && line.range.start <= line.range.end);
        assert!(text.is_char_boundary(line.range.start) && text.is_char_boundary(line.range.end));
        end = line.range.end;
        for glyph in &line.glyphs {
            assert_eq!(glyph.font, 0);
            assert!(glyph.x.is_finite() && glyph.y.is_finite());
        }
        assert!(line.carets.windows(2).all(|c| c[0].0 <= c[1].0));
    }
}

/// Shapes `text` as one run of `font` at `px` and `weight` and checks its clusters: none goes
/// back, and each starts a character of `text`.
fn assert_clusters_ascend(font: &Font, text: &str, px: f32, weight: u16) {
    let config = ShapeConfig::paragraph(px, weight, true);
    let run = shape_run(&mut Shaper::new(), font, 0, text, config);
    let mut last = 0;
    for glyph in &run.glyphs {
        assert!(glyph.cluster >= last && glyph.cluster <= text.len());
        assert!(text.is_char_boundary(glyph.cluster));
        last = glyph.cluster;
    }
}

/// Draws up to [`MAX_GLYPHS`] glyphs of `bytes`' font from glyph `start` on, through the grey
/// outline path in the sequence the painter follows for a glyph it has not drawn
/// (`rasterise_miss` in `layout/mod.rs`): the synthetic bold's strength at `weight` and `px`,
/// then `rasterise` at the sub-pixel `bucket` as a font with no colour is drawn. A glyph drawn has a bitmap of `w * h`
/// bytes and no side over [`MAX_GREY_ATLAS_PX`]. A `weight` of 600 or more on a face lighter
/// than it by 200 draws emboldened. A panic is a finding, and so is a glyph that takes longer than
/// [`MAX_GREY_GLYPH_TIME`]. The same glyphs are then drawn by a painter whose frames have a budget for
/// new glyphs, which hold to it and end.
pub fn outline(bytes: &[u8], px_raw: u16, weight: u16, bucket: u8, start: u16) {
    let Ok(font) = open_font_containing_panics(bytes, 0) else {
        return;
    };
    let glyphs = glyph_count(&font);
    let (px, weight) = (px_of(px_raw), weight::clamp(weight));
    let mut scratch = RasterScratch::default();
    for step in 0..u32::from(glyphs.min(MAX_GLYPHS)) {
        let glyph = ((u32::from(start) + step) % u32::from(glyphs)) as u16;
        let look = font.call_at(weight, |model| weight::raster(model, weight, px, false));
        let Some(look) = look else {
            return;
        };
        let request = RasterRequest {
            glyph,
            px,
            bucket: bucket % SUBPIXEL_BUCKETS,
            weight,
            format: ColorFormat::Mono,
            max_grey_px: MAX_GREY_ATLAS_PX,
        };
        let what = format!("glyph {glyph} at {px} px and weight {weight}");
        let drawn = draw_in_time(MAX_GREY_GLYPH_TIME, &what, || {
            rasterise(&font, &mut scratch, &request, &look)
        });
        match drawn {
            Some(Raster::Grey(bitmap)) => {
                assert!(bitmap.w <= MAX_GREY_ATLAS_PX && bitmap.h <= MAX_GREY_ATLAS_PX);
                assert_eq!(bitmap.data.len(), bitmap.w as usize * bitmap.h as usize);
            }
            Some(_) => {}
            None => return,
        }
    }
    let line = (0..glyphs.min(MAX_GLYPHS)).map(|step| ShapedGlyph {
        id: ((u32::from(start) + u32::from(step)) % u32::from(glyphs)) as u16,
        font: 0,
        x: f32::from(step) * 10.25,
        y: 0.0,
    });
    TextPainter::new(font).draw_in_frames(&line.collect::<Vec<_>>(), px, weight);
}

/// A strike bitmap's size and pixels as `strike_png` reads its input: a PNG's own header gives
/// the size (bytes 16 to 23, so the strike's header agrees with it; the unit tests hold a header
/// that does not), and an uncompressed bitmap (`bgra`) has its width and height in its first two
/// bytes and 32-bit pixels after them.
fn strike_input(bytes: &[u8], bgra: bool) -> ((u32, u32), &[u8]) {
    if bgra {
        let side = |at: usize| u32::from(bytes.get(at).copied().unwrap_or(1));
        return ((side(0), side(1)), bytes.get(2..).unwrap_or(&[]));
    }
    let side = |at: usize| {
        bytes
            .get(at..at + 4)
            .map_or(1, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    ((side(16), side(20)), bytes)
}

/// Reads `bytes` as the bitmap of a strike of `ppem` pixels per em and draws it at the size
/// `px_raw` gives, through [`strike::at_scale`], the function the strike path calls after it
/// has chosen a bitmap. `mode` bit 0 set skips the CRC-32s, the zlib header's check bits and the
/// Adler-32 of a PNG (production checks them), so mutated inputs reach the inflater, the
/// filters, the colours and the scaling; bit 1 set reads the input as an uncompressed bitmap
/// (`strike_input`), the path of `straight_rgba`. Each limit has its refusal: a side over
/// [`MAX_STRIKE_SIDE_PX`], a bitmap that scales to a side over [`colr::MAX_SIDE`] and one that
/// scales to no pixel are refused without reading a pixel, and a bitmap drawn is `w * h * 4`
/// bytes at its strike's size or at the scaled one.
pub fn strike_png(bytes: &[u8], ppem: u16, px_raw: u16, mode: u8) {
    let bgra = mode & 2 != 0;
    let ((w, h), data) = strike_input(bytes, bgra);
    let scale = px_of(px_raw) / f32::from(ppem);
    let checks = if mode & 1 == 0 {
        Checksums::Verify
    } else {
        Checksums::Skip
    };
    let read = std::cell::Cell::new(false);
    let work = Work::unbounded();
    let glyph = strike::at_scale(
        (w, h),
        scale,
        || {
            read.set(true);
            if bgra {
                strike::bgra_pixels(data, (w, h), &work)
            } else {
                strike::png_pixels(data, (w, h), checks, &work)
            }
        },
        || (0, 0),
        &work,
    );
    assert_strike_outcome(&glyph, (w, h), scale, read.get(), (bgra, data.len()));
}

/// What [`strike::at_scale`] owes for a bitmap of `size` drawn at `scale`: `read` says whether
/// it read the pixels; `bgra` and `len` say whether they were uncompressed and how many bytes
/// they came in.
fn assert_strike_outcome(
    glyph: &StrikeGlyph,
    (w, h): (u32, u32),
    scale: f32,
    read: bool,
    (bgra, len): (bool, usize),
) {
    let scaled = |side: u32| {
        if scale == 1.0 {
            side
        } else {
            (side as f32 * scale) as u32
        }
    };
    let in_bounds = w <= MAX_STRIKE_SIDE_PX && h <= MAX_STRIKE_SIDE_PX;
    match glyph {
        StrikeGlyph::Drawn(bitmap) => {
            assert!(read && w > 0 && h > 0 && in_bounds);
            assert_eq!((bitmap.w, bitmap.h), (scaled(w), scaled(h)));
            assert!(bitmap.w > 0 && bitmap.h > 0);
            assert!(scale == 1.0 || (bitmap.w <= colr::MAX_SIDE && bitmap.h <= colr::MAX_SIDE));
            assert_eq!(bitmap.data.len(), bitmap.w as usize * bitmap.h as usize * 4);
            assert!(!bgra || len == w as usize * h as usize * 4);
        }
        StrikeGlyph::Empty => {
            assert!(!read);
            assert!(w == 0 || h == 0 || scaled(w) == 0 || scaled(h) == 0);
        }
        StrikeGlyph::TooBig => {
            assert!(!read);
            assert!(in_bounds && scaled(w).max(scaled(h)) > colr::MAX_SIDE);
        }
        // A side past the bound is refused unread; within the bounds, only the reader refuses.
        StrikeGlyph::Failed => assert!(read || (w > 0 && h > 0 && !in_bounds)),
        StrikeGlyph::NoBitmap => panic!("a PNG is a bitmap"),
    }
}
