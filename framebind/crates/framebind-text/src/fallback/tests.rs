use super::*;
use crate::TextPainter;
use crate::test_support::{
    ARABIC_FILE, Bomb, CJK_FILE, EMOJI_FILE, ETHIOPIC_FILE, FONTS_XML, HEBREW_FILE, PRIMARY_FILE,
    SYMBOLS_FILE, THAI_FILE, fixture_collection, latin_font, with_cmap12,
};
use crate::wrap::TextStyle;
use std::ops::Range;
use std::sync::{Arc, mpsc};
use unicode_segmentation::UnicodeSegmentation;

impl FontCollection {
    /// The font runs of [`Self::itemise_after`] of text with nothing before it, as (byte
    /// range, font id): its runs with neighbours of one font joined, whatever their scripts.
    pub(crate) fn itemise(&mut self, text: &str) -> Vec<(std::ops::Range<usize>, u32)> {
        let mut out: Vec<(std::ops::Range<usize>, u32)> = Vec::new();
        for run in self.itemise_after(text, Carry::default()).0 {
            match out.last_mut() {
                Some((range, font)) if *font == run.font => range.end = run.range.end,
                _ => out.push((run.range, run.font)),
            }
        }
        out
    }
}

fn order(c: &FontCollection) -> Vec<(&str, u32)> {
    c.slots.iter().map(|s| (s.file.as_str(), s.index)).collect()
}

/// Id of the ja family: the test loader's CJK file is a plain .ttf, so only face 0 of it
/// opens and the zh/ko families (faces 1 to 3) count as missing.
fn cjk_id(c: &FontCollection) -> u32 {
    c.slots
        .iter()
        .position(|s| s.file == CJK_FILE && s.index == 0)
        .expect("the ja family") as u32
}

fn glyph_fonts(p: &mut TextPainter, text: &str) -> Vec<(u32, u16)> {
    let l = p.layout(text, &TextStyle::default(), None);
    l.lines
        .iter()
        .flat_map(|x| x.glyphs.iter().map(|g| (g.font, g.id)))
        .collect()
}

#[test]
fn parses_families_and_fallback_order() {
    let tail = [(ETHIOPIC_FILE, 0), (HEBREW_FILE, 0), (THAI_FILE, 0)];
    let (c, _) = fixture_collection(None);
    let mut want = vec![(PRIMARY_FILE, 0), (ARABIC_FILE, 0)];
    want.extend(tail);
    want.extend([(CJK_FILE, 2), (CJK_FILE, 3), (CJK_FILE, 0), (CJK_FILE, 1)]);
    want.extend([(EMOJI_FILE, 0), (SYMBOLS_FILE, 0)]);
    assert_eq!(order(&c), want);

    // A Japanese locale moves the ja family right after the primary font.
    let mut ja = vec![(PRIMARY_FILE, 0), (CJK_FILE, 0), (ARABIC_FILE, 0)];
    ja.extend(tail);
    ja.extend([(CJK_FILE, 2), (CJK_FILE, 3), (CJK_FILE, 1)]);
    ja.extend([(EMOJI_FILE, 0), (SYMBOLS_FILE, 0)]);
    for lang in ["ja", "ja-JP", "JA_jp"] {
        assert_eq!(order(&fixture_collection(Some(lang)).0), ja, "{lang}");
    }
    // "en" and "und" match nothing.
    for lang in ["en", "und", ""] {
        assert_eq!(order(&fixture_collection(Some(lang)).0), want, "{lang}");
    }
}

#[test]
fn itemises_latin_and_japanese_runs() {
    let (mut c, _) = fixture_collection(None);
    let text = "Network 日本語のメモ, ok";
    let runs = c.itemise(text);
    let cjk = cjk_id(&c);
    let split = "Network ".len();
    let back = text.len() - "ok".len();
    // The space after "Network" stays in the Latin run; ", " follows the Japanese run.
    assert_eq!(
        runs,
        vec![(0..split, 0), (split..back, cjk), (back..text.len(), 0)]
    );

    let mut p = TextPainter::with_collection(c);
    let glyphs = glyph_fonts(&mut p, text);
    assert!(glyphs.iter().all(|&(_, id)| id != 0), "{glyphs:?}");
    assert!(glyphs.iter().any(|&(f, _)| f == 0));
    assert!(glyphs.iter().any(|&(f, _)| f == cjk));

    // With a Japanese locale the same text uses the ja family (id 1).
    let (mut ja, _) = fixture_collection(Some("ja"));
    assert_eq!(ja.itemise(text)[1].1, 1);
    // Neutral characters at the start take the font of the run after them.
    let (mut c, _) = fixture_collection(None);
    let lead = " 「日本」";
    let cjk = cjk_id(&c);
    assert_eq!(c.itemise(lead), vec![(0..lead.len(), cjk)]);
}

#[test]
fn cluster_never_split_across_fonts() {
    let (mut c, _) = fixture_collection(None);
    let cjk = cjk_id(&c);
    // The Latin font has "e" but no combining acute: the whole cluster moves to a font
    // that has both.
    let text = "xe\u{301}y";
    assert_eq!(c.itemise(text), vec![(0..1, 0), (1..4, cjk), (4..5, 0)]);
    // A kana with a combining voiced mark.
    assert_eq!(c.itemise("か\u{3099}"), vec![(0.."か\u{3099}".len(), cjk)]);
    // Runs only ever start and end on grapheme boundaries, whatever the mix.
    let mixed =
        "a\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}日\u{FE0F}e\u{301}\u{1F1E9}\u{1F1EA}b\u{200D}";
    let bounds: Vec<usize> = mixed
        .grapheme_indices(true)
        .map(|(i, _)| i)
        .chain([mixed.len()])
        .collect();
    let runs = c.itemise(mixed);
    assert_eq!(runs.first().map(|r| r.0.start), Some(0));
    assert_eq!(runs.last().map(|r| r.0.end), Some(mixed.len()));
    for w in runs.windows(2) {
        assert_eq!(w[0].0.end, w[1].0.start);
        assert_ne!(w[0].1, w[1].1, "neighbouring runs have different fonts");
    }
    for (r, _) in &runs {
        assert!(
            bounds.contains(&r.start) && bounds.contains(&r.end),
            "{r:?}"
        );
    }
    // Every glyph of the "é" cluster comes from the CJK font.
    let mut p = TextPainter::with_collection(c);
    let l = p.layout(text, &TextStyle::default(), None);
    let fonts: Vec<u32> = l.lines[0].glyphs.iter().map(|g| g.font).collect();
    assert_eq!(fonts.first(), Some(&0));
    assert_eq!(fonts.last(), Some(&0));
    assert!(
        fonts[1..fonts.len() - 1].iter().all(|&f| f == cjk),
        "{fonts:?}"
    );
}

#[test]
fn missing_coverage_falls_back_then_notdef() {
    let (c, _) = fixture_collection(None);
    let cjk = cjk_id(&c);
    let mut p = TextPainter::with_collection(c);
    // Latin from the primary font, Japanese from the fallback; Arabic letters, Arabic-Indic
    // digits and emoji are in no font the loader can open, so they are .notdef from the
    // primary font.
    let glyphs = glyph_fonts(&mut p, "a日\u{628}\u{663}\u{1F600}");
    assert_eq!(glyphs.len(), 5, "{glyphs:?}");
    assert_eq!(glyphs[0].0, 0);
    assert_eq!(glyphs[1].0, cjk);
    assert!(glyphs[0].1 != 0 && glyphs[1].1 != 0);
    assert_eq!(&glyphs[2..], &[(0, 0), (0, 0), (0, 0)]);
    // Ignorable characters do not count against coverage: "日" + VS16 still uses the CJK font.
    let glyphs = glyph_fonts(&mut p, "日\u{FE0F}");
    assert!(glyphs.iter().all(|&(f, _)| f == cjk), "{glyphs:?}");
}

