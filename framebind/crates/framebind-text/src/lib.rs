//! Text for Framebind: font loading, shaping, line breaking, rasterising and the glyph atlas.
//!
//! # Stability
//!
//! An app uses this crate through `framebind-core`, which re-exports [`TextStyle`], [`EditBuffer`],
//! [`CaretMotion`], [`DEFAULT_MAX_LEN_BYTES`], [`IconData`], [`IconProblem`], [`LockedMemory`] and
//! [`locked_memory`] and states their version promise. Everything else is for Framebind's own
//! crates and may change in any release.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![cfg_attr(
    target_os = "android",
    allow(
        clippy::missing_const_for_thread_local,
        reason = "false positive on Android; the host's clippy still checks it"
    )
)]

/// The glyph atlas: rasterised glyphs and icons packed into a texture.
pub mod atlas;
mod colr;
pub mod edit;
pub mod fallback;
/// Loading fonts from bytes or files.
pub mod font;
#[cfg(fuzzing)]
#[doc(hidden)]
pub mod fuzz_entry;
pub mod hash;
mod icon;
/// The [`TextPainter`]: shapes and lays out text, and pushes its glyphs into a scene.
pub mod layout;
mod raster;
mod secret_memory;
/// Shaping text into positioned glyphs.
pub mod shape;
// Public for `framebind-core` and `framebind-android` only.
#[doc(hidden)]
pub mod unwind;
pub mod weight;
pub mod wrap;

pub use atlas::{AtlasUpload, GlyphAtlas};
pub use edit::{CaretMotion, DEFAULT_MAX_LEN_BYTES, EditBuffer};
pub use fallback::{ChainFont, FaceName, FontCollection};
pub use font::{Font, FontData, MAX_COLLECTION_FACES, TextError};
pub use icon::{IconData, IconProblem};
pub use layout::{FirstDraws, TextPainter, TextTurn};
pub use secret_memory::{LockedMemory, PageLock, install_page_lock, locked_memory};
pub use shape::{ShapedGlyph, shape};
pub use wrap::{CaretBox, TextLayout, TextLine, TextStyle};

