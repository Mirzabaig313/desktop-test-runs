//! Entry points for the fuzz targets in `fuzz/`. Built only with cargo-fuzz's `--cfg fuzzing`.

use std::time::{Duration, Instant};

use framebind_render::color::Rgba;
use framebind_render::scene::Scene;

use crate::colr::{self, ColrGlyph};
use crate::fallback::FontCollection;
use crate::font::{ColorFormat, Font, MAX_COLLECTION_FACES, find_postscript};
use crate::layout::{MAX_GREY_ATLAS_PX, SUBPIXEL_BUCKETS, TextPainter};
use crate::raster::outline::OutlineScratch;
use crate::raster::png::{Checksums, MAX_STRIKE_SIDE_PX};
use crate::raster::strike::{self, StrikeGlyph};
use crate::raster::work::Work;
use crate::raster::{Raster, RasterRequest, RasterScratch, rasterise};
use crate::shape::{ShapeConfig, ShapedGlyph, Shaper, shape_run};
use crate::weight;
use crate::wrap::{TextLayout, TextStyle};

/// Colour glyphs drawn per input. A font can hold thousands, and one input must stay fast.
const MAX_GLYPHS: u16 = 16;

/// The work budget counts operations and never reads a clock. This checks that the count follows
/// the time. A glyph at its budget takes about 1 ms in a release build; the fuzzer's build is
/// instrumented.
const MAX_GREY_GLYPH_TIME: Duration = Duration::from_millis(100);

/// Real emoji need far more time than a grey glyph.
const MAX_COLOR_GLYPH_TIME: Duration = Duration::from_secs(4);

/// Runs `draw` and asserts that it takes at most `most`. A slow run is repeated twice and the
/// fastest counts, since the first may have waited for the machine.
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

/// A pixel size from 0.5 to 1023.5 in halves. `rasterise` draws no colour glyph from 1024 px on.
fn px_of(raw: u16) -> f32 {
    f32::from(raw % 2047 + 1) / 2.0
}

fn in_own_source(file: &str) -> bool {
    file.contains("framebind-text/src/")
}

/// Set by the hook of [`open_font_containing_panics`] when a panic is in this crate's own source.
static OWN_PANIC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Opens a face as `Font::from_bytes` does, under a panic hook that returns.
///
/// `Font::from_bytes` catches panics and refuses the font, but the fuzzer's hook would abort the
/// process before that catch. A panic in a dependency is printed and stays caught. A panic in this
/// crate's own source is a bug, so the function asserts afterwards that there was none.
///
/// Swapping the hook is not safe on two threads. libFuzzer calls the entry from one.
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

fn glyph_count(font: &Font) -> u16 {
    font.call(|model| u16::try_from(model.num_glyphs()).unwrap_or(u16::MAX))
        .unwrap_or(0)
}

/// Draws up to [`MAX_GLYPHS`] colour glyphs of a font, from glyph `start` on, and checks their size
/// and time. Any panic is a finding, though production would catch it and retire the font.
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

/// The first is the fixture font's own name. The others never match.
const POSTSCRIPT_NAMES: [&str; 3] = ["MPLUS1p-Regular", "", ".PingFangUITextSC-Regular"];

/// Latin, a combining mark, Japanese and an emoji.
const OPEN_TEXT: &str = "Hg\u{301} \u{65e5}\u{672c} \u{1F600}";

/// Opens face `index` of `bytes` and makes the reads a loaded font gets: the PostScript name, the
/// colour format, the family name, the `cmap` coverage, the line metrics and shaping at three
/// weights.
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

/// Laying out a long text at a large size is slow, and the font is what is under test.
const MAX_TEXT_BYTES: usize = 512;

/// Narrow, so the text wraps into several lines.
const WRAP_WIDTH_PX: f32 = 160.0;

/// Shapes `text` in the font, lays it out and draws it, and checks the clusters and the layout.
///
/// A glyph id past the font's glyph count is allowed: a `GSUB` lookup can name one, and it is drawn
/// as a missing glyph.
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
    // `draw` guesses the direction from the text, so right-to-left text takes the shaper's other
    // path.
    painter.draw(&mut scene, &text, (4.0, 4.0), px, black);
}

/// Checks that sizes and positions are finite, and that lines and caret stops ascend.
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

/// Checks that no cluster goes back and that each starts a character of `text`.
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

/// Draws up to [`MAX_GLYPHS`] grey glyphs from glyph `start` on, as the painter does on an atlas
/// miss, and checks their size and time. Then draws them in frames with a budget for new glyphs.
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

/// The size and pixels of a strike. A PNG's own header gives the size. An uncompressed bitmap
/// (`bgra`) has its width and height in its first two bytes.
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

/// Reads `bytes` as the bitmap of a strike of `ppem` pixels per em and draws it scaled.
///
/// `mode` bit 0 skips the PNG's checksums, so mutated inputs reach the inflater and the filters.
/// Bit 1 reads the input as an uncompressed bitmap.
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

/// Checks the result of [`strike::at_scale`]. `read` says whether it read the pixels; `len` is how
/// many bytes they came in.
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
        // A side past the bound is refused unread. Within the bounds only the reader refuses.
        StrikeGlyph::Failed => assert!(read || (w > 0 && h > 0 && !in_bounds)),
        StrikeGlyph::NoBitmap => panic!("a PNG is a bitmap"),
    }
}