#[test]
fn lazy_loading_reads_fallback_only_when_needed() {
    let (c, reads) = fixture_collection(None);
    let cjk = cjk_id(&c) as usize;
    let log = || reads.lock().expect("log").clone();
    assert_eq!(log(), vec![PRIMARY_FILE], "only the primary font at start");
    let mut p = TextPainter::with_collection(c);
    glyph_fonts(&mut p, "Latin only, 123. Caf\u{e9}!");
    assert_eq!(log().len(), 1, "Latin needs no fallback");

    // The first Japanese character reads only the CJK file (the script hint skips the
    // Arabic, Ethiopic, Hebrew and Thai files), once for its three faces in a row (zh-Hans,
    // zh-Hant, ja).
    glyph_fonts(&mut p, "日本");
    let after_ja = log();
    let mut want = vec![PRIMARY_FILE, CJK_FILE];
    assert_eq!(after_ja, want);
    assert!(p.fonts().slots[cjk].is_loaded());
    glyph_fonts(&mut p, "日本語のテキスト");
    assert_eq!(log(), after_ja, "loaded fonts stay loaded");

    // A character no font has tries the emoji family first (it is an emoji), then probes
    // every remaining fallback once, never again. The ko face shares the loaded CJK file's
    // bytes, so it costs no read.
    glyph_fonts(&mut p, "\u{1F600}");
    want.extend([
        EMOJI_FILE,
        ARABIC_FILE,
        ETHIOPIC_FILE,
        HEBREW_FILE,
        THAI_FILE,
        SYMBOLS_FILE,
    ]);
    assert_eq!(log(), want);
    glyph_fonts(&mut p, "\u{1F600}\u{628}日");
    assert_eq!(log(), want);
    // Probed fonts that cover nothing used are not kept in memory.
    let kept = p.fonts().slots.iter().filter(|s| s.is_loaded()).count();
    assert_eq!(kept, 2, "the primary and the CJK font");
}

#[test]
fn malformed_xml_uses_primary_only() {
    let bad = [
        "",
        "not xml",
        "<familyset>",
        &FONTS_XML[..FONTS_XML.len() / 2],
        "<familyset></familyset>",
        // Well-formed, but the default family's file cannot be read.
        "<familyset><family name=\"sans-serif\"><font>Missing.ttf</font></family></familyset>",
    ];
    for xml in bad {
        assert!(
            FontCollection::from_fonts_xml(xml, None, |_| None::<Vec<u8>>).is_err(),
            "{xml:?}"
        );
    }
    // The caller then uses its one font: no fallback, Japanese is .notdef.
    let mut p = TextPainter::with_collection(FontCollection::single(latin_font()));
    let glyphs = glyph_fonts(&mut p, "a日");
    assert_eq!(glyphs.len(), 2);
    assert_eq!(glyphs[0].0, 0);
    assert_eq!(glyphs[1], (0, 0));
}

#[test]
fn a_malformed_font_list_says_so() {
    let cut = &FONTS_XML[..FONTS_XML.len() / 2];
    // The first does not parse; the second parses and names no default font.
    for xml in [cut, "<familyset></familyset>"] {
        let Err(e) = FontCollection::from_fonts_xml(xml, None, |_| None::<Vec<u8>>) else {
            panic!("{xml:?} gave a collection");
        };
        assert!(matches!(e, TextError::BadFontList), "{xml:?}: {e:?}");
        assert_eq!(
            e.to_string(),
            "the font list is malformed or has no usable default font"
        );
    }
}

#[test]
fn script_hints_read_only_the_needed_files() {
    let emoji_file = EMOJI_FILE;
    // The first Japanese character on a non-CJK locale reads the primary font and the CJK
    // file only.
    let (c, reads) = fixture_collection(None);
    let cjk = cjk_id(&c);
    let mut p = TextPainter::with_collection(c);
    assert!(glyph_fonts(&mut p, "日").iter().all(|&(f, _)| f == cjk));
    assert_eq!(*reads.lock().expect("log"), vec![PRIMARY_FILE, CJK_FILE]);

    // The first emoji reads only the emoji family's file, never the CJK .ttc, and goes to
    // the emoji font even though the primary font has "©" too.
    let (c, reads) = fixture_collection(None);
    let emoji = c
        .slots
        .iter()
        .position(|s| s.file == emoji_file)
        .expect("emoji") as u32;
    let mut p = TextPainter::with_collection(c);
    let glyphs = glyph_fonts(&mut p, "\u{a9}\u{FE0F}");
    assert!(
        !glyphs.is_empty() && glyphs.iter().all(|&(f, _)| f == emoji),
        "{glyphs:?}"
    );
    assert_eq!(*reads.lock().expect("log"), vec![PRIMARY_FILE, emoji_file]);

    // Text-presentation symbols follow the chain: "©" alone is the primary font's, and
    // "★" (no emoji font has it here, the CJK font does) comes from the CJK font.
    assert!(glyph_fonts(&mut p, "\u{a9}").iter().all(|&(f, _)| f == 0));
    let star = glyph_fonts(&mut p, "\u{2605}");
    let cjk = cjk_id(p.fonts());
    assert!(star.iter().all(|&(f, id)| f == cjk && id != 0), "{star:?}");
}

#[test]
fn locale_tags_pick_the_cjk_face() {
    let head = |tag: &str| -> Vec<(String, u32)> {
        let (c, _) = fixture_collection(Some(tag));
        c.slots[1..3]
            .iter()
            .map(|s| (s.file.clone(), s.index))
            .collect()
    };
    let cjk = |a: u32, b: u32| vec![(CJK_FILE.to_owned(), a), (CJK_FILE.to_owned(), b)];
    let arabic = (ARABIC_FILE.to_owned(), 0);
    // ja: the ja face (0) first; ko: the ko face (1).
    assert_eq!(
        head("ja-JP"),
        vec![(CJK_FILE.to_owned(), 0), arabic.clone()]
    );
    assert_eq!(
        head("ko-KR"),
        vec![(CJK_FILE.to_owned(), 1), arabic.clone()]
    );
    // Traditional Chinese (face 3) first for Taiwan, Hong Kong, Macau or a Hant script;
    // Simplified (face 2) first otherwise. Either way the other Chinese face is next.
    for tag in ["zh-TW", "zh-HK", "zh-MO", "zh-Hant-HK", "zh-Hant", "zh_TW"] {
        assert_eq!(head(tag), cjk(3, 2), "{tag}");
    }
    for tag in ["zh-CN", "zh", "zh-Hans-HK", "zh-SG"] {
        assert_eq!(head(tag), cjk(2, 3), "{tag}");
    }
    // Not a CJK locale: file order.
    assert_eq!(head("en-US")[0], arabic);
}

#[test]
fn coverage_ignores_code_points_past_unicode() {
    let groups = [
        (0x41, 0x45, 34),
        (0x46, 0x5A, 39),
        // Runs past U+10FFFF: only the part inside Unicode counts.
        (0x10_FF00, 0x11_00FF, 2),
    ];
    let font = Font::from_bytes(with_cmap12(&crate::test_support::latin_bytes(), &groups), 0)
        .expect("patched font parses");
    let coverage = Coverage::of(&font);
    assert_eq!(coverage.0, vec![(0x41, 0x5A), (0x10_FF00, 0x10_FFFF)]);
    assert!(coverage.has('A') && coverage.has('\u{10FFFF}') && !coverage.has('a'));
}

