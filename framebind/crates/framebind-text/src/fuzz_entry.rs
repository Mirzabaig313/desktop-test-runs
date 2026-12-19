//! Entries for the fuzz targets in `fuzz/`: thin functions that take bytes and call the
//! crate-private decoders of outside input. The module exists only when cargo-fuzz builds with
//! `--cfg fuzzing`, so the public-API list and the stable build never see it.

use crate::colr::{self, ColrGlyph};
use crate::fallback::FontCollection;
use crate::font::{ColorFormat, Font};
use crate::fonts_xml;
use crate::raster::outline::OutlineScratch;
use crate::raster::png::{self, Checksums};
use crate::weight;

/// The most color glyphs one input draws: a font file can hold thousands, and one input must
/// stay fast.
const MAX_GLYPHS: u16 = 16;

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

/// `Font::from_bytes` with a hook that prints a panic and returns. The fuzzer's own hook aborts
/// the process at the panic, before the unwind that `Font::from_bytes` catches around the
/// shaper's face (a panic there refuses the font), so with it a refused font would end the run.
/// A panic that is not caught still reaches the fuzzer, which aborts on it after this prints it.
/// The swap of the process's hook is not safe for two threads at once; it relies on libFuzzer
/// calling the entry from one thread.
fn open_font_containing_panics(bytes: &[u8]) -> Result<Font, crate::font::TextError> {
    let fuzzer_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|info| eprintln!("{info}")));
    let font = Font::from_bytes(bytes.to_vec(), 0);
    std::panic::set_hook(fuzzer_hook);
    font
}

/// Opens `bytes` as the framework opens a font (`Font::from_bytes`, which checks the counts
/// before any parser reads the file) and, when `color_format` says COLRv1, `COLR` layers or
/// strikes (the cases in which `rasterise` calls `colr::draw`, with the records it paints
/// there), draws glyphs from glyph `start` on, at the pixel size `px_raw` gives, through the
/// font's model at the regular weight and one kept outline scratch, as `rasterise` does, until
/// [`MAX_GLYPHS`] of them were color glyphs (anything but `ColrGlyph::NotColor`, so a record
/// whose paint does not read counts). A glyph that draws has a canvas of
/// `w * h * 4` bytes, and no side of it is over the canvas limit. The draw runs inside the
/// model's panic boundary as in production, but the fuzzer's own panic hook aborts at a panic
/// before that boundary catches it: a panic in read-fonts or the painter is a finding, even
/// though production would retire the font.
pub fn colr(bytes: &[u8], px_raw: u16, start: u16) {
    let Ok(font) = open_font_containing_panics(bytes) else {
        return;
    };
    let records = match font.color_format() {
        ColorFormat::ColrV1 => colr::Records::Graph,
        ColorFormat::Layers | ColorFormat::Bitmap => colr::Records::Layers,
        ColorFormat::Mono | ColorFormat::UnreadableColr => return,
    };
    let Some(glyphs) = font.call(|model| u16::try_from(model.num_glyphs()).unwrap_or(u16::MAX))
    else {
        return;
    };
    let px = px_of(px_raw);
    let mut scratch = OutlineScratch::default();
    let mut drawn = 0;
    for step in 0..u32::from(glyphs) {
        if drawn == MAX_GLYPHS {
            break;
        }
        // Not `u16` arithmetic: `start + step` can pass `u16::MAX`.
        let glyph = ((u32::from(start) + step) % u32::from(glyphs)) as u16;
        let Some(result) = font.call_at(weight::REGULAR, |model| {
            colr::draw(model, glyph, px, &mut scratch, records)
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

/// Decodes `bytes` as the PNG of a strike bitmap, with the size its own header gives (bytes 16
/// to 23, so the strike's header agrees with it; the unit tests hold a header that does not),
/// through the decoder the strike path calls. With `checksums` false the CRC-32s, the zlib
/// header's check bits and the Adler-32 are not checked, so mutated inputs reach the inflater,
/// the filters and the colours. A decoded image is `w * h * 4` bytes, no side over the bound.
pub fn png(bytes: &[u8], checksums: bool) {
    let size = |at: usize| {
        bytes
            .get(at..at + 4)
            .map_or(1, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    let (w, h) = (size(16), size(20));
    let checks = if checksums {
        Checksums::Verify
    } else {
        Checksums::Skip
    };
    if let Ok(rgba) = png::decode_with(bytes, w, h, checks) {
        assert!(w <= png::MAX_STRIKE_SIDE_PX && h <= png::MAX_STRIKE_SIDE_PX);
        assert_eq!(rgba.len(), w as usize * h as usize * 4);
    }
}