#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::{Arc, Mutex};

    use crate::fallback::{ChainFont, FaceName, FontCollection};
    use crate::font::{Font, FontData};

    /// Latin, Japanese and some symbols.
    const BYTES: &[u8] = include_bytes!("../tests/fixtures/MPLUS1p-Regular.ttf");
    /// A subset of the same font with Basic Latin, Latin-1 and general punctuation only, made with
    /// `hb-subset --unicodes="20-7E,A0-FF,2010-2027,2030-205E"`.
    const LATIN: &[u8] = include_bytes!("../tests/fixtures/MPLUS1p-Latin.ttf");
    pub const PRIMARY_FILE: &str = "Roboto-Regular.ttf";
    pub const CJK_FILE: &str = "NotoSansCJK-Regular.ttc";
    pub const EMOJI_FILE: &str = "NotoColorEmoji.ttf";
    pub const ARABIC_FILE: &str = "NotoNaskhArabicUI-Regular.ttf";
    pub const ETHIOPIC_FILE: &str = "NotoSansEthiopic-VF.ttf";
    pub const HEBREW_FILE: &str = "NotoSansHebrew-Regular.ttf";
    pub const THAI_FILE: &str = "NotoSansThaiUI-Regular.ttf";
    pub const SYMBOLS_FILE: &str = "NotoSansSymbols-Regular-Subsetted2.ttf";

    pub fn full_bytes() -> Vec<u8> {
        BYTES.to_vec()
    }

    pub fn font() -> Font {
        Font::from_bytes(BYTES.to_vec(), 0).expect("fixture font parses")
    }

    pub fn latin_font() -> Font {
        Font::from_bytes(latin_bytes(), 0).expect("fixture font parses")
    }

    pub fn latin_bytes() -> Vec<u8> {
        LATIN.to_vec()
    }

    /// Face `index` of `file` with these language tags.
    pub fn chain_font(file: &str, index: u32, langs: &[&str]) -> ChainFont {
        let langs = langs.iter().map(|&l| l.to_owned()).collect();
        ChainFont::new(file.to_owned(), FaceName::Index(index), langs)
    }

    /// A shortened phone font chain, with the files `load` has. `the_fixture_gives_the_chain` in
    /// framebind-android holds the same list.
    pub fn fixture_fonts(
        prefer_lang: Option<&str>,
        load: impl FnMut(&str) -> Option<Vec<u8>> + Send + 'static,
    ) -> FontCollection {
        let fallbacks = vec![
            chain_font(ARABIC_FILE, 0, &["und-Arab"]),
            chain_font(ETHIOPIC_FILE, 0, &["und-Ethi"]),
            chain_font(HEBREW_FILE, 0, &["und-Hebr"]),
            chain_font(THAI_FILE, 0, &["und-Thai"]),
            chain_font(CJK_FILE, 2, &["zh-Hans"]),
            chain_font(CJK_FILE, 3, &["zh-Hant", "zh-Bopo"]),
            chain_font(CJK_FILE, 0, &["ja"]),
            chain_font(CJK_FILE, 1, &["ko"]),
            chain_font(EMOJI_FILE, 0, &["und-Zsye"]),
            chain_font(SYMBOLS_FILE, 0, &["und-Zsym"]),
        ];
        let primary = chain_font(PRIMARY_FILE, 0, &[]);
        FontCollection::from_chain(primary, fallbacks, prefer_lang, load)
            .expect("fixture collection")
    }

    /// The chain of `p.ttf` and these (file, language tags) fallbacks.
    pub fn chain_of<D: Into<FontData>>(
        fallbacks: &[(&str, &[&str])],
        load: impl FnMut(&str) -> Option<D> + Send + 'static,
    ) -> FontCollection {
        let fallbacks = fallbacks
            .iter()
            .map(|(file, langs)| chain_font(file, 0, langs))
            .collect();
        FontCollection::from_chain(chain_font("p.ttf", 0, &[]), fallbacks, None, load)
            .expect("a chain")
    }

    /// The fixture chain with the Latin font as Roboto and as the emoji font (it has ©, so "©" plus
    /// VS16 is an emoji it covers), and the full font as Noto Sans CJK. The log lists every file
    /// the loader was asked for.
    pub fn fixture_collection(
        prefer_lang: Option<&str>,
    ) -> (FontCollection, Arc<Mutex<Vec<String>>>) {
        let (reads, load) = fixture_loader();
        (fixture_fonts(prefer_lang, load), reads)
    }

    pub type Reads = Arc<Mutex<Vec<String>>>;

    /// The loader of [`fixture_collection`] and its log.
    pub fn fixture_loader() -> (Reads, impl FnMut(&str) -> Option<Vec<u8>> + Send + 'static) {
        let reads = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&reads);
        let load = move |file: &str| {
            log.lock().expect("log").push(file.to_owned());
            match file {
                PRIMARY_FILE => Some(LATIN.to_vec()),
                CJK_FILE => Some(BYTES.to_vec()),
                EMOJI_FILE => Some(LATIN.to_vec()),
                _ => None,
            }
        };
        (reads, load)
    }

    /// `base` with one Unicode format 12 subtable of these (first, last, first glyph) groups as its
    /// `cmap`.
    pub fn with_cmap12(base: &[u8], groups: &[(u32, u32, u32)]) -> Vec<u8> {
        with_cmap(base, 12, groups.len() as u32, groups)
    }

    /// `base` with one Unicode subtable of `format` (12 or 13) as its `cmap`. `count` is the group
    /// count the subtable claims.
    pub fn with_cmap(base: &[u8], format: u16, count: u32, groups: &[(u32, u32, u32)]) -> Vec<u8> {
        let mut cmap = Vec::new();
        for half in [0u16, 1, 3, 10] {
            cmap.extend(half.to_be_bytes());
        }
        cmap.extend(12u32.to_be_bytes());
        let len = 16 + 12 * groups.len() as u32;
        cmap.extend(format.to_be_bytes());
        cmap.extend(0u16.to_be_bytes());
        for word in [len, 0, count] {
            cmap.extend(word.to_be_bytes());
        }
        for &(first, last, glyph) in groups {
            for word in [first, last, glyph] {
                cmap.extend(word.to_be_bytes());
            }
        }
        with_cmap_table(base, &cmap)
    }

    /// `base` with a `cmap` of `records` Unicode (3, 1) encoding records that all name the subtable
    /// `sub`.
    pub fn with_cmap_records(base: &[u8], records: u16, sub: &[u8]) -> Vec<u8> {
        let mut cmap = Vec::new();
        cmap.extend(0u16.to_be_bytes());
        cmap.extend(records.to_be_bytes());
        let offset = 4 + 8 * u32::from(records);
        for _ in 0..records {
            for half in [3u16, 1] {
                cmap.extend(half.to_be_bytes());
            }
            cmap.extend(offset.to_be_bytes());
        }
        cmap.extend(sub);
        with_cmap_table(base, &cmap)
    }

    /// A format 12 subtable of these (first, last, first glyph) groups.
    pub fn cmap_format12(groups: &[(u32, u32, u32)]) -> Vec<u8> {
        let mut sub = Vec::new();
        sub.extend(12u16.to_be_bytes());
        sub.extend(0u16.to_be_bytes());
        let len = 16 + 12 * groups.len() as u32;
        for word in [len, 0, groups.len() as u32] {
            sub.extend(word.to_be_bytes());
        }
        for &(first, last, glyph) in groups {
            for word in [first, last, glyph] {
                sub.extend(word.to_be_bytes());
            }
        }
        sub
    }

    /// A format 4 subtable of these (start, end, delta) segments, in the order given.
    pub fn cmap_format4(segments: &[(u16, u16, i16)]) -> Vec<u8> {
        let count = segments.len() as u16;
        let mut sub = Vec::new();
        let len = 16 + 8 * u32::from(count);
        // The length field is 16-bit. No reader here relies on it.
        for half in [4, len.min(0xFFFF) as u16, 0, count * 2, 0, 0, 0] {
            sub.extend(half.to_be_bytes());
        }
        for s in segments {
            sub.extend(s.1.to_be_bytes());
        }
        sub.extend(0u16.to_be_bytes());
        for s in segments {
            sub.extend(s.0.to_be_bytes());
        }
        for s in segments {
            sub.extend(s.2.to_be_bytes());
        }
        for _ in segments {
            sub.extend(0u16.to_be_bytes());
        }
        sub
    }

    pub fn with_cmap_table(base: &[u8], cmap: &[u8]) -> Vec<u8> {
        let mut font = base.to_vec();
        while !font.len().is_multiple_of(4) {
            font.push(0);
        }
        let offset = font.len() as u32;
        font.extend(cmap);
        let tables = usize::from(u16::from_be_bytes([font[4], font[5]]));
        for t in 0..tables {
            let rec = 12 + 16 * t;
            if &font[rec..rec + 4] == b"cmap" {
                font[rec + 8..rec + 12].copy_from_slice(&offset.to_be_bytes());
                font[rec + 12..rec + 16].copy_from_slice(&(cmap.len() as u32).to_be_bytes());
            }
        }
        font
    }

    /// `base` with one more table. The directory stays sorted by tag, as readers expect. Checksums
    /// are not updated.
    pub fn with_table(base: &[u8], tag: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let be16 = |at: usize| usize::from(u16::from_be_bytes([base[at], base[at + 1]]));
        let be32 = |at: usize| {
            u32::from_be_bytes([base[at], base[at + 1], base[at + 2], base[at + 3]]) as usize
        };
        let count = be16(4);
        let mut tables: Vec<([u8; 4], &[u8])> = (0..count)
            .map(|t| {
                let rec = 12 + 16 * t;
                let mut tag = [0; 4];
                tag.copy_from_slice(&base[rec..rec + 4]);
                let (offset, len) = (be32(rec + 8), be32(rec + 12));
                (tag, &base[offset..offset + len])
            })
            .collect();
        tables.push((*tag, data));
        tables.sort_by_key(|t| t.0);
        let mut out = base[..4].to_vec();
        out.extend((tables.len() as u16).to_be_bytes());
        // searchRange, entrySelector, rangeShift: unused by the readers.
        out.extend([0u8; 6]);
        let mut offset = 12 + 16 * tables.len();
        let mut body = Vec::new();
        for (tag, bytes) in &tables {
            out.extend(tag);
            out.extend(0u32.to_be_bytes());
            out.extend((offset as u32).to_be_bytes());
            out.extend((bytes.len() as u32).to_be_bytes());
            body.extend(*bytes);
            while !body.len().is_multiple_of(4) {
                body.push(0);
            }
            offset = 12 + 16 * tables.len() + body.len();
        }
        out.extend(body);
        out
    }

    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    /// An uncompressed RGBA8 PNG of straight `rgba` pixels.
    pub fn png_rgba(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
        assert_eq!(rgba.len(), (w * h * 4) as usize);
        let mut raw = Vec::new();
        for row in rgba.chunks(w as usize * 4) {
            raw.push(0);
            raw.extend(row);
        }
        let mut zlib = vec![0x78, 0x01];
        let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
        for (i, block) in blocks.iter().enumerate() {
            zlib.push(u8::from(i + 1 == blocks.len()));
            let len = block.len() as u16;
            zlib.extend(len.to_le_bytes());
            zlib.extend((!len).to_le_bytes());
            zlib.extend(*block);
        }
        let (mut a, mut b) = (1u32, 0u32);
        for &byte in &raw {
            a = (a + u32::from(byte)) % 65_521;
            b = (b + a) % 65_521;
        }
        zlib.extend(((b << 16) | a).to_be_bytes());
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        let mut chunk = |kind: &[u8; 4], data: &[u8]| {
            png.extend((data.len() as u32).to_be_bytes());
            let mut typed = kind.to_vec();
            typed.extend(data);
            png.extend(&typed);
            png.extend(crc32(&typed).to_be_bytes());
        };
        let mut ihdr = Vec::new();
        ihdr.extend(w.to_be_bytes());
        ihdr.extend(h.to_be_bytes());
        // 8 bits per channel, RGBA, deflate, no filter, not interlaced.
        ihdr.extend([8, 6, 0, 0, 0]);
        chunk(b"IHDR", &ihdr);
        chunk(b"IDAT", &zlib);
        chunk(b"IEND", &[]);
        png
    }

    pub fn sbix_table(num_glyphs: u16, ppem: u16, glyphs: &[u16], png: &[u8]) -> Vec<u8> {
        let mut t = Vec::new();
        // Version 1, flags 1, one strike at offset 12.
        t.extend(1u16.to_be_bytes());
        t.extend(1u16.to_be_bytes());
        t.extend(1u32.to_be_bytes());
        t.extend(12u32.to_be_bytes());
        let mut strike = Vec::new();
        strike.extend(ppem.to_be_bytes());
        strike.extend(72u16.to_be_bytes());
        let header = 4 + 4 * (usize::from(num_glyphs) + 1);
        let mut data = Vec::new();
        let mut offsets = Vec::new();
        for g in 0..num_glyphs {
            offsets.push((header + data.len()) as u32);
            if glyphs.contains(&g) {
                // originOffsetX, originOffsetY, graphicType, PNG bytes.
                data.extend(0i16.to_be_bytes());
                data.extend(0i16.to_be_bytes());
                data.extend(b"png ");
                data.extend(png);
            }
        }
        offsets.push((header + data.len()) as u32);
        for o in offsets {
            strike.extend(o.to_be_bytes());
        }
        strike.extend(data);
        t.extend(strike);
        t
    }

    /// A version 1 `COLR` table with no base glyphs and no paint data.
    pub fn colr_v1_table() -> Vec<u8> {
        let mut t = Vec::new();
        // version, numBaseGlyphRecords, baseGlyphRecordsOffset, layerRecordsOffset,
        // numLayerRecords.
        t.extend(1u16.to_be_bytes());
        t.extend(0u16.to_be_bytes());
        t.extend(0u32.to_be_bytes());
        t.extend(0u32.to_be_bytes());
        t.extend(0u16.to_be_bytes());
        // baseGlyphListOffset, layerListOffset, clipListOffset, varIndexMapOffset,
        // itemVariationStoreOffset: all absent.
        t.extend([0u8; 20]);
        t
    }

    /// [`colr_v1_table`] with a BaseGlyphList of these (glyph, paint offset) records. Offsets are
    /// relative to the list.
    pub fn colr_v1_list_table(records: &[(u16, u32)]) -> Vec<u8> {
        let mut t = colr_v1_table();
        let list = t.len() as u32;
        t[14..18].copy_from_slice(&list.to_be_bytes());
        t.extend((records.len() as u32).to_be_bytes());
        for (glyph, paint) in records {
            t.extend(glyph.to_be_bytes());
            t.extend(paint.to_be_bytes());
        }
        t
    }

    /// The emoji the synthetic fonts cover: 😀, 👍, 🎉, the family sequence's people, a flag's
    /// regional indicators and a skin-tone modifier.
    pub const EMOJI: [char; 9] = [
        '\u{1F600}',
        '\u{1F44D}',
        '\u{1F389}',
        '\u{1F468}',
        '\u{1F469}',
        '\u{1F467}',
        '\u{1F1E9}',
        '\u{1F1EA}',
        '\u{1F3FB}',
    ];

    /// The pixel size of the synthetic colour strike. Drawing at it needs no scaling.
    pub const EMOJI_PPEM: u16 = 32;

    pub fn emoji_pixels() -> Vec<u8> {
        (0..48)
            .flat_map(|i| {
                if i % 2 == 0 {
                    [255, 0, 0, 255]
                } else {
                    [0, 0, 255, 128]
                }
            })
            .collect()
    }

    /// The glyph `font`'s `cmap` gives for `c`.
    pub fn glyph_of(font: &Font, c: char) -> Option<u16> {
        font.call(|model| {
            let glyph = model.charmap().map_unicode(c)?;
            u16::try_from(glyph.to_u32()).ok()
        })
        .flatten()
    }

    /// The glyph id of `c` in the Latin fixture.
    pub fn latin_glyph(c: char) -> u16 {
        glyph_of(&latin_font(), c).expect("in the fixture")
    }

    /// A request at 32 px in the first sub-pixel bucket, for a grey bitmap of up to 1,024 px.
    pub fn request_at_32px(
        glyph: u16,
        weight: u16,
        format: crate::font::ColorFormat,
    ) -> crate::raster::RasterRequest {
        crate::raster::RasterRequest {
            glyph,
            px: 32.0,
            bucket: 0,
            weight,
            format,
            max_grey_px: 1024,
        }
    }

    pub fn emoji_base(overrides: &[(char, char)]) -> (Vec<u8>, u16) {
        let num_glyphs = latin_num_glyphs();
        let mut groups = vec![(0x20, 0x20, u32::from(latin_glyph(' ')))];
        let mut emoji: Vec<(u32, u32)> = EMOJI
            .iter()
            .map(|&c| {
                let to = overrides.iter().find(|o| o.0 == c).map_or('O', |o| o.1);
                (u32::from(c), u32::from(latin_glyph(to)))
            })
            .collect();
        emoji.sort_unstable();
        groups.extend(emoji.iter().map(|&(c, g)| (c, c, g)));
        (with_cmap12(&latin_bytes(), &groups), num_glyphs)
    }

    /// [`emoji_base`] with an `sbix` strike at `ppem` that gives "O" a `w` x `h` bitmap of straight
    /// RGBA `pixels`.
    pub fn sbix_font_bytes(ppem: u16, w: u32, h: u32, pixels: &[u8]) -> Vec<u8> {
        let (base, num_glyphs) = emoji_base(&[]);
        let png = png_rgba(w, h, pixels);
        let o = latin_glyph('O');
        with_table(&base, b"sbix", &sbix_table(num_glyphs, ppem, &[o], &png))
    }

    /// An emoji font made from the Latin fixture: [`EMOJI`] map to "O". With `color`, "O" has a
    /// bitmap ([`emoji_pixels`] at [`EMOJI_PPEM`]). Without it the font has an empty version 1
    /// `COLR` table, so only the outline of "O" can be drawn.
    pub fn emoji_font_bytes(color: bool) -> Vec<u8> {
        if color {
            sbix_font_bytes(EMOJI_PPEM, 8, 6, &emoji_pixels())
        } else {
            with_table(&emoji_base(&[]).0, b"COLR", &colr_v1_table())
        }
    }

    /// `CBLC` and `CBDT` tables with one strike at `ppem` that gives `glyph` the PNG: image format
    /// 18 (big metrics) with `big`, else 17 (small metrics).
    pub fn cbdt_tables(
        ppem: u8,
        glyph: u16,
        png: &[u8],
        (bx, by, adv): (i8, i8, u8),
        big: bool,
    ) -> (Vec<u8>, Vec<u8>) {
        let (w, h) = (png[19], png[23]);
        let mut cbdt = Vec::new();
        cbdt.extend(3u16.to_be_bytes());
        cbdt.extend(0u16.to_be_bytes());
        let data_start = cbdt.len() as u32;
        // height, width, horiBearingX, horiBearingY, horiAdvance (then vertical, if big).
        cbdt.extend([h, w, bx as u8, by as u8, adv]);
        if big {
            cbdt.extend([0, 0, h]);
        }
        cbdt.extend((png.len() as u32).to_be_bytes());
        cbdt.extend(png);
        let glyph_len = cbdt.len() as u32 - data_start;

        let mut cblc = Vec::new();
        cblc.extend(3u16.to_be_bytes());
        cblc.extend(0u16.to_be_bytes());
        cblc.extend(1u32.to_be_bytes());
        // BitmapSize: indexSubTableArrayOffset (right after this record), indexTablesSize,
        // numberOfIndexSubTables, colorRef, line metrics, glyph range, ppem, bit depth 32, flags 1
        // (horizontal metrics).
        let array_offset = 8 + 48u32;
        cblc.extend(array_offset.to_be_bytes());
        cblc.extend(24u32.to_be_bytes());
        cblc.extend(1u32.to_be_bytes());
        cblc.extend(0u32.to_be_bytes());
        cblc.extend([0u8; 24]);
        cblc.extend(glyph.to_be_bytes());
        cblc.extend(glyph.to_be_bytes());
        cblc.extend([ppem, ppem, 32, 1]);
        cblc.extend(glyph.to_be_bytes());
        cblc.extend(glyph.to_be_bytes());
        cblc.extend(8u32.to_be_bytes());
        // IndexSubTable format 1: indexFormat, imageFormat, imageDataOffset, sbitOffsets.
        cblc.extend(1u16.to_be_bytes());
        cblc.extend(if big { 18u16 } else { 17u16 }.to_be_bytes());
        cblc.extend(data_start.to_be_bytes());
        cblc.extend(0u32.to_be_bytes());
        cblc.extend(glyph_len.to_be_bytes());
        (cblc, cbdt)
    }

    /// [`emoji_base`] whose "O" has [`emoji_pixels`] in a CBDT strike with bearings `(bx, by)`, the
    /// format of Android's Noto Color Emoji.
    pub fn cbdt_font_bytes(big: bool, bx: i8, by: i8) -> Vec<u8> {
        let (base, _) = emoji_base(&[]);
        let png = png_rgba(8, 6, &emoji_pixels());
        let (cblc, cbdt) = cbdt_tables(EMOJI_PPEM as u8, latin_glyph('O'), &png, (bx, by, 10), big);
        with_table(&with_table(&base, b"CBDT", &cbdt), b"CBLC", &cblc)
    }

    /// A `COLR` table of `version` with version 0 records: base glyphs and their layers (glyph,
    /// palette index). Palette index 0xFFFF is the text colour.
    pub fn colr_table(version: u16, bases: &[(u16, &[(u16, u16)])]) -> Vec<u8> {
        let header = if version == 0 { 14 } else { 34 };
        let base_offset = header as u32;
        let layer_offset = base_offset + 6 * bases.len() as u32;
        let layers: Vec<(u16, u16)> = bases.iter().flat_map(|b| b.1.iter().copied()).collect();
        let mut t = Vec::new();
        t.extend(version.to_be_bytes());
        t.extend((bases.len() as u16).to_be_bytes());
        t.extend(base_offset.to_be_bytes());
        t.extend(layer_offset.to_be_bytes());
        t.extend((layers.len() as u16).to_be_bytes());
        if version > 0 {
            t.extend([0u8; 20]);
        }
        let mut sorted: Vec<&(u16, &[(u16, u16)])> = bases.iter().collect();
        sorted.sort_by_key(|b| b.0);
        let mut first = 0u16;
        for (glyph, ls) in &sorted {
            t.extend(glyph.to_be_bytes());
            t.extend(first.to_be_bytes());
            t.extend((ls.len() as u16).to_be_bytes());
            first += ls.len() as u16;
        }
        // Layers in the same order as their base records.
        for (_, ls) in sorted {
            for (g, p) in ls.iter() {
                t.extend(g.to_be_bytes());
                t.extend(p.to_be_bytes());
            }
        }
        t
    }

    pub fn cpal_table(colors: &[[u8; 4]]) -> Vec<u8> {
        let mut t = Vec::new();
        let n = colors.len() as u16;
        // version, numPaletteEntries, numPalettes, numColorRecords, colorRecordsArrayOffset,
        // colorRecordIndices[1].
        for v in [0u16, n, 1, n] {
            t.extend(v.to_be_bytes());
        }
        t.extend(14u32.to_be_bytes());
        t.extend(0u16.to_be_bytes());
        for [r, g, b, a] in colors {
            t.extend([*b, *g, *r, *a]);
        }
        t
    }

    /// A layered emoji font: 😀 is the "O" outline in the text colour and 👍 the "I" outline in
    /// opaque red.
    pub fn colr_font_bytes(version: u16) -> Vec<u8> {
        let (base, _) = emoji_base(&[('\u{1F44D}', 'I')]);
        let (o, i) = (latin_glyph('O'), latin_glyph('I'));
        let colr = colr_table(version, &[(o, &[(o, 0xFFFF)]), (i, &[(i, 0)])]);
        let with_colr = with_table(&base, b"COLR", &colr);
        with_table(&with_colr, b"CPAL", &cpal_table(&[[255, 0, 0, 255]]))
    }

    /// A collection with the Latin fixture as its primary font and `files` as its emoji families:
    /// `color.ttf`, `colrv1.ttf` (cannot be painted) and [`NOTO_COLRV1`].
    pub fn emoji_collection(files: &[&str]) -> FontCollection {
        let emoji: &[&str] = &["und-Zsye"];
        let fallbacks: Vec<(&str, &[&str])> = files.iter().map(|&file| (file, emoji)).collect();
        chain_of(&fallbacks, |file| match file {
            "p.ttf" => Some(latin_bytes()),
            "color.ttf" => Some(emoji_font_bytes(true)),
            "colrv1.ttf" => Some(emoji_font_bytes(false)),
            NOTO_COLRV1 => Some(noto_colrv1_bytes()),
            _ => None,
        })
    }

    pub const NOTO_COLRV1: &str = "noto-colrv1.ttf";

    /// A subset of Noto Color Emoji's COLRv1 build (OFL); see `tests/fixtures/README.md`.
    const NOTO_COLRV1_BYTES: &[u8] =
        include_bytes!("../tests/fixtures/NotoColorEmoji-COLRv1-subset.ttf");

    pub fn noto_colrv1_bytes() -> Vec<u8> {
        NOTO_COLRV1_BYTES.to_vec()
    }

    /// The emoji of the Noto subset. Each shapes to one glyph.
    pub const NOTO_EMOJI: [&str; 10] = [
        "\u{1F600}",
        "\u{1F44D}",
        "\u{1F44D}\u{1F3FD}",
        "\u{2764}\u{FE0F}",
        "\u{1F389}",
        "\u{1F680}",
        "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
        "1\u{FE0F}\u{20E3}",
        "\u{1F308}",
        "\u{1F525}",
    ];

    /// A single-face `font` with its `COLR` table changed in place by `patch`.
    pub fn with_colr_patched(font: &[u8], patch: impl FnOnce(&mut [u8])) -> Vec<u8> {
        let mut out = font.to_vec();
        let be32 = |b: &[u8], at: usize| {
            u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize
        };
        let tables = usize::from(u16::from_be_bytes([font[4], font[5]]));
        let rec = (0..tables)
            .map(|t| 12 + 16 * t)
            .find(|&rec| &font[rec..rec + 4] == b"COLR")
            .expect("a COLR table");
        let (offset, len) = (be32(font, rec + 8), be32(font, rec + 12));
        patch(&mut out[offset..offset + len]);
        out
    }

    /// A font with a version 1 `COLR` table and a one-colour palette. `records` are (glyph, offset
    /// into `paints`), `layers` are offsets into `paints`, `v0` are (glyph, first layer, layer
    /// count) and `v0_layers` are (glyph, palette index). All keep the order given.
    pub fn colr_font_with(
        records: &[(u16, u32)],
        paints: &[u8],
        layers: &[u32],
        v0: &[(u16, u16, u16)],
        v0_layers: &[(u16, u16)],
    ) -> Vec<u8> {
        colr_font_over(&latin_bytes(), records, paints, layers, v0, v0_layers)
    }

    /// [`colr_font_with`] over `base`, a font with the Latin fixture's glyphs.
    pub fn colr_font_over(
        base: &[u8],
        records: &[(u16, u32)],
        paints: &[u8],
        layers: &[u32],
        v0: &[(u16, u16, u16)],
        v0_layers: &[(u16, u16)],
    ) -> Vec<u8> {
        let v0_at = 34u32;
        let v0_layers_at = v0_at + 6 * v0.len() as u32;
        let base_list = v0_layers_at + 4 * v0_layers.len() as u32;
        let layer_list = base_list + 4 + 6 * records.len() as u32;
        let paints_at = layer_list + 4 + 4 * layers.len() as u32;
        let mut t = Vec::new();
        t.extend(1u16.to_be_bytes());
        t.extend((v0.len() as u16).to_be_bytes());
        t.extend(v0_at.to_be_bytes());
        t.extend(v0_layers_at.to_be_bytes());
        t.extend((v0_layers.len() as u16).to_be_bytes());
        t.extend(base_list.to_be_bytes());
        t.extend(if layers.is_empty() { 0 } else { layer_list }.to_be_bytes());
        t.extend([0u8; 12]);
        for &(g, first, n) in v0 {
            for v in [g, first, n] {
                t.extend(v.to_be_bytes());
            }
        }
        for &(g, p) in v0_layers {
            t.extend(g.to_be_bytes());
            t.extend(p.to_be_bytes());
        }
        t.extend((records.len() as u32).to_be_bytes());
        for &(g, at) in records {
            t.extend(g.to_be_bytes());
            t.extend((paints_at - base_list + at).to_be_bytes());
        }
        t.extend((layers.len() as u32).to_be_bytes());
        for l in layers {
            t.extend((paints_at - layer_list + l).to_be_bytes());
        }
        t.extend(paints);
        let colr = with_table(base, b"COLR", &t);
        with_table(&colr, b"CPAL", &cpal_table(&[[255, 0, 0, 255]]))
    }

    /// A font with `COLR` versions 0 and 1. 😀 is "O" (a version 1 paint, red at half alpha, and a
    /// version 0 layer in the text colour), 👍 is "I" (a red version 0 layer) and 🎉 is "H" (a
    /// version 0 layer in the text colour).
    pub fn both_versions_font_bytes() -> Vec<u8> {
        let (base, _) = emoji_base(&[('\u{1F44D}', 'I'), ('\u{1F389}', 'H')]);
        let (o, i, h) = (latin_glyph('O'), latin_glyph('I'), latin_glyph('H'));
        // Version 0 base records are sorted by glyph.
        let mut v0 = [(o, 0xFFFF), (i, 0), (h, 0xFFFF)];
        v0.sort_unstable();
        let records: Vec<(u16, u16, u16)> =
            v0.iter().zip(0..).map(|(&(g, _), n)| (g, n, 1)).collect();
        colr_font_over(
            &base,
            &[(o, 0)],
            &glyph_over(&[2, 0, 0, 0x20, 0]),
            &[],
            &records,
            &v0,
        )
    }

    /// A `CBDT` font with a version 1 `COLR` table. The strike holds "O", "H" has a paint graph (a
    /// red fill of "O") and "I" has neither.
    pub fn strike_font_with_graph_bytes() -> Vec<u8> {
        let h = latin_glyph('H');
        let mut colr = colr_v1_list_table(&[(h, 10)]);
        colr.extend(glyph_over(&SOLID));
        let with_colr = with_table(&cbdt_font_bytes(false, 2, 5), b"COLR", &colr);
        with_table(&with_colr, b"CPAL", &cpal_table(&[[255, 0, 0, 255]]))
    }

    /// A PaintGlyph of "O" over the paint `child`.
    pub fn glyph_over(child: &[u8]) -> Vec<u8> {
        let mut p = vec![10, 0, 0, 6];
        p.extend(latin_glyph('O').to_be_bytes());
        p.extend(child);
        p
    }

    /// Font units [`variable_latin_bytes`] widens every advance by at weight 900.
    pub const ADVANCE_AT_900: i16 = 100;
    /// Font units [`variable_latin_bytes`] moves every point of "M" right by at 900.
    pub const M_SHIFT_AT_900: i8 = 120;

    /// An `fvar` table with one `wght` axis.
    pub fn fvar_table(min: i32, default: i32, max: i32) -> Vec<u8> {
        let mut t = Vec::new();
        // Version 1.0, axes at 16, reserved 2, one axis of 20 bytes, no instances (8 bytes).
        for v in [1u16, 0, 16, 2, 1, 20, 0, 8] {
            t.extend(v.to_be_bytes());
        }
        t.extend(b"wght");
        for v in [min, default, max] {
            t.extend((v << 16).to_be_bytes());
        }
        // Flags, name id.
        t.extend(0u16.to_be_bytes());
        t.extend(256u16.to_be_bytes());
        t
    }

    pub fn latin_num_glyphs() -> u16 {
        latin_font()
            .call(|model| u16::try_from(model.num_glyphs()).ok())
            .flatten()
            .expect("the fixture's glyph count")
    }

    /// An ItemVariationStore with one region on `axes` axes and one ItemVariationData of `items`
    /// rows, each the bytes `row`. A `row` of the wrong length makes a broken store.
    pub fn item_variation_store(
        axes: u16,
        (start, peak, end): (i16, i16, i16),
        items: u16,
        word_delta_count: u16,
        region_indexes: &[u16],
        row: &[u8],
    ) -> Vec<u8> {
        let mut t = Vec::new();
        let regions_at = 12u32;
        let data_at = regions_at + 4 + 6 * u32::from(axes);
        // Format 1, the region list, one data subtable.
        t.extend(1u16.to_be_bytes());
        t.extend(regions_at.to_be_bytes());
        t.extend(1u16.to_be_bytes());
        t.extend(data_at.to_be_bytes());
        t.extend(axes.to_be_bytes());
        t.extend(1u16.to_be_bytes());
        for _ in 0..axes {
            for v in [start, peak, end] {
                t.extend(v.to_be_bytes());
            }
        }
        for v in [items, word_delta_count, region_indexes.len() as u16] {
            t.extend(v.to_be_bytes());
        }
        for i in region_indexes {
            t.extend(i.to_be_bytes());
        }
        for _ in 0..items {
            t.extend(row);
        }
        t
    }

    pub fn hvar_table(store: &[u8]) -> Vec<u8> {
        let mut t = Vec::new();
        t.extend(0x0001_0000u32.to_be_bytes());
        t.extend(20u32.to_be_bytes());
        t.extend([0u8; 12]);
        t.extend(store);
        t
    }

    /// The Latin fixture with a `wght` axis and an `HVAR` that changes nothing.
    pub fn with_wght_axis(min: i32, default: i32, max: i32) -> Vec<u8> {
        let n = latin_num_glyphs();
        let store = item_variation_store(1, (0, 0x4000, 0x4000), n, 0, &[0], &[0]);
        let font = with_table(&latin_bytes(), b"fvar", &fvar_table(min, default, max));
        with_table(&font, b"HVAR", &hvar_table(&store))
    }

    /// The Latin fixture as a variable font: one `wght` axis from 100 to 900 (default 400), an
    /// `HVAR` that widens every advance by [`ADVANCE_AT_900`] at 900, and a `gvar` that moves "M"
    /// right by [`M_SHIFT_AT_900`] at 900.
    pub fn variable_latin_bytes() -> Vec<u8> {
        let base = latin_bytes();
        let be16 = |t: &[u8], at: usize| u16::from_be_bytes([t[at], t[at + 1]]);
        let be32 =
            |t: &[u8], at: usize| u32::from_be_bytes([t[at], t[at + 1], t[at + 2], t[at + 3]]);
        let raw = read_fonts::FontRef::new(&base).expect("fixture face");
        let table = |tag: &[u8; 4]| {
            raw.table_data(read_fonts::types::Tag::new(tag))
                .expect("table")
                .as_bytes()
        };
        let num_glyphs = be16(table(b"maxp"), 4);
        let m = latin_glyph('M');
        // The number of points of "M" is its last contour end plus one.
        let (loca, glyf) = (table(b"loca"), table(b"glyf"));
        let at = if be16(table(b"head"), 50) == 0 {
            2 * usize::from(be16(loca, 2 * usize::from(m)))
        } else {
            be32(loca, 4 * usize::from(m)) as usize
        };
        let contours = usize::from(be16(glyf, at));
        assert!(contours > 0 && contours < 0x8000, "a simple glyph");
        let points = usize::from(be16(glyf, at + 10 + 2 * (contours - 1))) + 1;

        let hvar = hvar_table(&item_variation_store(
            1,
            (0, 0x4000, 0x4000),
            num_glyphs,
            1,
            &[0],
            &ADVANCE_AT_900.to_be_bytes(),
        ));

        // gvar: one tuple for "M", peaking at 900. The four phantom points stay, because renderers
        // move the outline back by the left one's delta.
        let packed = |values: &[i8]| {
            let mut out = Vec::new();
            for run in values.chunks(64) {
                if run.iter().all(|&v| v == 0) {
                    out.push(0x80 | (run.len() as u8 - 1));
                } else {
                    out.push(run.len() as u8 - 1);
                    out.extend(run.iter().map(|&v| v as u8));
                }
            }
            out
        };
        let mut xs = vec![M_SHIFT_AT_900; points];
        xs.extend([0; 4]);
        let mut deltas = packed(&xs);
        deltas.extend(packed(&vec![0; points + 4]));
        let mut data = Vec::new();
        // Shared point numbers (all points), one tuple. The data follows the 4-byte header and one
        // 6-byte tuple header.
        data.extend((0x8000u16 | 1).to_be_bytes());
        data.extend(10u16.to_be_bytes());
        data.extend((deltas.len() as u16).to_be_bytes());
        // An embedded peak tuple: wght 1.0.
        data.extend(0x8000u16.to_be_bytes());
        data.extend(0x4000u16.to_be_bytes());
        data.push(0);
        data.extend(deltas);
        if data.len() % 2 == 1 {
            data.push(0);
        }
        let mut gvar = Vec::new();
        let offsets_at = 20;
        let array_at = offsets_at + 4 * (usize::from(num_glyphs) + 1);
        // Version 1.0, one axis, no shared tuples (at the array), long offsets.
        for v in [1u16, 0, 1, 0] {
            gvar.extend(v.to_be_bytes());
        }
        gvar.extend((array_at as u32).to_be_bytes());
        gvar.extend(num_glyphs.to_be_bytes());
        gvar.extend(1u16.to_be_bytes());
        gvar.extend((array_at as u32).to_be_bytes());
        for g in 0..=num_glyphs {
            let off = if g > m { data.len() } else { 0 };
            gvar.extend((off as u32).to_be_bytes());
        }
        gvar.extend(data);

        let font = with_table(&base, b"fvar", &fvar_table(100, 400, 900));
        let font = with_table(&font, b"HVAR", &hvar);
        with_table(&font, b"gvar", &gvar)
    }

    pub const SOLID: [u8; 5] = [2, 0, 0, 0x40, 0];

    /// `depth` nested PaintComposites, each using the next as both source and backdrop: a naive
    /// walk visits the solid at the end 2^depth times.
    pub fn composite_bomb(depth: usize) -> Vec<u8> {
        let mut p = Vec::new();
        for _ in 0..depth {
            // Source at +8, SrcOver (3), backdrop at +8.
            p.extend([32, 0, 0, 8, 3, 0, 0, 8]);
        }
        p.extend(SOLID);
        glyph_over(&p)
    }

    /// Copied from `framebind-gallery`'s `scene_set/text_page.rs`. This crate cannot depend on it.
    pub const TEXT_PAGE: [&str; 3] = [
        "The first paragraph of the fixture page holds plain sentences of ordinary length. They \
         wrap at the edge of the column and break only between words, as body text does.",
        "A second paragraph follows with different words, so the atlas holds more than one set of \
         shapes: numbers such as 1234567890, punctuation, and a few longer words like \
         configuration and measurement.",
        "The third paragraph is short.",
    ];

    /// A panic payload whose own drop panics, with `inner` as the payload when there is one.
    pub struct Bomb {
        inner: Option<Box<Bomb>>,
    }

    impl Drop for Bomb {
        fn drop(&mut self) {
            match self.inner.take() {
                Some(inner) => std::panic::panic_any(*inner),
                None => panic!("the payload's drop panics"),
            }
        }
    }

    impl Bomb {
        /// Its drop panics with a text.
        pub fn new() -> Bomb {
            Bomb { inner: None }
        }

        /// Its drop panics with a [`Bomb`], whose drop panics again.
        pub fn nested() -> Bomb {
            Bomb {
                inner: Some(Box::new(Bomb::new())),
            }
        }
    }
}