#[test]
fn huge_cmap_groups_are_clamped_not_walked() {
    let latin = crate::test_support::latin_bytes();
    let coverage = |format: u16, count: u32, groups: &[(u32, u32, u32)]| {
        let bytes = crate::test_support::with_cmap(&latin, format, count, groups);
        Coverage::of(&Font::from_bytes(bytes, 0).expect("patched font parses")).0
    };
    // A group to the end of the 32-bit range: its glyph ids pass 0xFFFF at U+1002E, and
    // nothing past U+10FFFF counts. Walking it would take billions of steps.
    assert_eq!(
        coverage(12, 1, &[(0x30, u32::MAX, 1)]),
        vec![(0x30, 0x1_002E)]
    );
    // Groups wholly past Unicode add nothing, however many there are.
    let past: Vec<(u32, u32, u32)> = (0..16).map(|k| (0x11_0000 + k, u32::MAX, 1)).collect();
    assert_eq!(coverage(12, 16, &past), vec![]);
    // A first glyph past 0xFFFF maps nothing; glyph 0 is .notdef.
    assert_eq!(coverage(12, 1, &[(0x41, 0x5A, 0x1_0000)]), vec![]);
    assert_eq!(coverage(12, 1, &[(0x41, 0x5A, 0)]), vec![(0x42, 0x5A)]);
    // Format 13 maps a whole group to one glyph.
    assert_eq!(
        coverage(13, 1, &[(0x41, u32::MAX, 5)]),
        vec![(0x41, 0x10_FFFF)]
    );
    assert_eq!(coverage(13, 1, &[(0x41, 0x5A, 0)]), vec![]);
    // A reversed group is empty.
    assert_eq!(coverage(13, 1, &[(0x5A, 0x41, 5)]), vec![]);
    // A count past the table's end is not a usable font at all (see `Font::from_data`).
    for count in [1000, u32::MAX] {
        let bytes = crate::test_support::with_cmap(&latin, 12, count, &[(0x41, 0x5A, 34)]);
        assert!(Font::from_bytes(bytes, 0).is_err(), "{count}");
    }
}

/// Coverage of `bytes` and the work it took (see [`cmap_work`]).
fn coverage_work(bytes: Vec<u8>) -> (Vec<(u32, u32)>, u64) {
    let font = Font::from_bytes(bytes, 0).expect("patched font parses");
    CMAP_WORK.with(|w| w.set(0));
    let ranges = Coverage::of(&font).0;
    (ranges, CMAP_WORK.with(std::cell::Cell::get))
}

/// The code points the shaper maps to a real glyph, one lookup each through read-fonts'
/// charmap, as harfrust maps a character: what [`Coverage::of`] must equal on a well-formed
/// `cmap`, and hold within on a malformed one.
pub(super) fn looked_up(font: &Font) -> Vec<(u32, u32)> {
    let mut bits = vec![0u64; CODE_SPACE / 64];
    let marked = font.call(|model| {
        let charmap = model.charmap();
        for c in 0..CODE_SPACE as u32 {
            if charmap.map_unicode(c).is_some_and(|g| g.to_u32() != 0) {
                bits[c as usize / 64] |= 1 << (c % 64);
            }
        }
    });
    assert!(marked.is_some(), "the font is not retired");
    ranges_from_bits(&bits)
}

#[test]
fn repeated_cmap_records_read_their_subtable_once() {
    use crate::test_support::{cmap_format12, latin_bytes, with_cmap_records};
    let latin = latin_bytes();
    // 20,000 disjoint one-character groups.
    let groups: Vec<(u32, u32, u32)> = (0..20_000)
        .map(|k| (0x100 + 2 * k, 0x100 + 2 * k, 3))
        .collect();
    let sub = cmap_format12(&groups);
    let (one, _) = coverage_work(with_cmap_records(&latin, 1, &sub));
    assert_eq!(one.len(), 20_000);
    // Every record names the same subtable: it is read once, not once per record.
    let (many, work) = coverage_work(with_cmap_records(&latin, 64, &sub));
    assert_eq!(many, one);
    assert!(work < 3 * 20_000, "{work}");
    // More records than any real font has (they have at most ten) make a bad font, so the
    // other readers' walks over the records stay short too.
    for records in [65, 2_000, u16::MAX] {
        let bytes = with_cmap_records(&latin, records, &sub);
        assert!(
            matches!(Font::from_bytes(bytes, 0), Err(crate::TextError::BadFont)),
            "{records}"
        );
    }
}

#[test]
fn overlapping_format4_segments_cover_nothing_at_once() {
    use crate::test_support::{cmap_format4, latin_bytes, with_cmap_records};
    let latin = latin_bytes();
    // 2,000 segments over the whole 16-bit range: a walk per code point of every segment
    // would be 131 million lookups.
    let mut segments = vec![(0, 0xFFFE, 1); 2_000];
    segments.push((0xFFFF, 0xFFFF, 1));
    for records in [1, 64] {
        let (ranges, work) =
            coverage_work(with_cmap_records(&latin, records, &cmap_format4(&segments)));
        assert_eq!(ranges, vec![], "{records}");
        assert!(work < 3 * 2_001 + 64, "{records}: {work}");
    }
    // Sorted, disjoint segments are read; what they cover is what lookups find.
    let segments = [
        (0x20, 0x7E, 1),
        (0xA0, 0xFF, -0x40),
        (0x3000, 0x3000, 0x123),
        (0xFFFF, 0xFFFF, 1),
    ];
    let bytes = with_cmap_records(&latin, 1, &cmap_format4(&segments));
    let (ranges, work) = coverage_work(bytes.clone());
    assert_eq!(ranges, vec![(0x20, 0x7E), (0xA0, 0xFF), (0x3000, 0x3000)]);
    assert_eq!(
        ranges,
        looked_up(&Font::from_bytes(bytes, 0).expect("font"))
    );
    assert!(work < 1_000, "{work}");
}

#[test]
fn a_format6_cmap_covers_the_code_points_it_maps_to_a_real_glyph() {
    use crate::test_support::{latin_bytes, with_cmap_records};
    // U+0041..U+0045 to glyphs 3, 4, 0, 6 and 7: the third maps to no glyph.
    let glyphs = [3u16, 4, 0, 6, 7];
    let mut sub = Vec::new();
    let len = 10 + 2 * glyphs.len() as u16;
    for half in [6u16, len, 0, 0x41, glyphs.len() as u16] {
        sub.extend(half.to_be_bytes());
    }
    for g in glyphs {
        sub.extend(g.to_be_bytes());
    }
    let bytes = with_cmap_records(&latin_bytes(), 1, &sub);
    let (ranges, _) = coverage_work(bytes.clone());
    assert_eq!(ranges, [(0x41, 0x42), (0x44, 0x45)]);
    assert_eq!(
        ranges,
        looked_up(&Font::from_bytes(bytes, 0).expect("font"))
    );
}

/// The fixtures' real `cmap`s (format 4 and 12) cover what the shaper maps, over the whole
/// code space.
#[test]
fn fixture_coverage_is_what_the_shaper_maps() {
    use crate::test_support::{
        colr_font_bytes, emoji_font_bytes, full_bytes, latin_bytes, noto_colrv1_bytes,
        variable_latin_bytes,
    };
    for bytes in [
        latin_bytes(),
        full_bytes(),
        noto_colrv1_bytes(),
        emoji_font_bytes(true),
        colr_font_bytes(1),
        variable_latin_bytes(),
    ] {
        let font = Font::from_bytes(bytes, 0).expect("fixture");
        assert_eq!(Coverage::of(&font).0, looked_up(&font));
    }
}

/// Sorted, disjoint, inclusive code point ranges, as a [`Coverage`] holds them.
type Ranges = Vec<(u32, u32)>;

/// `bytes` opened, with its coverage and what the shaper maps.
fn coverage_and_lookups(bytes: Vec<u8>) -> (Ranges, Ranges) {
    let font = Font::from_bytes(bytes, 0).expect("patched font parses");
    (Coverage::of(&font).0, looked_up(&font))
}

/// The fixture collection with the Latin font as the primary and `first` and `second` as the
/// first two fallbacks (the Arabic and Ethiopic files); the other files are absent.
fn two_fallbacks(first: Vec<u8>, second: Vec<u8>) -> FontCollection {
    let latin = crate::test_support::latin_bytes();
    let load = move |file: &str| match file {
        PRIMARY_FILE => Some(latin.clone()),
        ARABIC_FILE => Some(first.clone()),
        ETHIOPIC_FILE => Some(second.clone()),
        _ => None,
    };
    FontCollection::from_fonts_xml(FONTS_XML, None, load).expect("fixture collection")
}

#[test]
fn fallback_takes_the_font_the_shaper_maps_through() {
    use crate::test_support::{cmap_format4, cmap_format12, latin_bytes};
    let latin = latin_bytes();
    // The first fallback's (3, 1) subtable maps U+0100, but the shaper reads its (3, 10)
    // subtable, which does not: it would draw U+0100 as .notdef.
    let bmp = cmap_format4(&[(0x41, 0x5A, 1), (0x100, 0x100, -0xFD), (0xFFFF, 0xFFFF, 1)]);
    let full = cmap_format12(&[(0x41, 0x5A, 66)]);
    let first = with_subtables(&latin, &[(3, 1, &bmp), (3, 10, &full)]);
    let second = with_subtables(&latin, &[(3, 10, &cmap_format12(&[(0x100, 0x100, 3)]))]);
    let c = two_fallbacks(first.clone(), second);
    let ethiopic = order(&c)
        .iter()
        .position(|&(file, _)| file == ETHIOPIC_FILE)
        .expect("the Ethiopic slot") as u32;
    let mut p = TextPainter::with_collection(c);
    let glyphs = glyph_fonts(&mut p, "\u{100}");
    assert_eq!(glyphs.len(), 1, "{glyphs:?}");
    assert_eq!(glyphs[0].0, ethiopic);
    assert_ne!(glyphs[0].1, 0);
    let (coverage, lookups) = coverage_and_lookups(first);
    assert_eq!(coverage, [(0x41, 0x5A)]);
    assert_eq!(coverage, lookups);
}

#[test]
fn a_symbol_subtable_covers_what_the_shaper_maps() {
    use crate::test_support::{cmap_format4, latin_bytes};
    // The shaper prefers the symbol subtable (3, 0) to (3, 1), whose U+0050 it never reads.
    // It maps U+0000 to U+00FF it does not find through U+F000 to U+F0FF.
    let symbol = cmap_format4(&[
        (0x30, 0x30, 1),
        (0xF041, 0xF042, 0x0FC2),
        (0xF0FF, 0xF0FF, 0x0F05),
        (0xFFFF, 0xFFFF, 1),
    ]);
    let bmp = cmap_format4(&[(0x50, 0x50, 1), (0xFFFF, 0xFFFF, 1)]);
    let bytes = with_subtables(&latin_bytes(), &[(3, 1, &bmp), (3, 0, &symbol)]);
    let (coverage, lookups) = coverage_and_lookups(bytes);
    assert_eq!(
        coverage,
        [
            (0x30, 0x30),
            (0x41, 0x42),
            (0xFF, 0xFF),
            (0xF041, 0xF042),
            (0xF0FF, 0xF0FF)
        ]
    );
    assert_eq!(coverage, lookups);
}

#[test]
fn mac_roman_coverage_is_what_the_shaper_maps() {
    // With no Unicode subtable the shaper reads Mac Roman, and looks a code point past
    // U+007F up by its Mac Roman byte: byte 0x80 is U+00C4, byte 0xF0 U+F8FF.
    let roman = cmap_format0(&[(0x41, 3), (0x80, 4), (0xF0, 5), (0xF1, 0)]);
    let bytes = with_subtables(&crate::test_support::latin_bytes(), &[(1, 0, &roman)]);
    let (coverage, lookups) = coverage_and_lookups(bytes);
    assert_eq!(coverage, [(0x41, 0x41), (0xC4, 0xC4), (0xF8FF, 0xF8FF)]);
    assert_eq!(coverage, lookups);
    // Every byte mapped: each is found by the code point the shaper looks it up by.
    let every: Vec<(u8, u8)> = (0..=0xFF).map(|b| (b, 3)).collect();
    let bytes = with_subtables(
        &crate::test_support::latin_bytes(),
        &[(1, 0, &cmap_format0(&every))],
    );
    let (coverage, lookups) = coverage_and_lookups(bytes);
    let points: u32 = coverage.iter().map(|r| r.1 - r.0 + 1).sum();
    assert_eq!(points, 256);
    assert_eq!(coverage, lookups);
}

#[test]
fn a_dmap_table_covers_before_the_cmap() {
    use crate::test_support::{cmap_format4, cmap_format12, latin_bytes, with_table};
    // The shaper maps through `DMAP` first, then through `cmap` where `DMAP` maps nothing
    // or maps .notdef (U+0043 here).
    let plain: &[u8] = &cmap_format12(&[(0x43, 0x43, 0), (0x100, 0x100, 3), (0xF041, 0xF041, 4)]);
    let symbol: &[u8] = &cmap_format4(&[
        (0x43, 0x43, 1),
        (0xF042, 0xF042, 0x0FC2),
        (0xFFFF, 0xFFFF, 1),
    ]);
    // Each table keeps its own symbol rule: the symbol subtable maps U+0042 through U+F042,
    // while the other table's U+F041 maps no U+0041, whichever table holds which.
    for (dmap, cmap) in [
        ((3, 10, plain), (3, 0, symbol)),
        ((3, 0, symbol), (3, 10, plain)),
    ] {
        let base = with_subtables(&latin_bytes(), &[cmap]);
        let bytes = with_table(&base, b"DMAP", &cmap_table(&[dmap]));
        let (coverage, lookups) = coverage_and_lookups(bytes);
        assert_eq!(coverage, [(0x42, 0x43), (0x100, 0x100), (0xF041, 0xF042)]);
        assert_eq!(coverage, lookups);
    }
}

#[test]
fn cmap_groups_out_of_order_cover_nothing() {
    let latin = crate::test_support::latin_bytes();
    let coverage = |groups: &[(u32, u32, u32)]| {
        let bytes = crate::test_support::with_cmap(&latin, 12, groups.len() as u32, groups);
        Coverage::of(&Font::from_bytes(bytes, 0).expect("patched font parses")).0
    };
    // Lookups binary-search the groups, so overlapping or unsorted ones would cover
    // characters the lookup cannot find: the subtable counts for nothing.
    assert_eq!(coverage(&[(0x41, 0x45, 34), (0x44, 0x50, 40)]), vec![]);
    assert_eq!(coverage(&[(0x50, 0x60, 34), (0x41, 0x45, 40)]), vec![]);
    assert_eq!(coverage(&[(0x41, 0x45, 34), (0x41, 0x45, 34)]), vec![]);
    assert_eq!(coverage(&[(0x41, 0x45, 34), (0x50, 0x40, 34)]), vec![]);
    // Touching is fine.
    assert_eq!(
        coverage(&[(0x41, 0x45, 34), (0x46, 0x50, 40)]),
        vec![(0x41, 0x50)]
    );
}

/// `base` with a `cmap` of these (platform, encoding, subtable) records ([`cmap_table`]).
fn with_subtables(base: &[u8], records: &[(u16, u16, &[u8])]) -> Vec<u8> {
    crate::test_support::with_cmap_table(base, &cmap_table(records))
}

/// A `cmap` table of these (platform, encoding, subtable) records, each subtable stored once
/// after the records, in the order given.
fn cmap_table(records: &[(u16, u16, &[u8])]) -> Vec<u8> {
    let mut cmap = Vec::new();
    cmap.extend(0u16.to_be_bytes());
    cmap.extend((records.len() as u16).to_be_bytes());
    let mut offset = 4 + 8 * records.len() as u32;
    for &(platform, encoding, sub) in records {
        cmap.extend(platform.to_be_bytes());
        cmap.extend(encoding.to_be_bytes());
        cmap.extend(offset.to_be_bytes());
        offset += sub.len() as u32;
    }
    for &(_, _, sub) in records {
        cmap.extend(sub);
    }
    cmap
}

/// `base` with a `cmap` of two records, (3, 1) naming `first` and (3, 10) naming `second`,
/// with `first` stored last, so its bytes end where the table ends.
fn with_subtables_stored_last(base: &[u8], first: &[u8], second: &[u8]) -> Vec<u8> {
    let mut cmap = Vec::new();
    cmap.extend(0u16.to_be_bytes());
    cmap.extend(2u16.to_be_bytes());
    let second_at = 4 + 8 * 2u32;
    let first_at = second_at + second.len() as u32;
    for (platform, encoding, at) in [(3u16, 1u16, first_at), (3, 10, second_at)] {
        cmap.extend(platform.to_be_bytes());
        cmap.extend(encoding.to_be_bytes());
        cmap.extend(at.to_be_bytes());
    }
    cmap.extend(second);
    cmap.extend(first);
    crate::test_support::with_cmap_table(base, &cmap)
}

/// A format 0 subtable mapping each (byte, glyph) given; every other byte maps to glyph 0.
fn cmap_format0(map: &[(u8, u8)]) -> Vec<u8> {
    let mut glyphs = [0u8; 256];
    for &(byte, glyph) in map {
        glyphs[usize::from(byte)] = glyph;
    }
    let mut sub = Vec::new();
    for half in [0u16, 262, 0] {
        sub.extend(half.to_be_bytes());
    }
    sub.extend(glyphs);
    sub
}

/// A format 6 subtable from `first`, its entry count field set to `count`.
fn cmap_format6(first: u16, count: u16, glyphs: &[u16]) -> Vec<u8> {
    let mut sub = Vec::new();
    let len = 10 + 2 * glyphs.len() as u16;
    for half in [6u16, len, 0, first, count] {
        sub.extend(half.to_be_bytes());
    }
    for g in glyphs {
        sub.extend(g.to_be_bytes());
    }
    sub
}

/// A format 10 subtable from `first`.
fn cmap_format10(first: u32, glyphs: &[u16]) -> Vec<u8> {
    let mut sub = Vec::new();
    sub.extend(10u16.to_be_bytes());
    sub.extend(0u16.to_be_bytes());
    let len = 20 + 2 * glyphs.len() as u32;
    for word in [len, 0, first, glyphs.len() as u32] {
        sub.extend(word.to_be_bytes());
    }
    for g in glyphs {
        sub.extend(g.to_be_bytes());
    }
    sub
}

/// A format 14 subtable with no selector records.
fn cmap_format14_empty() -> Vec<u8> {
    let mut sub = Vec::new();
    sub.extend(14u16.to_be_bytes());
    sub.extend(10u32.to_be_bytes());
    sub.extend(0u32.to_be_bytes());
    sub
}

#[test]
fn formats_0_6_10_cover_real_glyphs() {
    use crate::test_support::latin_bytes;
    let latin = latin_bytes();
    let ranges = |records: &[(u16, u16, &[u8])]| coverage_work(with_subtables(&latin, records)).0;
    // Format 0: glyph 0 maps nothing.
    let zero = cmap_format0(&[(0x41, 3), (0x42, 0), (0x43, 4), (0xFF, 9)]);
    assert_eq!(
        ranges(&[(3, 1, &zero)]),
        [(0x41, 0x41), (0x43, 0x43), (0xFF, 0xFF)]
    );
    // Format 6 names 16-bit code points only: a run that crosses U+FFFF stops there.
    let six = cmap_format6(0xFFFD, 4, &[3, 0, 4, 5]);
    assert_eq!(
        ranges(&[(0, 3, &six)]),
        [(0xFFFD, 0xFFFD), (0xFFFF, 0xFFFF)]
    );
    // Format 10 names 32-bit code points.
    let ten = cmap_format10(0x1_F600, &[3, 0, 5, 6]);
    assert_eq!(
        ranges(&[(0, 4, &ten)]),
        [(0x1_F600, 0x1_F600), (0x1_F602, 0x1_F603)]
    );
    // A format 10 run that ends past the 32-bit range names nothing past it.
    let top = cmap_format10(u32::MAX - 1, &[3, 4, 5]);
    assert_eq!(ranges(&[(0, 4, &top)]), []);
    // The shaper reads one subtable: Windows' full repertoire encoding in any format it
    // reads, before Windows' BMP encoding, and Macintosh only when there is neither.
    let mac = cmap_format0(&[(0x61, 3)]);
    let full = cmap_format6(0x62, 1, &[3]);
    let bmp = cmap_format6(0x63, 1, &[3]);
    let records: [(u16, u16, &[u8]); 3] = [(1, 0, &mac), (3, 10, &full), (3, 1, &bmp)];
    assert_eq!(ranges(&records), [(0x62, 0x62)]);
    let (coverage, lookups) = coverage_and_lookups(with_subtables(&latin, &records));
    assert_eq!(coverage, lookups);
}

/// A format 2 subtable: subheader 0 maps the single bytes 0xF0..=0xFF to glyph 7 (0xF3 to
/// glyph 0); high byte 0x01 has subheader 1, which maps 0x0100..=0x0103 to the glyph array
/// 3, 5, 6, 0 with a delta of -5, so 0x0100 sums below 0, 0x0101 to glyph 0 and 0x0102 to
/// glyph 1. Every other high byte has subheader 0.
fn cmap_format2_sample() -> Vec<u8> {
    let mut sub = Vec::new();
    for half in [2u16, 0, 0] {
        sub.extend(half.to_be_bytes());
    }
    for b in 0..256u16 {
        sub.extend(if b == 1 { 8u16 } else { 0 }.to_be_bytes());
    }
    // Two subheaders from 518, then the two glyph arrays from 534 and 566. A subheader's
    // range offset counts from its own range offset field (at 518 + 8 i + 6).
    let (first_array, second_array) = (534u16, 566u16);
    for half in [0xF0u16, 16, 0, first_array - (518 + 6)] {
        sub.extend(half.to_be_bytes());
    }
    for half in [0u16, 4, (-5i16) as u16, second_array - (518 + 8 + 6)] {
        sub.extend(half.to_be_bytes());
    }
    for k in 0..16u16 {
        sub.extend(if k == 3 { 0u16 } else { 7 }.to_be_bytes());
    }
    for g in [3u16, 5, 6, 0] {
        sub.extend(g.to_be_bytes());
    }
    let len = sub.len() as u16;
    sub[2..4].copy_from_slice(&len.to_be_bytes());
    sub
}

#[test]
fn a_format2_subtable_covers_nothing() {
    use crate::test_support::{cmap_format12, latin_bytes};
    let latin = latin_bytes();
    let two = cmap_format2_sample();
    // The shaper chooses no format 2 subtable, so a font with only one maps nothing, and
    // nothing of it is looked up.
    let bytes = with_subtables(&latin, &[(3, 1, &two)]);
    let (ranges, work) = coverage_work(bytes.clone());
    assert_eq!(ranges, []);
    assert_eq!(
        ranges,
        looked_up(&Font::from_bytes(bytes, 0).expect("font"))
    );
    assert_eq!(work, 0);
    // Beside a subtable it can choose, that one is read, whatever the order.
    let good = cmap_format12(&[(0x41, 0x5A, 34)]);
    for records in [
        [(3, 1, &two[..]), (0, 3, &good)],
        [(0, 3, &good), (3, 1, &two)],
    ] {
        let (coverage, lookups) = coverage_and_lookups(with_subtables(&latin, &records));
        assert_eq!(coverage, [(0x41, 0x5A)]);
        assert_eq!(coverage, lookups);
    }
}

#[test]
fn coverage_reads_the_subtable_the_shaper_chooses() {
    use crate::test_support::latin_bytes;
    let latin = latin_bytes();
    let read =
        |records: &[(u16, u16, &[u8])]| coverage_and_lookups(with_subtables(&latin, records));
    let good = crate::test_support::cmap_format12(&[(0x41, 0x5A, 34)]);
    // A format 6 whose glyphs run past the table, an unknown format, a format 4 whose
    // segments run past the table, one with no segments, and a format 10 whose glyphs run
    // past the table. (A subtable's bytes run to the table's end, so the counts reach past
    // every subtable stored after it too.)
    let past = cmap_format6(0x30, 0xFFFF, &[3]);
    let unknown = [0u8, 7, 0, 0];
    let mut long = crate::test_support::cmap_format4(&[(0x30, 0x39, 1)]);
    long[6..8].copy_from_slice(&0xFFFEu16.to_be_bytes());
    let mut none = crate::test_support::cmap_format4(&[(0x30, 0x39, 1)]);
    none[6..8].copy_from_slice(&0u16.to_be_bytes());
    let mut ten_past = cmap_format10(0x30, &[3]);
    ten_past[16..20].copy_from_slice(&0x0FFF_FFFFu32.to_be_bytes());
    for bad in [&past[..], &unknown, &long, &none, &ten_past] {
        // The full repertoire subtable comes first, whatever the record order.
        for records in [
            [(3, 1, bad), (3, 10, &good[..])],
            [(3, 10, &good), (3, 1, bad)],
        ] {
            let (coverage, lookups) = read(&records);
            assert_eq!(coverage, [(0x41, 0x5A)]);
            assert_eq!(coverage, lookups);
        }
        // As the full repertoire subtable, it covers what the shaper maps through it, or
        // the shaper passes it over for the BMP subtable.
        let (coverage, lookups) = read(&[(3, 10, bad), (3, 1, &good)]);
        assert_eq!(coverage, lookups, "{} bytes", bad.len());
    }
    // A platform past 4 is never chosen.
    assert_eq!(read(&[(5, 1, &good)]), (vec![], vec![]));
    let (coverage, lookups) = read(&[(5, 1, &good), (3, 10, &good)]);
    assert_eq!(coverage, [(0x41, 0x5A)]);
    assert_eq!(coverage, lookups);
    // A format 0 cut inside its glyph array and a format 2 cut inside its keys, last in the
    // table, as (3, 1): the (3, 10) subtable before them is read.
    let mut short_bytes = cmap_format0(&[(0x41, 3)]);
    short_bytes.truncate(100);
    let mut short_keys = cmap_format2_sample();
    short_keys.truncate(300);
    for cut in [&short_bytes, &short_keys] {
        let bytes = with_subtables_stored_last(&latin, cut, &good);
        let (coverage, lookups) = coverage_and_lookups(bytes);
        assert_eq!(coverage, [(0x41, 0x5A)], "{} bytes", cut.len());
        assert_eq!(coverage, lookups);
    }
}

#[test]
fn unchosen_records_are_not_read() {
    // Variation subtables (format 14) map no character: 63 of them before the subtable the
    // shaper reads cost nothing.
    let empty = cmap_format14_empty();
    let good = crate::test_support::cmap_format12(&[(0x41, 0x5A, 34)]);
    let mut records: Vec<(u16, u16, &[u8])> = vec![(0, 5, &empty); 63];
    records.push((3, 10, &good));
    let latin = crate::test_support::latin_bytes();
    let (ranges, work) = coverage_work(with_subtables(&latin, &records));
    assert_eq!(ranges, [(0x41, 0x5A)]);
    assert_eq!(
        work, 3,
        "the subtable, and its one group in each of the two passes"
    );
}

/// The ranges' count, their code points and their hash: a coverage in one line a pin holds.
pub(super) fn coverage_summary(ranges: &[(u32, u32)]) -> (usize, u64, u64) {
    use std::hash::Hasher;
    let mut hash = crate::hash::FxHasher::default();
    let mut points = 0;
    for &(lo, hi) in ranges {
        hash.write_u32(lo);
        hash.write_u32(hi);
        points += u64::from(hi - lo + 1);
    }
    (ranges.len(), points, hash.finish())
}

#[test]
fn coverage_of_the_fixture_fonts_is_pinned() {
    use crate::test_support::{
        colr_font_bytes, emoji_font_bytes, full_bytes, latin_bytes, noto_colrv1_bytes,
        variable_latin_bytes,
    };
    type Pin = (usize, u64, u64);
    let cases: [(&str, Vec<u8>, Pin); 6] = [
        ("latin", latin_bytes(), (8, 244, 0xdf569110ea8fc8ca)),
        ("full", full_bytes(), (3770, 8331, 0xbdf113a49c53252c)),
        (
            "noto colrv1",
            noto_colrv1_bytes(),
            (12, 14, 0x6f4320c08ac7d74c),
        ),
        (
            "emoji sbix",
            emoji_font_bytes(true),
            (7, 10, 0x68c0fddb94e7edd7),
        ),
        (
            "colr v1 with v0",
            colr_font_bytes(1),
            (7, 10, 0x68c0fddb94e7edd7),
        ),
        (
            "variable latin",
            variable_latin_bytes(),
            (8, 244, 0xdf569110ea8fc8ca),
        ),
    ];
    let mut wrong = Vec::new();
    for (name, bytes, pin) in cases {
        let font = Font::from_bytes(bytes, 0).expect("fixture");
        let got = coverage_summary(&Coverage::of(&font).0);
        if got != pin {
            wrong.push(format!("{name}: {got:?}, pinned {pin:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn bitset_ranges() {
    let mut bits = vec![0u64; 4];
    for c in [0u32, 1, 2, 63, 64, 65, 130, 255] {
        bits[c as usize / 64] |= 1 << (c % 64);
    }
    assert_eq!(
        ranges_from_bits(&bits),
        vec![(0, 2), (63, 65), (130, 130), (255, 255)]
    );
    assert!(ranges_from_bits(&[0, 0]).is_empty());
    assert_eq!(ranges_from_bits(&[u64::MAX, u64::MAX]), vec![(0, 127)]);
    let mut bits = vec![0u64; 4];
    for (lo, hi) in [(0, 0), (5, 63), (64, 64), (100, 200), (255, 255)] {
        set_bits(&mut bits, lo, hi);
    }
    assert_eq!(
        ranges_from_bits(&bits),
        vec![(0, 0), (5, 64), (100, 200), (255, 255)]
    );
}

#[test]
fn previous_file_is_released_before_the_next_read() {
    let previous = Arc::new(vec![0u8; 64]);
    let weak = Arc::downgrade(&previous);
    let alive = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = Arc::clone(&alive);
    let xml = "<familyset><family name=\"sans-serif\"><font>p.ttf</font></family>\
               <family><font>b.ttf</font></family></familyset>";
    let mut c = FontCollection::from_fonts_xml(xml, None, move |file| match file {
        "p.ttf" => Some(crate::test_support::latin_bytes()),
        _ => {
            seen.lock().expect("log").push(weak.upgrade().is_some());
            None
        }
    })
    .expect("collection");
    /// The previous file's bytes, held as a platform's mapping would hold them.
    struct Held(Arc<Vec<u8>>);
    impl AsRef<[u8]> for Held {
        fn as_ref(&self) -> &[u8] {
            &self.0
        }
    }
    let mut recent = Some(("a.ttf".to_owned(), FontData::new(Held(previous))));
    c.read(1, &mut recent);
    assert_eq!(
        *alive.lock().expect("log"),
        vec![false],
        "a.ttf was still held"
    );
}

/// Each file a loader was asked for, and whether off the thread that made the collection.
type ReadLog = Arc<std::sync::Mutex<Vec<(String, bool)>>>;

/// The fixture collection reading fallbacks on a worker, whose loader logs each file and
/// whether it was read off the calling thread, and first waits on `gate` (when given) for
/// each fallback file. Returns the painter, the log and the worker's notifications.
fn background_painter(
    gate: Option<mpsc::Receiver<()>>,
) -> (TextPainter, ReadLog, mpsc::Receiver<()>) {
    let ui = std::thread::current().id();
    let reads = Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = Arc::clone(&reads);
    let (_, mut fixture) = crate::test_support::fixture_loader();
    let load = move |file: &str| {
        let off_ui = std::thread::current().id() != ui;
        log.lock().expect("log").push((file.to_owned(), off_ui));
        if off_ui && let Some(gate) = &gate {
            // A slow disk: the file is there once the test says so.
            gate.recv().ok();
        }
        fixture(file)
    };
    let mut c = FontCollection::from_fonts_xml(FONTS_XML, None, load).expect("collection");
    let (ready, notified) = mpsc::channel();
    // The worker keeps the file it read last until the test ends: tests that count reads
    // do not depend on the next scan coming within RECENT_HOLD.
    c.read_in_background_holding(
        move || {
            let _ = ready.send(());
        },
        Duration::from_secs(3600),
    )
    .expect("the worker starts");
    (TextPainter::with_collection(c), reads, notified)
}

/// Lays `text` out until no font is pending and returns its glyphs and how many round trips
/// that took. A round trip is one layout and every answer to what it asked: the next layout
/// starts only when nothing is owed, so the count does not depend on how the worker's answers
/// were spread over polls.
fn settle(
    p: &mut TextPainter,
    notified: &mpsc::Receiver<()>,
    text: &str,
) -> (Vec<(u32, u16)>, usize) {
    let mut rounds = 0;
    loop {
        let glyphs = glyph_fonts(p, text);
        if !p.fonts_pending() {
            return (glyphs, rounds);
        }
        // One notification per answer, and a poll takes every answer in so far: while an
        // answer is owed its notification is still to come (or already queued).
        while p.fonts_pending() {
            notified
                .recv_timeout(std::time::Duration::from_secs(30))
                .expect("the worker answers");
            p.poll_fonts();
        }
        rounds += 1;
    }
}

#[test]
fn slow_font_files_are_read_off_the_ui_thread() {
    let (gate, gate_rx) = mpsc::channel();
    let (mut p, reads, notified) = background_painter(Some(gate_rx));
    // Laid out at once: the Japanese waits for its font as the primary font's .notdef,
    // while the CJK file is still being "read".
    let glyphs = glyph_fonts(&mut p, "a日");
    assert_eq!(glyphs.len(), 2);
    assert!(glyphs[0].1 != 0);
    assert_eq!(glyphs[1], (0, 0));
    assert!(p.fonts_pending());
    assert!(!p.poll_fonts(), "no answer yet");
    // Asking again does not ask the worker twice.
    glyph_fonts(&mut p, "日本");
    // The file arrives: the worker says so, and the next layout uses the font.
    gate.send(()).expect("gate");
    notified
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("the worker answers");
    assert!(p.poll_fonts());
    assert!(!p.fonts_pending());
    let glyphs = glyph_fonts(&mut p, "a日");
    let cjk = cjk_id(p.fonts());
    assert_eq!(glyphs[1].0, cjk);
    assert!(glyphs[1].1 != 0);
    assert!(!p.poll_fonts(), "nothing more to take");
    // Only the primary font was read on the UI thread, and the CJK file once, by the worker.
    let log = reads.lock().expect("log").clone();
    assert_eq!(
        log,
        vec![
            (PRIMARY_FILE.to_owned(), false),
            (CJK_FILE.to_owned(), true)
        ]
    );
}

#[test]
fn sensitive_text_never_reaches_the_font_worker() {
    let (mut p, reads, notified) = background_painter(None);
    let secret = TextStyle {
        sensitive: true,
        ..TextStyle::default()
    };
    let glyphs = |p: &mut TextPainter| -> Vec<(u32, u16)> {
        let l = p.layout("a日", &secret, None);
        l.lines[0].glyphs.iter().map(|g| (g.font, g.id)).collect()
    };
    let mut rounds = 0;
    while {
        glyphs(&mut p);
        p.fonts_pending()
    } {
        loop {
            notified
                .recv_timeout(std::time::Duration::from_secs(30))
                .expect("the worker answers");
            if p.poll_fonts() {
                break;
            }
        }
        rounds += 1;
    }
    // One probe of the CJK file's faces together (the zh-Hans and zh-Hant ones the fixture
    // file lacks, ja and ko), then the ja face's bytes from the file the worker still
    // holds: the file is read once. The same font in the end.
    assert_eq!(rounds, 2);
    let cjk_reads = reads
        .lock()
        .expect("log")
        .iter()
        .filter(|r| r.0 == CJK_FILE)
        .count();
    assert_eq!(cjk_reads, 1);
    let got = glyphs(&mut p);
    let cjk = cjk_id(p.fonts());
    assert_eq!(got[1].0, cjk);
    assert!(got[1].1 != 0);
    let asked = &p.fonts().asked;
    assert!(!asked.is_empty());
    assert!(asked.iter().all(String::is_empty), "{asked:?}");
    // Text that is not sensitive does say what it needs.
    glyph_fonts(&mut p, "\u{628}");
    assert!(p.fonts().asked.iter().any(|n| n == "\u{628}"));
}

#[test]
fn sensitive_lookups_read_what_inline_lookups_read() {
    // "★" has no script hint: an inline lookup reads the chain up to the CJK font and
    // stops there; a sensitive one, which cannot tell the worker what it needs, still
    // reads no further.
    let (fonts, inline_reads) = fixture_collection(None);
    glyph_fonts(&mut TextPainter::with_collection(fonts), "\u{2605}");
    let (mut p, reads, notified) = background_painter(None);
    let secret = TextStyle {
        sensitive: true,
        ..TextStyle::default()
    };
    loop {
        p.layout("\u{2605}", &secret, None);
        if !p.fonts_pending() {
            break;
        }
        loop {
            notified
                .recv_timeout(std::time::Duration::from_secs(30))
                .expect("the worker answers");
            if p.poll_fonts() {
                break;
            }
        }
    }
    let mut files: Vec<String> = reads
        .lock()
        .expect("log")
        .iter()
        .map(|r| r.0.clone())
        .collect();
    let mut inline: Vec<String> = inline_reads.lock().expect("log").clone();
    files.sort();
    files.dedup();
    inline.sort();
    inline.dedup();
    assert_eq!(files, inline);
}

#[test]
fn background_reads_give_the_fonts_inline_reads_give() {
    let text = "Network 日本語 \u{1F600}\u{628}e\u{301}\u{2605} ok";
    let (fonts, inline_reads) = fixture_collection(None);
    let want = glyph_fonts(&mut TextPainter::with_collection(fonts), text);
    let (mut p, reads, notified) = background_painter(None);
    let (got, rounds) = settle(&mut p, &notified, text);
    assert_eq!(got, want);
    // A round trip answers every lookup that waited in one scan each, not one file at a
    // time.
    // With every answer in before the next layout, the count is the code's, not the
    // scheduler's.
    assert!(rounds <= 3, "{rounds} rounds");
    let mut files: Vec<String> = reads
        .lock()
        .expect("log")
        .iter()
        .map(|r| r.0.clone())
        .collect();
    let mut inline: Vec<String> = inline_reads.lock().expect("log").clone();
    files.sort();
    files.dedup();
    inline.sort();
    inline.dedup();
    assert_eq!(files, inline, "the same files");
    // A character no font has: answered already, and never asked again.
    let (glyphs, rounds) = settle(&mut p, &notified, "\u{10FFFD}");
    assert_eq!((glyphs, rounds), (vec![(0, 0)], 0));
}

#[test]
fn neutrals_next_to_emoji_take_the_text_font() {
    // The emoji font has a space too, but spaces and punctuation around an emoji stay with
    // the text on either side.
    let mut c =
        crate::test_support::emoji_collection(&crate::test_support::emoji_xml(&["color.ttf"]));
    let text = "Hi \u{1F600} there!";
    let runs = c.itemise(text);
    let emoji = "Hi ".len().."Hi \u{1F600}".len();
    assert_eq!(
        runs,
        vec![
            (0..emoji.start, 0),
            (emoji.clone(), 1),
            (emoji.end..text.len(), 0)
        ]
    );
    // After an emoji at the start, a neutral takes the font of the text after it.
    let lead = "\u{1F600}, ok";
    assert_eq!(c.itemise(lead), vec![(0..4, 1), (4..lead.len(), 0)]);
    // Between two emoji with no text at all, the space stays in the emoji run.
    let only = "\u{1F600} \u{1F44D}";
    assert_eq!(c.itemise(only), vec![(0..only.len(), 1)]);
}

#[test]
fn emoji_font_covers_sequences_and_flags() {
    // An emoji font that has the glyphs (not the Latin stand-in): every emoji cluster,
    // including a ZWJ family, a flag and a skin tone, goes to it whole.
    let mut c =
        crate::test_support::emoji_collection(&crate::test_support::emoji_xml(&["color.ttf"]));
    let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
    let flag = "\u{1F1E9}\u{1F1EA}";
    let thumbs = "\u{1F44D}\u{1F3FB}";
    for cluster in [family, flag, thumbs, "\u{1F389}"] {
        let text = format!("a{cluster}b");
        assert_eq!(
            c.itemise(&text),
            vec![
                (0..1, 0),
                (1..1 + cluster.len(), 1),
                (1 + cluster.len()..text.len(), 0)
            ],
            "{cluster:?}"
        );
    }
    let mut p = TextPainter::with_collection(c);
    let glyphs = glyph_fonts(&mut p, family);
    assert!(glyphs.iter().all(|&(f, _)| f == 1), "{glyphs:?}");
    assert!(glyphs.iter().filter(|&&(_, id)| id != 0).count() >= 3);
}

#[test]
fn emoji_prefers_a_color_font_over_an_unpaintable_one() {
    // A COLR font whose table cannot be painted is passed over for a later color (CBDT or
    // sbix) family, and its file is let go.
    let xml = crate::test_support::emoji_xml(&["colrv1.ttf", "color.ttf"]);
    let mut c = crate::test_support::emoji_collection(&xml);
    assert_eq!(c.itemise("\u{1F600}"), vec![(0..4, 2)]);
    assert!(
        !c.slots[1].is_loaded(),
        "the unpaintable font's bytes are dropped"
    );
    assert!(c.slots[2].is_loaded());
    assert_eq!(c.itemise("x\u{1F44D}"), vec![(0..1, 0), (1..5, 2)]);
    // With only that font it is used: its outlines draw in one color.
    let mut c =
        crate::test_support::emoji_collection(&crate::test_support::emoji_xml(&["colrv1.ttf"]));
    assert_eq!(c.itemise("\u{1F600}"), vec![(0..4, 1)]);
}

#[test]
fn emoji_use_a_colrv1_font_listed_first() {
    // Android 13 and later list the COLRv1 Noto Color Emoji before the CBDT one. It is
    // painted in color now, so it wins and the CBDT file is never read.
    let noto = crate::test_support::NOTO_COLRV1;
    let xml = crate::test_support::emoji_xml(&[noto, "color.ttf"]);
    let mut c = crate::test_support::emoji_collection(&xml);
    assert_eq!(c.itemise("\u{1F600}"), vec![(0..4, 1)]);
    assert_eq!(c.itemise("x\u{1F44D}\u{1F3FD}"), vec![(0..1, 0), (1..9, 1)]);
    assert!(c.slots[1].is_loaded() && !c.slots[2].is_loaded());
    // An emoji it lacks still goes to the next family.
    assert_eq!(c.itemise("\u{1F1E9}\u{1F1EA}"), vec![(0..8, 2)]);
}

/// Sends once when it drops: kept in a thread-local, it drops as its thread ends, after the
/// thread's result (where an uncaught panic's payload is left) has dropped.
struct ThreadEnded(mpsc::Sender<()>);

impl Drop for ThreadEnded {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

thread_local! {
    static ENDED: std::cell::RefCell<Option<ThreadEnded>> = const { std::cell::RefCell::new(None) };
}

#[test]
fn a_loader_panic_whose_payload_panics_on_drop_ends_the_worker_without_an_abort() {
    let ui = std::thread::current().id();
    let (ended, worker_ended) = mpsc::channel();
    let (_, mut fixture) = crate::test_support::fixture_loader();
    let load = move |file: &str| {
        if std::thread::current().id() == ui {
            return fixture(file);
        }
        let ended = ThreadEnded(ended.clone());
        ENDED.with(|slot| *slot.borrow_mut() = Some(ended));
        std::panic::panic_any(Bomb::new())
    };
    let mut c = FontCollection::from_fonts_xml(FONTS_XML, None, load).expect("collection");
    c.read_in_background(|| {}).expect("the worker starts");
    let mut p = TextPainter::with_collection(c);
    glyph_fonts(&mut p, "a日");
    // Left uncaught, the payload drops with the thread's result and aborts the process before
    // the thread's locals drop.
    worker_ended
        .recv_timeout(Duration::from_secs(30))
        .expect("the worker ends, and the process lives on");
    assert!(p.poll_fonts(), "the worker's end is seen");
    assert!(!p.fonts_pending(), "what it owed counts as missing");
}

#[test]
fn a_released_retired_font_is_not_read_again() {
    use crate::test_support::{full_bytes, latin_bytes};
    let xml = "<familyset><family name=\"sans-serif\"><font>p.ttf</font></family>\
               <family><font>a.ttf</font></family></familyset>";
    let mut c = FontCollection::from_fonts_xml(xml, None, |file| match file {
        "p.ttf" => Some(latin_bytes()),
        _ => Some(full_bytes()),
    })
    .expect("collection");
    assert_eq!(c.itemise("\u{65E5}"), vec![(0..3, 1)]);
    c.font(1).expect("a.ttf is loaded").retire_by_panic();
    let parses = crate::font::parses();
    c.slots[1].release();
    assert!(matches!(c.slots[1].state, State::Missing));
    // No font left has it: the primary font draws .notdef, and a.ttf is not opened again.
    assert_eq!(c.itemise("\u{65E5}"), vec![(0..3, 0)]);
    assert_eq!(
        crate::font::parses(),
        parses,
        "a retired font was read again"
    );
}

#[test]
fn a_panic_while_reading_coverage_retires_the_font() {
    let font = latin_font();
    crate::font::panic_on_call(0);
    assert_eq!(Coverage::of(&font).0, []);
    assert!(font.is_retired());
    // A retired font covers nothing and is not read again.
    let parses = crate::font::parses();
    assert_eq!(Coverage::of(&font).0, []);
    assert_eq!(crate::font::parses(), parses);
}

/// The runs of [`FontCollection::itemise_after`] as (range, font, script).
fn runs_with_scripts(
    c: &mut FontCollection,
    text: &str,
    carry: Carry,
) -> (Vec<(Range<usize>, u32, harfrust::Script)>, Carry) {
    let (runs, after) = c.itemise_after(text, carry);
    let runs = runs
        .into_iter()
        .map(|r| (r.range, r.font, r.script))
        .collect();
    (runs, after)
}

#[test]
fn one_font_splits_its_run_by_script() {
    use harfrust::Script;
    let font = Font::from_bytes(crate::test_support::full_bytes(), 0).expect("M+ 1p parses");
    let mut c = FontCollection::single(font);
    let (runs, after) = runs_with_scripts(&mut c, "Hello мир", Carry::default());
    assert_eq!(
        runs,
        vec![(0..6, 0, Script::LATIN), (6..12, 0, Script::CYRILLIC)]
    );
    assert_eq!(after.script, Some(Script::CYRILLIC));
    // Common text after a chunk cut takes the script the carry hands on.
    let (runs, after) = runs_with_scripts(&mut c, "42!", after);
    assert_eq!(runs, vec![(0..3, 0, Script::CYRILLIC)]);
    assert_eq!(after.script, Some(Script::CYRILLIC));
}

#[test]
fn runs_split_where_font_or_script_changes() {
    use harfrust::Script;
    let (mut c, _) = fixture_collection(None);
    let cjk = cjk_id(&c);
    // The space after the kana stays in the CJK font's run, with the kana's script.
    let text = "日本の text";
    let (runs, after) = runs_with_scripts(&mut c, text, Carry::default());
    assert_eq!(
        runs,
        vec![
            (0..6, cjk, Script::HAN),
            (6..10, cjk, Script::HIRAGANA),
            (10..14, 0, Script::LATIN),
        ]
    );
    assert_eq!(after.script, Some(Script::LATIN));
    // The runs cover the text in order: the font runs of `itemise` are their union.
    assert_eq!(c.itemise(text), vec![(0..10, cjk), (10..14, 0)]);
}

/// A wiped carry is an empty one. Whether the bytes under a `None` are zero cannot be read
/// without `unsafe`; the free-spy binary `framebind-test/tests/text_wipe.rs` guards that a
/// cache entry leaves no stale payload.
#[test]
fn a_wiped_carry_is_empty() {
    let mut carry = Carry {
        text: Some(3),
        any: Some(4),
        script: Some(harfrust::Script::LATIN),
    };
    carry.wipe();
    assert_eq!(carry, Carry::default());
}
