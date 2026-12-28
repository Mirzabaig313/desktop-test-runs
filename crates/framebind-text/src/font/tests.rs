use super::*;
use framebind_render::testing;
use std::cell::Cell;
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[test]
fn color_formats_are_detected_from_the_tables() {
    use crate::test_support::{emoji_font_bytes, latin_bytes, with_table};
    let format = |bytes: Vec<u8>| Font::from_bytes(bytes, 0).expect("font").color_format();
    assert_eq!(format(latin_bytes()), ColorFormat::Mono);
    assert_eq!(format(emoji_font_bytes(true)), ColorFormat::Bitmap);
    assert_eq!(format(emoji_font_bytes(false)), ColorFormat::UnreadableColr);
    // Version 0 counts as colour only with a palette.
    let colr_v0 = [0u8; 14];
    let v0 = with_table(&latin_bytes(), b"COLR", &colr_v0);
    assert_eq!(format(v0.clone()), ColorFormat::UnreadableColr);
    let cpal = [0u8; 12];
    assert_eq!(format(with_table(&v0, b"CPAL", &cpal)), ColorFormat::Layers);
    let both = with_table(&emoji_font_bytes(false), b"sbix", &[0u8; 8]);
    assert_eq!(format(both), ColorFormat::Bitmap);
    assert_eq!(
        format(crate::test_support::colr_font_bytes(1)),
        ColorFormat::Layers
    );
    assert_eq!(
        format(crate::test_support::colr_font_bytes(0)),
        ColorFormat::Layers
    );
    assert_eq!(
        format(crate::test_support::noto_colrv1_bytes()),
        ColorFormat::ColrV1
    );
    let cpal = crate::test_support::cpal_table(&[[255, 0, 0, 255]]);
    let colr = crate::test_support::colr_v1_list_table(&[]);
    let colr_v1 = with_table(&latin_bytes(), b"COLR", &colr);
    assert_eq!(
        format(with_table(&colr_v1, b"CPAL", &cpal)),
        ColorFormat::ColrV1
    );
    assert_eq!(format(colr_v1), ColorFormat::UnreadableColr, "no palette");
    let truncated = with_table(&latin_bytes(), b"COLR", &[0]);
    assert_eq!(format(truncated.clone()), ColorFormat::UnreadableColr);
    assert_eq!(
        format(with_table(&truncated, b"CPAL", &cpal)),
        ColorFormat::UnreadableColr
    );
    assert!(ColorFormat::Bitmap.has_color() && ColorFormat::Layers.has_color());
    assert!(ColorFormat::ColrV1.has_color());
    assert!(!ColorFormat::UnreadableColr.has_color() && !ColorFormat::Mono.has_color());
}

/// The Latin fixture with a version 1 `COLR` that fills "O" with palette colour 0, and a one-colour
/// `CPAL`, patched by `colr` and `cpal`.
pub(super) fn colr_v1_font(colr: &dyn Fn(&mut Vec<u8>), cpal: &dyn Fn(&mut Vec<u8>)) -> Vec<u8> {
    use crate::test_support::{
        SOLID, colr_v1_list_table, cpal_table, glyph_over, latin_bytes, latin_glyph, with_table,
    };
    let mut colr_table = colr_v1_list_table(&[(latin_glyph('O'), 10)]);
    colr_table.extend(glyph_over(&SOLID));
    colr(&mut colr_table);
    let mut cpal_table = cpal_table(&[[255, 0, 0, 255]]);
    cpal(&mut cpal_table);
    with_table(
        &with_table(&latin_bytes(), b"COLR", &colr_table),
        b"CPAL",
        &cpal_table,
    )
}

/// "O" at 32 px, as a font of `format` draws it.
fn draw_o(font: &Font, format: ColorFormat) -> Option<crate::raster::Raster> {
    use crate::raster::{RasterScratch, rasterise};
    let o = crate::test_support::latin_glyph('O');
    let request = crate::test_support::request_at_32px(o, crate::weight::REGULAR, format);
    let look = crate::weight::Raster::default();
    rasterise(font, &mut RasterScratch::default(), &request, &look)
}

/// Six unusual `COLR` and `CPAL` tables that read-fonts reads, and what "O" draws from each:
/// `colour`, or `outline` where its paint or palette does not read.
pub(super) fn colr_v1_table_cases() -> [(&'static str, Vec<u8>, &'static str); 6] {
    let past = |t: &mut Vec<u8>, field: usize| {
        let at = t.len() as u32 + 64;
        t[field..field + 4].copy_from_slice(&at.to_be_bytes());
    };
    let keep = |_: &mut Vec<u8>| {};
    [
        (
            "CPAL version 2",
            colr_v1_font(&keep, &|t| t[1] = 2),
            "colour",
        ),
        (
            "no palettes",
            colr_v1_font(&keep, &|t| t[4..6].copy_from_slice(&[0, 0])),
            "outline",
        ),
        (
            "palette indices past the table",
            colr_v1_font(&keep, &|t| {
                t[4..6].copy_from_slice(&1000u16.to_be_bytes());
            }),
            "outline",
        ),
        (
            "colour records past the table",
            colr_v1_font(&keep, &|t| past(t, 8)),
            "outline",
        ),
        (
            "delta set index map past the table",
            colr_v1_font(&|t| past(t, 26), &keep),
            "colour",
        ),
        (
            "variation store past the table",
            colr_v1_font(&|t| past(t, 30), &keep),
            "colour",
        ),
    ]
}

#[test]
fn colr_v1_tables_read_fonts_reads_are_painted() {
    let keep = |_: &mut Vec<u8>| {};
    for (what, bytes, expected) in colr_v1_table_cases() {
        let font = Font::from_bytes(bytes, 0).expect("font");
        assert_eq!(font.color_format(), ColorFormat::ColrV1, "{what}");
        let kind = match draw_o(&font, ColorFormat::ColrV1) {
            Some(crate::raster::Raster::Color(b)) if b.w > 0 => "colour",
            Some(crate::raster::Raster::Grey(b)) if b.w > 0 => "outline",
            _ => "nothing",
        };
        assert_eq!(kind, expected, "{what}");
        assert!(!font.is_retired(), "{what}");
    }
    let font = Font::from_bytes(colr_v1_font(&keep, &keep), 0).expect("font");
    assert!(matches!(
        draw_o(&font, ColorFormat::ColrV1),
        Some(crate::raster::Raster::Color(b)) if b.w > 0
    ));
}

/// Such a font does not open, so the rule is tested on the model directly.
#[test]
fn a_cut_maxp_makes_no_strike_font() {
    let mut bytes = crate::test_support::latin_bytes();
    let tables = usize::from(u16::from_be_bytes([bytes[4], bytes[5]]));
    let maxp = (0..tables)
        .map(|t| 12 + 16 * t)
        .find(|&at| &bytes[at..at + 4] == b"maxp")
        .expect("a maxp");
    // Its version only, without the glyph count.
    bytes[maxp + 12..maxp + 16].copy_from_slice(&4u32.to_be_bytes());
    let model = read_fonts::model::Font::new(bytes, 0).expect("a model");
    assert_eq!(color_format_of(&model), ColorFormat::Mono);
}

#[test]
fn a_colr_cut_short_is_unreadable() {
    use crate::test_support::{cpal_table, latin_bytes, with_table};
    // Version 0 with a cut header.
    let cpal = cpal_table(&[[255, 0, 0, 255]]);
    for len in [2, 13] {
        let colr = with_table(&latin_bytes(), b"COLR", &vec![0u8; len]);
        let font = Font::from_bytes(with_table(&colr, b"CPAL", &cpal), 0).expect("font");
        assert_eq!(
            font.color_format(),
            ColorFormat::UnreadableColr,
            "{len} bytes"
        );
    }
    // Version 1 cut after the version 0 header, and version 1 whose BaseGlyphList lies past the
    // table.
    let mut header_only = vec![0u8; 14];
    header_only[1] = 1;
    let mut list_past = crate::test_support::colr_v1_list_table(&[]);
    let past = list_past.len() as u32 + 16;
    list_past[14..18].copy_from_slice(&past.to_be_bytes());
    for (what, table) in [("header only", header_only), ("list past", list_past)] {
        let colr = with_table(&latin_bytes(), b"COLR", &table);
        let font = Font::from_bytes(with_table(&colr, b"CPAL", &cpal), 0).expect("font");
        assert_eq!(font.color_format(), ColorFormat::UnreadableColr, "{what}");
    }
}

#[test]
fn a_colour_format_panic_retires_the_font() {
    let font = Font::from_bytes(crate::test_support::emoji_font_bytes(true), 0).expect("font");
    probe::panic_on_call(0);
    assert_eq!(font.color_format(), ColorFormat::Mono);
    assert!(font.is_retired());
}

#[test]
fn a_pre_pass_panic_is_a_bad_font() {
    use crate::test_support::latin_bytes;
    panic_on_read();
    assert!(matches!(
        Font::from_bytes(latin_bytes(), 0),
        Err(TextError::BadFont)
    ));
    assert!(
        Font::from_bytes(latin_bytes(), 0).is_ok(),
        "the seam fires once"
    );
}

#[test]
fn tables_whose_counts_run_past_them_are_a_bad_font() {
    use crate::test_support::{colr_v1_list_table, cpal_table, latin_bytes, with_cmap, with_table};
    for format in [12, 13] {
        for count in [2, 1000, u32::MAX] {
            let bytes = with_cmap(&latin_bytes(), format, count, &[(0x41, 0x5A, 34)]);
            assert!(
                matches!(Font::from_bytes(bytes, 0), Err(TextError::BadFont)),
                "format {format} count {count}"
            );
        }
        let fine = with_cmap(&latin_bytes(), format, 1, &[(0x41, 0x5A, 34)]);
        assert!(Font::from_bytes(fine, 0).is_ok());
    }
    // The BaseGlyphList (6-byte records) and the LayerList (4-byte offsets).
    let cpal = cpal_table(&[[255, 0, 0, 255]]);
    let colr = |patch: &dyn Fn(&mut Vec<u8>)| {
        let mut t = colr_v1_list_table(&[(1, 0)]);
        patch(&mut t);
        let bytes = with_table(&with_table(&latin_bytes(), b"COLR", &t), b"CPAL", &cpal);
        Font::from_bytes(bytes, 0)
    };
    assert!(colr(&|_| {}).is_ok());
    let base_list = |t: &mut Vec<u8>| u32::from_be_bytes([t[14], t[15], t[16], t[17]]) as usize;
    for count in [2u32, u32::MAX] {
        let r = colr(&|t| {
            let at = base_list(t);
            t[at..at + 4].copy_from_slice(&count.to_be_bytes());
        });
        assert!(
            matches!(r, Err(TextError::BadFont)),
            "base glyph list {count}"
        );
        let r = colr(&|t| {
            let at = t.len() as u32;
            t[18..22].copy_from_slice(&at.to_be_bytes());
            t.extend(count.to_be_bytes());
        });
        assert!(matches!(r, Err(TextError::BadFont)), "layer list {count}");
        let r = colr(&|t| {
            // Format, then the count.
            let at = t.len() as u32;
            t[22..26].copy_from_slice(&at.to_be_bytes());
            t.push(1);
            t.extend(count.to_be_bytes());
        });
        assert!(matches!(r, Err(TextError::BadFont)), "clip list {count}");
    }
}

/// A font whose `cmap` is one format 14 subtable. The arguments are the counts it claims, and 1, 1,
/// 1 is well formed.
pub(super) fn font_with_cmap14(records: u32, ranges: u32, mappings: u32) -> Vec<u8> {
    let mut sub = Vec::new();
    sub.extend(14u16.to_be_bytes());
    // The record, then the Default UVS table, then the Non-Default one.
    let default_at = 10 + 11u32;
    let non_default_at = default_at + 4 + 4;
    sub.extend((non_default_at + 4 + 5).to_be_bytes());
    sub.extend(records.to_be_bytes());
    sub.extend(&0xFE00u32.to_be_bytes()[1..]);
    sub.extend(default_at.to_be_bytes());
    sub.extend(non_default_at.to_be_bytes());
    sub.extend(ranges.to_be_bytes());
    sub.extend(&0x41u32.to_be_bytes()[1..]);
    sub.push(0);
    sub.extend(mappings.to_be_bytes());
    sub.extend(&0x42u32.to_be_bytes()[1..]);
    sub.extend(34u16.to_be_bytes());
    let mut cmap = Vec::new();
    for half in [0u16, 1, 0, 5] {
        cmap.extend(half.to_be_bytes());
    }
    cmap.extend(12u32.to_be_bytes());
    cmap.extend(sub);
    crate::test_support::with_cmap_table(&crate::test_support::latin_bytes(), &cmap)
}

#[test]
fn format_14_counts_that_run_past_the_table_are_a_bad_font() {
    for count in [1000, 0x1F1F_271F, u32::MAX] {
        for (what, bytes) in [
            ("records", font_with_cmap14(count, 1, 1)),
            ("default ranges", font_with_cmap14(1, count, 1)),
            ("non-default mappings", font_with_cmap14(1, 1, count)),
        ] {
            assert!(
                matches!(Font::from_bytes(bytes, 0), Err(TextError::BadFont)),
                "{what} {count}"
            );
        }
    }
    assert!(Font::from_bytes(font_with_cmap14(1, 1, 1), 0).is_ok());
    assert!(Font::from_bytes(font_with_cmap14(1, 0, 0), 0).is_ok());
}

/// A `DMAP` table of `records` encoding records that all name one format 12 subtable, which claims
/// `groups` groups.
pub(super) fn font_with_dmap(records: u16, groups: u32) -> Vec<u8> {
    use crate::test_support::{cmap_format12, latin_bytes, with_table};
    let mut sub = cmap_format12(&[(0x100, 0x100, 3)]);
    sub[12..16].copy_from_slice(&groups.to_be_bytes());
    let mut dmap = Vec::new();
    dmap.extend(0u16.to_be_bytes());
    dmap.extend(records.to_be_bytes());
    let offset = 4 + 8 * u32::from(records);
    for _ in 0..records {
        for half in [3u16, 1] {
            dmap.extend(half.to_be_bytes());
        }
        dmap.extend(offset.to_be_bytes());
    }
    dmap.extend(sub);
    with_table(&latin_bytes(), b"DMAP", &dmap)
}

#[test]
fn a_dmap_is_held_to_the_cmap_bounds() {
    for records in [1, 64] {
        assert!(
            Font::from_bytes(font_with_dmap(records, 1), 0).is_ok(),
            "{records}"
        );
    }
    for records in [65, 2_000, u16::MAX] {
        assert!(
            matches!(
                Font::from_bytes(font_with_dmap(records, 1), 0),
                Err(TextError::BadFont)
            ),
            "{records} records"
        );
    }
    for groups in [1000, u32::MAX] {
        assert!(
            matches!(
                Font::from_bytes(font_with_dmap(1, groups), 0),
                Err(TextError::BadFont)
            ),
            "{groups} groups"
        );
    }
    // More than `MAX_TABLES_PER_TAG`.
    let one = font_with_dmap(1, 1);
    assert!(Font::from_bytes(with_repeated_record(&one, b"DMAP", 3), 0).is_ok());
    assert!(matches!(
        Font::from_bytes(with_repeated_record(&one, b"DMAP", 4), 0),
        Err(TextError::BadFont)
    ));
}

/// A font with one lookup in `table`: a `GSUB` substitution by +1 under `ccmp`, or a `GPOS` advance
/// of +100 under `kern`. Its coverage is the range `start` to `end`, malformed when `end` is below
/// `start`.
pub(super) fn font_with_range(table: &[u8; 4], start: u16, end: u16) -> Vec<u8> {
    font_with_lookup(table, start, end, 1)
}

/// [`font_with_range`] whose `GSUB` lookup adds `delta` to the glyph id.
pub(super) fn font_with_lookup(table: &[u8; 4], start: u16, end: u16, delta: i16) -> Vec<u8> {
    let gsub = table == b"GSUB";
    let feature = if gsub { b"ccmp" } else { b"kern" };
    let mut scripts = 1u16.to_be_bytes().to_vec();
    // One script, DFLT, with a default language system, no required feature and the one feature.
    scripts.extend(b"DFLT");
    for half in [8u16, 4, 0, 0, 0xFFFF, 1, 0] {
        scripts.extend(half.to_be_bytes());
    }
    let mut features = 1u16.to_be_bytes().to_vec();
    features.extend(feature);
    // No parameters, one lookup, lookup 0.
    for half in [8u16, 0, 1, 0] {
        features.extend(half.to_be_bytes());
    }
    let (scripts_at, features_at) = (10u16, 10 + scripts.len() as u16);
    let lookups_at = features_at + features.len() as u16;
    let mut lookups = Vec::new();
    for half in [1u16, 0, scripts_at, features_at, lookups_at] {
        lookups.extend(half.to_be_bytes());
    }
    lookups.extend(&scripts);
    lookups.extend(&features);
    // One lookup of type 1, no flags, one subtable.
    for half in [1u16, 4, 1, 0, 1, 8] {
        lookups.extend(half.to_be_bytes());
    }
    // The subtable in format 1, with a glyph delta or an x advance. The coverage in format 2, one
    // range.
    let subtable: [u16; 4] = if gsub {
        [1, 6, delta as u16, 0]
    } else {
        [1, 8, 4, 100]
    };
    let used = if gsub { 3 } else { 4 };
    for half in &subtable[..used] {
        lookups.extend(half.to_be_bytes());
    }
    for half in [2u16, 1, start, end, 0] {
        lookups.extend(half.to_be_bytes());
    }
    // The fixture has this table already, and `with_table` would add a second record.
    use crate::raster::png::tests::fonts::{font_of, tables};
    let mut all = tables(&crate::test_support::latin_bytes());
    all.retain(|t| &t.0 != table);
    all.push((*table, lookups));
    font_of(all)
}

/// A backwards range covers nothing. A well-formed range over "N" changes what is shaped, which
/// shows that the lookup is applied.
#[test]
fn a_backwards_coverage_range_is_harmless() {
    let text = "Network";
    let n = crate::test_support::latin_glyph('N');
    let shaped = |table: &[u8; 4], start, end| {
        let font = Font::from_bytes(font_with_range(table, start, end), 0)
            .unwrap_or_else(|e| panic!("{table:?} range {start}..={end}: {e}"));
        let glyphs = crate::shape::shape(&font, text, 24.0);
        assert!(!font.is_retired(), "{table:?} range {start}..={end}");
        glyphs
    };
    for table in [b"GSUB", b"GPOS"] {
        let nothing = shaped(table, 60_000, 60_000);
        assert_ne!(
            shaped(table, n, n),
            nothing,
            "{table:?}: the lookup is applied"
        );
        for (start, end) in [(1000, 0), (1, 0), (0x8000, 0x7FFF), (n, n - 1)] {
            assert!(
                shaped(table, start, end) == nothing,
                "{table:?} range {start}..={end}"
            );
        }
        assert!(Font::from_bytes(font_with_range(table, 0, 1000), 0).is_ok());
    }
}

/// The Latin fixture with a `wght` axis and `table` as its `tag` table.
fn variable_with(tag: &[u8; 4], table: &[u8]) -> Vec<u8> {
    use crate::test_support::{fvar_table, latin_bytes, with_table};
    let fvar = with_table(&latin_bytes(), b"fvar", &fvar_table(100, 400, 900));
    with_table(&fvar, tag, table)
}

/// An `MVAR` that moves the underline by the store's first delta.
fn mvar_with(store: &[u8]) -> Vec<u8> {
    let mut t = Vec::new();
    t.extend(0x0001_0000u32.to_be_bytes());
    for v in [0u16, 8, 1, 20] {
        t.extend(v.to_be_bytes());
    }
    t.extend(b"undo");
    t.extend([0u8; 4]);
    t.extend(store);
    t
}

/// Five variation stores past the spec, each in a face that reads it. Row lengths and region
/// indexes must fit `u16`, coordinates -1..=1.
pub(super) fn variation_stores_past_the_spec() -> [(&'static str, Vec<u8>); 5] {
    use crate::test_support::{hvar_table, item_variation_store, latin_num_glyphs};
    let n = latin_num_glyphs();
    let up = (0, 0x4000, 0x4000);
    let doubled = item_variation_store(1, up, n, 0xC000, &[0; 0x4000], &[]);
    let summed = item_variation_store(1, up, n, 0x7FFF, &[0; 0x8001], &[]);
    let indexed = item_variation_store(2, up, n, 0, &[0xFFFF], &[0]);
    let region = item_variation_store(1, (-32768, -32768, 0), n, 1, &[0], &[0, 1]);
    [
        (
            "long words doubled",
            variable_with(b"HVAR", &hvar_table(&doubled)),
        ),
        (
            "words plus bytes",
            variable_with(b"HVAR", &hvar_table(&summed)),
        ),
        (
            "region index",
            variable_with(b"HVAR", &hvar_table(&indexed)),
        ),
        (
            "region record",
            variable_with(b"HVAR", &hvar_table(&region)),
        ),
        ("metrics", variable_with(b"MVAR", &mvar_with(&doubled))),
    ]
}

#[test]
fn variation_stores_past_the_spec_are_refused() {
    use crate::test_support::{item_variation_store, latin_num_glyphs, variable_latin_bytes};
    for (what, bytes) in variation_stores_past_the_spec() {
        let font = Font::from_bytes(bytes, 0);
        if let Ok(font) = &font {
            for w in [100, 400, 700] {
                let config = crate::shape::ShapeConfig::paragraph(32.0, w, false);
                let mut shaper = crate::shape::Shaper::new();
                crate::shape::shape_run(&mut shaper, font, 0, "Network", config);
            }
        }
        assert!(matches!(font, Err(TextError::BadFont)), "{what}");
    }
    assert!(Font::from_bytes(variable_latin_bytes(), 0).is_ok());
    let fine = item_variation_store(1, (0, 0x4000, 0x4000), latin_num_glyphs(), 1, &[0], &[0, 1]);
    assert!(Font::from_bytes(variable_with(b"MVAR", &mvar_with(&fine)), 0).is_ok());
}

#[test]
fn aliased_variation_data_is_checked_in_linear_time() {
    use crate::test_support::{fvar_table, hvar_table, latin_bytes, with_table};
    // A hostile store: 65,535 data offsets over 65,000 regions, naming subtables of 65,535 region
    // indexes. Read once per offset, that is 4.3 billion reads.
    let (offsets, regions, indexes) = (65_535u32, 65_000u32, 65_535u32);
    let regions_at = 8 + 4 * offsets;
    let data_at = regions_at + 4 + 6 * regions;
    // `starts(i)` is the i-th offset, relative to the subtable.
    let store = |starts: &dyn Fn(u32) -> u32| {
        let mut store = Vec::new();
        store.extend(1u16.to_be_bytes());
        store.extend(regions_at.to_be_bytes());
        store.extend((offsets as u16).to_be_bytes());
        for i in 0..offsets {
            store.extend((data_at + starts(i)).to_be_bytes());
        }
        store.extend(1u16.to_be_bytes());
        store.extend((regions as u16).to_be_bytes());
        for _ in 0..regions {
            for v in [0u16, 0x4000, 0x4000] {
                store.extend(v.to_be_bytes());
            }
        }
        // No items, no word deltas, every index naming region 0.
        for v in [0u16, 0, indexes as u16] {
            store.extend(v.to_be_bytes());
        }
        store.extend(vec![0u8; 2 * indexes as usize]);
        store
    };
    let load = |store: &[u8]| {
        let fvar = with_table(&latin_bytes(), b"fvar", &fvar_table(100, 400, 900));
        INDEX_READS.with(|r| r.set(0));
        let font = Font::from_bytes(with_table(&fvar, b"HVAR", &hvar_table(store)), 0);
        (font, INDEX_READS.with(Cell::get))
    };

    // Font compilers merge identical subtables, so every offset may name one.
    let (font, reads) = load(&store(&|_| 0));
    assert!(font.is_ok());
    assert_eq!(reads, u64::from(indexes));

    let overlapping = store(&|i| 2 * (i % 2));
    let (font, reads) = load(&overlapping);
    assert!(matches!(font, Err(TextError::BadFont)));
    assert!(
        reads <= overlapping.len() as u64 / 2,
        "{reads} index reads for a {} byte store",
        overlapping.len()
    );
}

/// A version 2.1 collection of one face. Its first offset list names `legacy`, its extended list
/// `extended`.
pub(super) fn collection_21(legacy: &[u8], extended: &[u8]) -> Vec<u8> {
    // Tag, version, one face and its offset, the three DSIG fields, then the extended list's count
    // and one offset.
    let header = 36usize;
    let legacy_at = header;
    let extended_at = legacy_at + legacy.len().next_multiple_of(4);
    let mut out = Vec::new();
    out.extend(b"ttcf");
    out.extend(0x0002_0001u32.to_be_bytes());
    out.extend(1u32.to_be_bytes());
    out.extend((legacy_at as u32).to_be_bytes());
    out.extend([0u8; 12]);
    out.extend(1u32.to_be_bytes());
    out.extend((extended_at as u32).to_be_bytes());
    for (at, font) in [(legacy_at, legacy), (extended_at, extended)] {
        let mut font = font.to_vec();
        let tables = usize::from(u16::from_be_bytes([font[4], font[5]]));
        for t in 0..tables {
            let rec = 12 + 16 * t + 8;
            let offset = u32::from_be_bytes(font[rec..rec + 4].try_into().expect("4 bytes"));
            font[rec..rec + 4].copy_from_slice(&(offset + at as u32).to_be_bytes());
        }
        out.resize(at, 0);
        out.extend(font);
    }
    out
}

/// The Latin fixture with a `wght` axis, a sound `HVAR` table, and one whose rows overflow `u16`.
pub(super) fn fvar_and_two_hvars() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    use crate::test_support::{
        fvar_table, hvar_table, item_variation_store, latin_bytes, latin_num_glyphs, with_table,
    };
    let n = latin_num_glyphs();
    let up = (0, 0x4000, 0x4000);
    let fine = hvar_table(&item_variation_store(1, up, n, 0, &[0], &[0]));
    let bad = hvar_table(&item_variation_store(1, up, n, 0xC000, &[0; 0x4000], &[]));
    let fvar = with_table(&latin_bytes(), b"fvar", &fvar_table(100, 400, 900));
    (fvar, fine, bad)
}

#[test]
fn every_record_of_a_tag_is_checked() {
    use crate::test_support::with_table;
    let (fvar, fine, bad) = fvar_and_two_hvars();
    // Readers differ in which of two records they take, so each is checked.
    for (first, second) in [(&fine, &bad), (&bad, &fine)] {
        let both = with_table(&with_table(&fvar, b"HVAR", first), b"HVAR", second);
        assert!(
            matches!(Font::from_bytes(both, 0), Err(TextError::BadFont)),
            "two HVAR records"
        );
    }
}

/// `font` with `copies` more records of `tag`, all naming the same bytes.
pub(super) fn with_repeated_record(font: &[u8], tag: &[u8; 4], copies: usize) -> Vec<u8> {
    let tables = usize::from(u16::from_be_bytes([font[4], font[5]]));
    let mut out = font[..12].to_vec();
    let count = u16::try_from(tables + copies).expect("records fit");
    out[4..6].copy_from_slice(&count.to_be_bytes());
    let shift = (16 * copies) as u32;
    let mut records = Vec::new();
    for t in 0..tables {
        let at = 12 + 16 * t;
        let record = font[at..at + 16].to_vec();
        let repeats = if &font[at..at + 4] == tag { copies } else { 0 };
        records.extend(std::iter::repeat_n(record, repeats + 1));
    }
    for mut record in records {
        let offset = u32::from_be_bytes(record[8..12].try_into().expect("4 bytes")) + shift;
        record[8..12].copy_from_slice(&offset.to_be_bytes());
        out.extend(record);
    }
    out.extend(&font[12 + 16 * tables..]);
    out
}

#[test]
fn many_records_of_a_tag_are_refused_unread() {
    use crate::test_support::with_table;
    let (fvar, fine, _) = fvar_and_two_hvars();
    let one = with_table(&fvar, b"HVAR", &fine);
    INDEX_READS.with(|r| r.set(0));
    assert!(Font::from_bytes(with_repeated_record(&one, b"HVAR", 3), 0).is_ok());
    assert_eq!(INDEX_READS.with(Cell::get), 4, "one index read per record");
    INDEX_READS.with(|r| r.set(0));
    for copies in [4, 65_000] {
        let many = with_repeated_record(&one, b"HVAR", copies);
        assert!(
            matches!(Font::from_bytes(many, 0), Err(TextError::BadFont)),
            "{copies} more records"
        );
    }
    assert_eq!(INDEX_READS.with(Cell::get), 0);
}

pub(super) fn collection_21_shared(face: &[u8]) -> Vec<u8> {
    let mut bytes = collection_21(face, face);
    let first = bytes[12..16].to_vec();
    bytes[32..36].copy_from_slice(&first);
    bytes
}

#[test]
fn a_collection_loads_its_extended_list_face() {
    use crate::test_support::with_table;
    let (fvar, fine, bad) = fvar_and_two_hvars();
    let clean = with_table(&fvar, b"HVAR", &fine);
    let hostile = with_table(&fvar, b"HVAR", &bad);
    assert!(Font::from_bytes(collection_21_shared(&clean), 0).is_ok());
    assert!(matches!(
        Font::from_bytes(collection_21_shared(&hostile), 0),
        Err(TextError::BadFont)
    ));
    // read-fonts reads the face its extended list names. The first list's face is not read.
    assert!(Font::from_bytes(collection_21(&clean, &clean), 0).is_ok());
    assert!(Font::from_bytes(collection_21(&hostile, &clean), 0).is_ok());
    assert!(matches!(
        Font::from_bytes(collection_21(&clean, &hostile), 0),
        Err(TextError::BadFont)
    ));
    let mut none = collection_21_shared(&clean);
    none[28..32].copy_from_slice(&0u32.to_be_bytes());
    assert!(matches!(Font::from_bytes(none, 0), Err(TextError::BadFont)));
}

/// A Type 2 charstring operand in its three-byte form.
pub(crate) fn cs_operand(v: i16) -> Vec<u8> {
    let mut b = vec![28];
    b.extend(v.to_be_bytes());
    b
}

/// A CFF2 INDEX: a count, 4-byte offsets, then the data.
pub(crate) fn cff2_index(items: &[Vec<u8>]) -> Vec<u8> {
    let mut t = (items.len() as u32).to_be_bytes().to_vec();
    if items.is_empty() {
        return t;
    }
    t.push(4);
    let mut at = 1u32;
    for item in items {
        t.extend(at.to_be_bytes());
        at += item.len() as u32;
    }
    t.extend(at.to_be_bytes());
    for item in items {
        t.extend(item);
    }
    t
}

/// A square of 500 units whose first move is `100 + 300 * scalar` units right, where `scalar` is
/// that of the store's first region.
pub(super) fn blended_square() -> Vec<u8> {
    let mut c = Vec::new();
    for v in [100, 300, 1] {
        c.extend(cs_operand(v));
    }
    c.push(16);
    c.extend(cs_operand(100));
    c.push(21);
    for v in [500, 0, 0, 500, -500, 0] {
        c.extend(cs_operand(v));
    }
    c.push(5);
    c
}

/// The Latin fixture with `CFF2` outlines: a `wght` axis from 100 to 900, "O" as [`blended_square`]
/// and every other glyph empty. `store_at` overrides where the top DICT says the store is.
pub(super) fn cff2_font(store: &[u8], store_at: Option<u32>) -> Vec<u8> {
    cff2_font_with(store, store_at, blended_square(), &[])
}

/// [`cff2_font`] whose "O" is the charstring `glyph`, with `subrs` as its global subroutines.
pub(crate) fn cff2_font_with(
    store: &[u8],
    store_at: Option<u32>,
    glyph: Vec<u8>,
    subrs: &[Vec<u8>],
) -> Vec<u8> {
    let o = crate::test_support::latin_glyph('O');
    let charstring = |g: u16| if g == o { glyph.clone() } else { Vec::new() };
    cff2_font_of(store, store_at, &charstring, subrs)
}

/// [`cff2_font_with`] whose glyph `g` is the charstring `charstring(g)`.
pub(super) fn cff2_font_of(
    store: &[u8],
    store_at: Option<u32>,
    charstring: &dyn Fn(u16) -> Vec<u8>,
    subrs: &[Vec<u8>],
) -> Vec<u8> {
    use crate::raster::png::tests::fonts::{be16, font_of, tables};
    use crate::test_support::with_wght_axis;
    let mut tables: Vec<_> = tables(&with_wght_axis(100, 400, 900))
        .into_iter()
        .filter(|t| &t.0 != b"glyf" && &t.0 != b"loca")
        .collect();
    let maxp = tables.iter().position(|t| &t.0 == b"maxp").expect("maxp");
    let glyphs = be16(&tables[maxp].1, 4) as u16;
    let mut maxp_05 = 0x0000_5000u32.to_be_bytes().to_vec();
    maxp_05.extend(glyphs.to_be_bytes());
    tables[maxp].1 = maxp_05;
    let strings: Vec<Vec<u8>> = (0..glyphs).map(charstring).collect();
    let int = |v: u32| {
        let mut b = vec![29];
        b.extend(v.to_be_bytes());
        b
    };
    // Header (5 bytes), the top DICT (19), the Global Subr INDEX, the store behind its 2-byte
    // length, the CharStrings INDEX, the FDArray INDEX of one Font DICT, an empty Private DICT.
    let global_subrs = cff2_index(subrs);
    let store_start = 24 + global_subrs.len() as u32;
    let charstrings_at = store_start + 2 + store.len() as u32;
    let charstrings = cff2_index(&strings);
    let fd_array_at = charstrings_at + charstrings.len() as u32;
    let mut font_dict = int(0);
    font_dict.extend(int(fd_array_at + 4 + 1 + 8 + 11));
    font_dict.push(18);
    let fd_array = cff2_index(&[font_dict]);
    let mut dict = int(store_at.unwrap_or(store_start));
    dict.push(24);
    dict.extend(int(charstrings_at));
    dict.push(17);
    dict.extend(int(fd_array_at));
    dict.extend([12, 36]);
    let store_len = u16::try_from(store.len()).expect("a store's length is a u16 in the table");
    let mut cff2 = vec![2, 0, 5];
    cff2.extend((dict.len() as u16).to_be_bytes());
    cff2.extend(dict);
    cff2.extend(global_subrs);
    cff2.extend(store_len.to_be_bytes());
    cff2.extend(store);
    cff2.extend(charstrings);
    cff2.extend(fd_array);
    tables.push((*b"CFF2", cff2));
    let mut font = font_of(tables);
    font[..4].copy_from_slice(b"OTTO");
    font
}

/// "O" at 32 px and `weight`, or `None` when the font retired. Drawn in a thread, so that a read
/// that does not end fails the test after a minute.
fn draw_o_in_time(font: Font, weight: u16) -> Option<crate::atlas::Bitmap> {
    use crate::raster::{Raster, RasterScratch, rasterise};
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let o = crate::test_support::latin_glyph('O');
        let request = crate::test_support::request_at_32px(o, weight, ColorFormat::Mono);
        let look = crate::weight::Raster::default();
        let drawn = rasterise(&font, &mut RasterScratch::default(), &request, &look);
        let retired = font.is_retired();
        let _ = tx.send(match drawn {
            Some(Raster::Grey(bitmap)) if !retired => Some(bitmap),
            _ => None,
        });
    });
    rx.recv_timeout(std::time::Duration::from_secs(60))
        .expect("the glyph was drawn in a minute")
}

#[test]
fn a_variable_cff2_face_blends_by_weight() {
    use crate::test_support::item_variation_store;
    // One region, rising from 0 at the regular weight to 1 at 900.
    let store = item_variation_store(1, (0, 0x4000, 0x4000), 0, 0, &[0], &[]);
    let at = |weight| {
        let font = Font::from_bytes(cff2_font(&store, None), 0).expect("a CFF2 face loads");
        draw_o_in_time(font, weight).expect("the glyph draws")
    };
    let (regular, heavy) = (at(400), at(900));
    assert!(regular.w > 0 && regular.h > 0);
    // The first move is 300 units (about 10 px) further right at 900.
    assert!(heavy.left > regular.left, "{} {}", heavy.left, regular.left);
}

/// A hostile `CFF2` store: its name, its bytes, where the top DICT finds it, and what it gives:
/// `None` when the font is refused, else whether "O" draws at every weight.
pub(super) type Cff2Case = (&'static str, Vec<u8>, Option<u32>, Option<bool>);

pub(super) fn hostile_cff2_stores() -> [Cff2Case; 10] {
    use crate::test_support::item_variation_store;
    let (up, n) = ((0, 0x4000, 0x4000), 0u16);
    [
        (
            "regions on more axes than the face has",
            item_variation_store(3, up, n, 0, &[0], &[]),
            None,
            Some(true),
        ),
        (
            "a region index past the regions",
            item_variation_store(1, up, n, 0, &[7], &[]),
            None,
            Some(false),
        ),
        (
            "no region indexes for a blend",
            item_variation_store(1, up, n, 0, &[], &[]),
            None,
            Some(true),
        ),
        (
            "32,000 region indexes",
            item_variation_store(1, up, n, 0, &vec![0; 32_000], &[]),
            None,
            None,
        ),
        (
            "a region turned around",
            item_variation_store(1, (0x4000, 0, 0x4000), n, 0, &[0], &[]),
            None,
            Some(true),
        ),
        (
            "region coordinates at the ends of i16",
            item_variation_store(1, (-32768, 32767, -32768), n, 0, &[0], &[]),
            None,
            Some(true),
        ),
        (
            "item counts and word counts with no rows",
            item_variation_store(1, up, u16::MAX, 0xFFFF, &[0, 0], &[]),
            None,
            Some(false),
        ),
        (
            "a store cut short",
            item_variation_store(1, up, n, 0, &[0], &[])[..11].to_vec(),
            None,
            Some(false),
        ),
        (
            "a store offset past the table",
            item_variation_store(1, up, n, 0, &[0], &[]),
            Some(0x00FF_FFFF),
            Some(false),
        ),
        ("an empty store", Vec::new(), None, Some(false)),
    ]
}

#[test]
fn hostile_cff2_stores_end_without_a_panic() {
    for (what, store, at, expected) in hostile_cff2_stores() {
        let load = || Font::from_bytes(cff2_font(&store, at), 0);
        let Some(draws) = expected else {
            assert!(matches!(load(), Err(TextError::BadFont)), "{what}");
            continue;
        };
        for weight in [100, 400, 900] {
            let font = load().unwrap_or_else(|e| panic!("{what}: {e}"));
            let drawn = draw_o_in_time(font, weight)
                .unwrap_or_else(|| panic!("{what}: the font was retired at weight {weight}"));
            assert_eq!(drawn.w > 0, draws, "{what} at weight {weight}");
        }
    }
}

/// A bare `CFF ` table and three Type 1 headers.
pub(super) fn fonts_without_a_directory() -> [(&'static str, Vec<u8>); 4] {
    use crate::raster::png::tests::fonts::{cff_font, tables};
    let cff = tables(&cff_font(&[]))
        .into_iter()
        .find(|t| &t.0 == b"CFF ")
        .expect("a CFF table")
        .1;
    let type1 = b"%!PS-AdobeFont-1.0: Test 1.0\n/FontName /Test def\n".to_vec();
    let cid = b"%!PS-Adobe-3.0 Resource-CIDFont\n%%DocumentNeededResources: ProcSet\n".to_vec();
    let mut pfb = vec![0x80, 1, 40, 0, 0, 0];
    pfb.extend(&type1);
    [
        ("a bare CFF table", cff),
        ("Type 1", type1),
        ("CID-keyed Type 1", cid),
        ("a PFB file", pfb),
    ]
}

#[test]
fn bytes_with_no_sfnt_directory_are_a_bad_font() {
    for (what, bytes) in fonts_without_a_directory() {
        assert!(
            matches!(Font::from_bytes(bytes, 0), Err(TextError::BadFont)),
            "{what}"
        );
    }
}

type Tables = Vec<([u8; 4], Vec<u8>)>;

/// The Latin fixture with its tables changed by `change`.
fn latin_rebuilt(change: &dyn Fn(&mut Tables)) -> Vec<u8> {
    use crate::raster::png::tests::fonts::{font_of, tables};
    let mut all = tables(&crate::test_support::latin_bytes());
    change(&mut all);
    font_of(all)
}

/// The `u16` at byte 18 of `head`.
fn latin_with_upem(units: u16) -> Vec<u8> {
    latin_rebuilt(&|all| {
        let head = all.iter_mut().find(|t| &t.0 == b"head").expect("head");
        head.1[18..20].copy_from_slice(&units.to_be_bytes());
    })
}

pub(super) fn faces_missing_core_tables() -> Vec<(&'static str, Vec<u8>)> {
    let without = |tag: &'static [u8; 4]| latin_rebuilt(&|all| all.retain(|t| &t.0 != tag));
    let cut = |tag: &'static [u8; 4], len: usize| {
        latin_rebuilt(&|all| {
            let table = all.iter_mut().find(|t| &t.0 == tag).expect("the table");
            table.1.truncate(len);
        })
    };
    vec![
        ("no head", without(b"head")),
        ("no hhea", without(b"hhea")),
        ("no maxp", without(b"maxp")),
        ("a cut head", cut(b"head", 10)),
        ("a cut hhea", cut(b"hhea", 10)),
        ("a cut maxp", cut(b"maxp", 4)),
        ("0 units per em", latin_with_upem(0)),
        ("15 units per em", latin_with_upem(15)),
        ("16,385 units per em", latin_with_upem(16_385)),
        ("20,000 units per em", latin_with_upem(20_000)),
    ]
}

#[test]
fn faces_missing_core_tables_are_a_bad_font() {
    for (what, bytes) in faces_missing_core_tables() {
        assert!(
            matches!(Font::from_bytes(bytes, 0), Err(TextError::BadFont)),
            "{what}"
        );
    }
    assert!(Font::from_bytes(latin_with_upem(16), 0).is_ok());
    assert!(Font::from_bytes(latin_with_upem(16_384), 0).is_ok());
}

/// A store of `regions` regions and one data subtable that names `indexes`.
pub(crate) fn cff2_region_store(regions: u16, indexes: &[u16]) -> Vec<u8> {
    let regions_at = 12u32;
    let data_at = regions_at + 4 + 6 * u32::from(regions);
    let mut t = Vec::new();
    t.extend(1u16.to_be_bytes());
    t.extend(regions_at.to_be_bytes());
    t.extend(1u16.to_be_bytes());
    t.extend(data_at.to_be_bytes());
    t.extend(1u16.to_be_bytes());
    t.extend(regions.to_be_bytes());
    for _ in 0..regions {
        for v in [0i16, 0x2000, 0x4000] {
            t.extend(v.to_be_bytes());
        }
    }
    for v in [0u16, 0, indexes.len() as u16] {
        t.extend(v.to_be_bytes());
    }
    for i in indexes {
        t.extend(i.to_be_bytes());
    }
    t
}

/// A `CFF2` face whose "O" runs `0 blend` twice `pairs` times, which walks all `indexes` regions
/// each time without blending a value.
pub(super) fn blend_bomb_font(pairs: usize, indexes: usize) -> Vec<u8> {
    let named: Vec<u16> = (0..indexes).map(|i| (i % 100) as u16).collect();
    let store = cff2_region_store(100, &named);
    // `0 blend` is the number 0 and the operator 16. The subroutine ends with `return`.
    let mut subr = [139u8, 16].repeat(pairs);
    subr.push(11);
    // `callgsubr` of subroutine 0 (the number -107 after the bias), twice.
    let mut glyph = [32u8, 29].repeat(2);
    for (args, op) in [(&[100, 100][..], 21u8), (&[500, 0, 0, 500, -500, 0][..], 5)] {
        for &a in args {
            glyph.extend(cs_operand(a));
        }
        glyph.push(op);
    }
    cff2_font_with(&store, None, glyph, &[subr])
}

/// A chain of subroutines, each calling the next eight times, the first with 64 `0 blend`s.
/// `callgsubr` of subroutine `k` is the byte `32 + k`, then the operator 29.
fn bomb_subrs() -> Vec<Vec<u8>> {
    let mut subrs = vec![[139u8, 16].repeat(64)];
    for k in 0..4u8 {
        subrs.push([32 + k, 29].repeat(8));
    }
    for subr in &mut subrs {
        subr.push(11);
    }
    subrs
}

/// Calls the chain of [`bomb_subrs`] twice (about 524,000 `blend`s, past the budget), then draws a
/// square of `side` units.
fn bomb_glyph(side: i16) -> Vec<u8> {
    let mut glyph = [32u8 + 4, 29].repeat(2);
    for (args, op) in [
        (&[100, 100][..], 21u8),
        (&[side, 0, 0, side, -side, 0][..], 5),
    ] {
        for &a in args {
            glyph.extend(cs_operand(a));
        }
        glyph.push(op);
    }
    glyph
}

/// 100 regions, and a data subtable naming `indexes` of them.
fn bomb_store(indexes: usize) -> Vec<u8> {
    let named: Vec<u16> = (0..indexes).map(|i| (i % 100) as u16).collect();
    cff2_region_store(100, &named)
}

/// [`blend_bomb_font`] in under 200 bytes of charstring, so that it fits a fuzz seed.
pub(super) fn compact_blend_bomb_font(indexes: usize) -> Vec<u8> {
    cff2_font_with(&bomb_store(indexes), None, bomb_glyph(500), &bomb_subrs())
}

/// A face whose 95 printable ASCII glyphs are each a different [`bomb_glyph`].
pub(super) fn bomb_text_font(indexes: usize) -> Vec<u8> {
    let glyphs: Vec<u16> = (' '..='~').map(crate::test_support::latin_glyph).collect();
    let charstring = |g: u16| match glyphs.iter().position(|&x| x == g) {
        Some(n) => bomb_glyph(300 + n as i16),
        None => Vec::new(),
    };
    cff2_font_of(&bomb_store(indexes), None, &charstring, &bomb_subrs())
}

#[test]
fn a_blend_that_names_too_many_regions_is_a_bad_font() {
    use super::cff2::MAX_REGION_INDEXES;
    let named = |n: usize| (0..n).map(|i| (i % 100) as u16).collect::<Vec<_>>();
    let font = |n: usize| Font::from_bytes(cff2_font(&cff2_region_store(100, &named(n)), None), 0);
    assert!(font(usize::from(MAX_REGION_INDEXES)).is_ok());
    assert!(matches!(
        font(usize::from(MAX_REGION_INDEXES) + 1),
        Err(TextError::BadFont)
    ));
    assert!(matches!(font(32_000), Err(TextError::BadFont)));
    assert!(matches!(
        Font::from_bytes(blend_bomb_font(10, 32_000), 0),
        Err(TextError::BadFont)
    ));
}

#[test]
fn regions_of_too_many_axes_are_a_bad_font() {
    use crate::test_support::{colr_v1_table, item_variation_store, latin_bytes, with_table};
    let opens = |bytes: Vec<u8>| match Font::from_bytes(bytes, 0) {
        Ok(_) => true,
        Err(TextError::BadFont) => false,
        Err(e) => panic!("{e}"),
    };
    let up = (0, 0x4000, 0x4000);
    let axes = |n: u16| cff2_font(&item_variation_store(n, up, 0, 0, &[0], &[]), None);
    assert!(opens(axes(64)));
    assert!(!opens(axes(65)));
    let colr = |indexes: usize| {
        let mut colr = colr_v1_table();
        let store = colr.len() as u32;
        colr[30..34].copy_from_slice(&store.to_be_bytes());
        colr.extend(item_variation_store(1, up, 0, 0, &vec![0; indexes], &[]));
        with_table(&latin_bytes(), b"COLR", &colr)
    };
    assert!(opens(colr(64)));
    assert!(!opens(colr(65)));
}

/// Prints what a text of 64 or 95 different bomb glyphs costs: the first layout and draw, the same
/// draw again, and draws at other sub-pixel positions. A bomb glyph is blank and must not be read
/// again.
#[test]
#[ignore = "a measurement: run in release with --nocapture"]
fn cff2_bomb_text_time() {
    use framebind_render::color::Rgba;
    use framebind_render::scene::Scene;
    let texts = [
        ("64 distinct characters", ('!'..='`').collect::<String>()),
        ("95 printable ASCII", (' '..='~').collect::<String>()),
    ];
    for (what, text) in texts {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let font = Font::from_bytes(bomb_text_font(64), 0).expect("the face loads");
            let mut painter = crate::TextPainter::new(font);
            let style = crate::TextStyle::new(32.0);
            let start = std::time::Instant::now();
            let layout = painter.layout(&text, &style, None);
            let mut times = vec![start.elapsed()];
            // The first draw, the same again, then three origins that move the sub-pixel bucket.
            for x in [4.0, 4.0, 4.25, 4.5, 4.75] {
                let mut scene = Scene::default();
                let start = std::time::Instant::now();
                painter.draw_layout(&mut scene, &layout, (x, 4.0), Rgba(0, 0, 0, 255));
                times.push(start.elapsed());
            }
            let _ = tx.send((times, text.chars().count()));
        });
        match rx.recv_timeout(std::time::Duration::from_secs(600)) {
            Ok((t, chars)) => println!(
                "{what}: layout {:?}; draw {:?} ({:?} per character), again {:?}, then at +0.25 px \
                 {:?}, +0.5 px {:?}, +0.75 px {:?}",
                t[0],
                t[1],
                t[1] / chars as u32,
                t[2],
                t[3],
                t[4],
                t[5]
            ),
            Err(_) => println!("{what}: over 600 s"),
        }
    }
}

/// A `GSUB` lookup can name a glyph past the font's count.
#[test]
fn a_substitute_past_the_glyph_count_draws_as_missing() {
    use crate::raster::{Raster, RasterScratch, rasterise};
    let (n, count) = (
        crate::test_support::latin_glyph('N'),
        crate::test_support::latin_num_glyphs(),
    );
    let bytes = font_with_lookup(b"GSUB", n, n, (count - n) as i16);
    let font = Font::from_bytes(bytes, 0).expect("the font loads");
    let shaped = crate::shape::shape(&font, "N", 24.0);
    assert_eq!(shaped.len(), 1);
    assert_eq!(
        shaped[0].id, count,
        "the lookup names the glyph past the end"
    );
    let request =
        crate::test_support::request_at_32px(count, crate::weight::REGULAR, ColorFormat::Mono);
    let look = crate::weight::Raster::default();
    let drawn = rasterise(&font, &mut RasterScratch::default(), &request, &look);
    assert!(matches!(drawn, Some(Raster::Grey(b)) if b.w == 0 && b.h == 0));
    assert!(!font.is_retired());
    let mut painter = crate::TextPainter::new(font);
    let mut scene = framebind_render::scene::Scene::default();
    let white = framebind_render::color::Rgba(255, 255, 255, 255);
    painter.draw(&mut scene, "Network", (4.0, 40.0), 32.0, white);
    assert!(!painter.fonts_pending());
}

/// Font bytes that count how often they are dropped.
struct Counted {
    bytes: Vec<u8>,
    drops: Arc<AtomicUsize>,
}

impl AsRef<[u8]> for Counted {
    fn as_ref(&self) -> &[u8] {
        &self.bytes
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::SeqCst);
    }
}

fn counted(bytes: Vec<u8>) -> (FontData, Arc<AtomicUsize>) {
    let drops = Arc::new(AtomicUsize::new(0));
    let data = FontData::new(Counted {
        bytes,
        drops: Arc::clone(&drops),
    });
    (data, drops)
}

#[test]
fn external_data_shapes_and_draws_as_owned_bytes() {
    use crate::TextPainter;
    use crate::test_support::full_bytes;
    use framebind_render::color::Rgba;
    use framebind_render::scene::Scene;

    let owned = Font::from_bytes(full_bytes(), 0).expect("owned");
    let external = Font::from_data(counted(full_bytes()).0, 0).expect("external");
    let text = "Network \u{65E5}\u{672C}";
    let shaped = crate::shape::shape(&owned, text, 24.0);
    assert!(
        shaped.iter().all(|g| g.id != 0),
        "the fixture has every glyph"
    );
    assert_eq!(crate::shape::shape(&external, text, 24.0), shaped);
    let draw = |font: Font| {
        let mut p = TextPainter::new(font);
        let mut scene = Scene::default();
        p.draw(
            &mut scene,
            text,
            (0.0, 40.0),
            24.0,
            Rgba(255, 255, 255, 255),
        );
        (testing::instances(&scene).glyphs.len(), p.take_uploads())
    };
    let (count, uploads) = draw(owned);
    assert_eq!(count, 9);
    assert_eq!(draw(external), (count, uploads));
}

#[test]
fn external_data_is_dropped_once_with_its_last_holder() {
    use crate::test_support::full_bytes;
    let (data, drops) = counted(full_bytes());
    let a = Font::from_data(data.clone(), 0).expect("font");
    let b = Font::from_data(data.clone(), 0).expect("font");
    let held = b.shared_bytes().clone();
    drop((data, a, b));
    assert_eq!(drops.load(Ordering::SeqCst), 0, "still held");
    assert_eq!(held.len(), full_bytes().len());
    drop(held);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    let (data, drops) = counted(vec![1, 2, 3]);
    assert!(Font::from_data(data, 0).is_err());
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}

#[test]
fn font_data_debug_shows_only_the_length() {
    let data = FontData::from(b"secret glyph bytes".to_vec());
    assert_eq!(format!("{data:?}"), "FontData { len: 18 }");
    assert_eq!(data.as_bytes(), b"secret glyph bytes");
    assert_eq!(&data[..6], b"secret");
}

/// Breaks the rule of [`FontData::new`]: hands out `a` until `moved` is set, then `b`.
struct Shifting {
    a: Vec<u8>,
    b: Vec<u8>,
    moved: Arc<AtomicBool>,
}

impl AsRef<[u8]> for Shifting {
    fn as_ref(&self) -> &[u8] {
        if self.moved.load(Ordering::SeqCst) {
            &self.b
        } else {
            &self.a
        }
    }
}

#[test]
fn an_owner_that_changes_its_bytes_is_caught() {
    use crate::test_support::latin_bytes;
    let moved = Arc::new(AtomicBool::new(false));
    let data = FontData::new(Shifting {
        a: latin_bytes(),
        b: latin_bytes(),
        moved: Arc::clone(&moved),
    });
    let font = Font::from_data(data.clone(), 0).expect("checked while unchanged");
    let reads_hhea = |font: &Font| {
        font.call(|model| {
            use read_fonts::TableProvider;
            model.tables().hhea().is_ok()
        })
    };
    assert_eq!(reads_hhea(&font), Some(true));
    // Same contents, other memory.
    moved.store(true, Ordering::SeqCst);
    let read = std::panic::catch_unwind(AssertUnwindSafe(|| data.as_bytes().len()));
    assert!(
        read.is_err(),
        "as_bytes handed out bytes it had not checked"
    );
    assert_eq!(reads_hhea(&font), None);
    assert!(
        font.is_retired(),
        "a parser saw bytes the pre-pass had not checked"
    );
}

#[test]
fn hostile_external_data_is_refused_as_owned_bytes_are() {
    use crate::test_support::{latin_bytes, with_cmap};
    let hostile = with_cmap(&latin_bytes(), 12, u32::MAX, &[(0x41, 0x5A, 34)]);
    assert!(matches!(
        Font::from_bytes(hostile.clone(), 0),
        Err(TextError::BadFont)
    ));
    assert!(matches!(
        Font::from_data(counted(hostile).0, 0),
        Err(TextError::BadFont)
    ));
}

#[test]
fn garbage_bytes_are_a_bad_font() {
    assert!(matches!(
        Font::from_bytes(vec![1, 2, 3], 0),
        Err(TextError::BadFont)
    ));
}

#[test]
fn missing_file_reports_io_kind() {
    let err = Font::load_file(std::path::Path::new("/nonexistent/font.ttf")).err();
    assert!(matches!(
        err,
        Some(TextError::Io(std::io::ErrorKind::NotFound))
    ));
}

#[test]
fn a_collection_count_past_the_file_is_refused() {
    let header = b"ttcf\0\x01\0\0\xFF\xFF\xFF\xFF".to_vec();
    assert!(matches!(
        Font::from_bytes(header.clone(), 0),
        Err(TextError::BadFont)
    ));
    assert!(matches!(
        Font::from_bytes(header, 7),
        Err(TextError::BadFont)
    ));
    // The count fits, but the file has no such face.
    let one_face = b"ttcf\0\x01\0\0\0\0\0\x01\0\0\0\x10".to_vec();
    assert!(matches!(
        Font::from_bytes(one_face, 0),
        Err(TextError::BadFont)
    ));
}

#[test]
fn a_panic_while_probing_is_a_bad_font() {
    use crate::test_support::latin_bytes;
    probe::panic_on_call(0);
    assert!(matches!(
        Font::from_bytes(latin_bytes(), 0),
        Err(TextError::BadFont)
    ));
    // The seam fires once, so the same bytes load after it.
    let font = Font::from_bytes(latin_bytes(), 0).expect("font");
    assert!(!crate::shape::shape(&font, "Network", 24.0).is_empty());
}

#[test]
fn a_panic_in_a_later_call_retires_the_font() {
    use crate::TextPainter;
    use crate::test_support::full_bytes;
    use framebind_render::backend::TextureUpload;
    use framebind_render::color::Rgba;
    use framebind_render::scene::Scene;

    let font = Font::from_bytes(full_bytes(), 0).expect("font");
    let text = "Network \u{65E5}\u{672C}";
    assert!(!crate::shape::shape(&font, text, 24.0).is_empty());
    probe::panic_on_call(0);
    assert!(crate::shape::shape(&font, text, 24.0).is_empty());
    let parses = probe::parses();
    assert!(crate::shape::shape(&font, text, 24.0).is_empty());
    assert_eq!(font.color_format(), ColorFormat::Mono);
    let mut painter = TextPainter::new(font);
    let mut scene = Scene::default();
    painter.draw(
        &mut scene,
        text,
        (0.0, 40.0),
        24.0,
        Rgba(255, 255, 255, 255),
    );
    assert!(testing::instances(&scene).glyphs.is_empty());
    assert!(painter.take_uploads().iter().all(|u| !matches!(
        u,
        TextureUpload::Region { .. } | TextureUpload::ColorRegion { .. }
    )));
    assert_eq!(probe::parses(), parses, "a retired font was parsed again");
}

/// A Latin primary font and two fallbacks with Japanese, a.ttf and b.ttf. "日" goes to a.ttf, font
/// 1, while it is usable. The count is of the drops of a.ttf's bytes.
fn two_fallbacks() -> (crate::FontCollection, Arc<AtomicUsize>) {
    use crate::test_support::{chain_of, full_bytes, latin_bytes};
    let drops = Arc::new(AtomicUsize::new(0));
    let counted_a = Arc::clone(&drops);
    let fonts = chain_of(&[("a.ttf", &[]), ("b.ttf", &[])], move |file| match file {
        "p.ttf" => Some(FontData::from(latin_bytes())),
        "a.ttf" => Some(FontData::new(Counted {
            bytes: full_bytes(),
            drops: Arc::clone(&counted_a),
        })),
        _ => Some(FontData::from(full_bytes())),
    });
    (fonts, drops)
}

#[test]
fn a_fallback_font_that_panics_is_skipped() {
    use crate::TextPainter;
    use crate::wrap::TextStyle;
    let fonts_of = |panic_first: bool| {
        let (collection, _) = two_fallbacks();
        if panic_first {
            // A layout's first model call reads the primary font's line metrics, its second builds
            // a.ttf's model.
            probe::panic_on_call(1);
        }
        let mut painter = TextPainter::with_collection(collection);
        let layout = painter.layout("\u{65E5}", &TextStyle::default(), None);
        layout
            .lines
            .iter()
            .flat_map(|l| l.glyphs.iter().map(|g| (g.font, g.id != 0)))
            .collect::<Vec<_>>()
    };
    assert_eq!(fonts_of(false), vec![(1, true)]);
    assert_eq!(fonts_of(true), vec![(2, true)]);
}

#[test]
fn a_panic_while_shaping_the_probe_text_is_a_bad_font() {
    use crate::test_support::latin_bytes;
    let parses = probe::parses();
    // The model builds, then the probe's shaping panics.
    probe::panic_on_call(1);
    assert!(matches!(
        Font::from_bytes(latin_bytes(), 0),
        Err(TextError::BadFont)
    ));
    assert_eq!(probe::parses(), parses + 1, "the build passed");
    assert!(Font::from_bytes(latin_bytes(), 0).is_ok());
}

#[test]
fn a_fallback_font_retired_after_loading_is_skipped() {
    let (mut fonts, a_drops) = two_fallbacks();
    assert_eq!(fonts.itemise("\u{65E5}"), vec![(0..3, 1)]);
    fonts.font(1).expect("a.ttf is loaded").retire_by_panic();
    assert!(
        fonts.font(1).is_none(),
        "a retired font is no font to draw with"
    );
    // Punctuation goes with the text before it only while a.ttf has it.
    let after_a = crate::fallback::Carry {
        text: Some(1),
        any: Some(1),
        script: None,
    };
    let runs = fonts.itemise_after("\u{3001}", after_a).0;
    let fonts_of: Vec<_> = runs.into_iter().map(|r| (r.range, r.font)).collect();
    assert_eq!(fonts_of, vec![(0..3, 2)]);
    assert_eq!(fonts.itemise("\u{672C}"), vec![(0..3, 2)]);
    assert_eq!(a_drops.load(Ordering::SeqCst), 1);
}

/// Lays `text` out again after each answer of the worker, until none is owed.
fn itemise_settled(
    fonts: &mut crate::FontCollection,
    answered: &std::sync::mpsc::Receiver<()>,
    text: &str,
) -> Vec<(std::ops::Range<usize>, u32)> {
    loop {
        let runs = fonts.itemise(text);
        if !fonts.is_pending() {
            return runs;
        }
        // A hang guard only.
        answered
            .recv_timeout(std::time::Duration::from_secs(30))
            .expect("the worker answers");
        fonts.poll();
    }
}

#[test]
fn a_retired_font_read_in_background_is_skipped() {
    let (mut fonts, a_drops) = two_fallbacks();
    let (answer, answered) = std::sync::mpsc::channel();
    fonts
        .read_in_background(move || {
            let _ = answer.send(());
        })
        .expect("the worker starts");
    assert_eq!(
        itemise_settled(&mut fonts, &answered, "\u{65E5}"),
        vec![(0..3, 1)]
    );
    fonts.font(1).expect("a.ttf is loaded").retire_by_panic();
    assert!(fonts.font(1).is_none());
    assert_eq!(
        itemise_settled(&mut fonts, &answered, "\u{672C}"),
        vec![(0..3, 2)]
    );
    assert_eq!(a_drops.load(Ordering::SeqCst), 1);
}

#[test]
fn the_address_check_retires_the_font() {
    use crate::test_support::latin_bytes;
    let moved = Arc::new(AtomicBool::new(false));
    let font = Font::from_data(
        FontData::new(Shifting {
            a: latin_bytes(),
            b: latin_bytes(),
            moved: Arc::clone(&moved),
        }),
        0,
    )
    .expect("checked while unchanged");
    let mut painter = crate::TextPainter::new(font);
    let glyphs = |painter: &mut crate::TextPainter| {
        let layout = painter.layout("Network", &crate::wrap::TextStyle::default(), None);
        layout.lines.iter().map(|l| l.glyphs.len()).sum::<usize>()
    };
    assert_eq!(glyphs(&mut painter), 7);
    // A layout's next read of `hhea` panics in `as_bytes`. The shaper's tables were read before the
    // move and are not read again.
    moved.store(true, Ordering::SeqCst);
    painter.clear_text_caches();
    assert_eq!(glyphs(&mut painter), 0);
    let font = painter.fonts().primary();
    assert!(font.is_retired());
}

#[test]
fn a_retired_font_relays_its_text_out() {
    use crate::TextPainter;
    use crate::wrap::{TextLayout, TextStyle};
    let (collection, _) = two_fallbacks();
    let mut painter = TextPainter::with_collection(collection);
    let style = TextStyle::default();
    let fonts_of = |layout: TextLayout| {
        let glyphs = layout.lines.iter().flat_map(|l| l.glyphs.iter());
        glyphs.map(|g| g.font).collect::<Vec<_>>()
    };
    assert_eq!(fonts_of(painter.layout("\u{65E5}", &style, None)), vec![1]);
    assert!(!painter.poll_fonts());
    // The second model call shapes the run in a.ttf.
    probe::panic_on_call(1);
    let hit = painter.layout("\u{672C}", &style, None);
    assert!(
        fonts_of(hit).is_empty(),
        "the run that panicked has no glyphs"
    );
    assert_eq!(painter.cached_paragraphs(), 2);
    assert!(painter.fonts_pending(), "a host keeps a frame coming");
    assert!(painter.poll_fonts(), "a retirement asks for a new layout");
    assert_eq!(painter.cached_paragraphs(), 0);
    assert!(!painter.fonts_pending());
    assert!(!painter.poll_fonts(), "once");
    assert_eq!(fonts_of(painter.layout("\u{65E5}", &style, None)), vec![2]);
    assert_eq!(fonts_of(painter.layout("\u{672C}", &style, None)), vec![2]);
}

#[test]
fn a_primary_retired_in_line_metrics_relays_out() {
    use crate::TextPainter;
    use crate::wrap::TextStyle;
    let (collection, _) = two_fallbacks();
    let mut painter = TextPainter::with_collection(collection);
    let style = TextStyle::default();
    painter.layout("Network", &style, None);
    assert!(!painter.poll_fonts());
    probe::panic_on_call(0);
    painter.layout("Other", &style, None);
    assert!(painter.fonts().primary().is_retired());
    assert!(painter.fonts_pending(), "a host keeps a frame coming");
    assert!(painter.poll_fonts(), "a retirement asks for a new layout");
    assert_eq!(painter.cached_paragraphs(), 0);
    assert!(!painter.poll_fonts(), "once");
}

/// Whether `T` implements [`probe::Detached`], by method resolution as in `DebugProbe` below.
struct DetachedProbe<T>(std::marker::PhantomData<T>);

trait IsDetached {
    fn is_detached(&self) -> bool {
        true
    }
}

impl<T: probe::Detached> IsDetached for DetachedProbe<T> {}

trait NotDetached {
    fn is_detached(&self) -> bool {
        false
    }
}

impl<T> NotDetached for &DetachedProbe<T> {}

#[test]
fn a_model_call_cannot_hand_out_the_model() {
    use std::marker::PhantomData;
    // A clone of the model in an answer would outlive the font's retirement.
    let model = DetachedProbe::<read_fonts::model::Font>(PhantomData);
    assert!(!(&model).is_detached(), "a model can leave a call");
    let maybe = DetachedProbe::<Option<read_fonts::model::Font>>(PhantomData);
    assert!(
        !(&maybe).is_detached(),
        "a model can leave a call in an option"
    );
    assert!(DetachedProbe::<crate::shape::Run>(PhantomData).is_detached());
}

/// Whether `T` implements `Debug`, by method resolution: the first impl applies only when it does,
/// the second (one reference further) always.
struct DebugProbe<T>(std::marker::PhantomData<T>);

trait HasDebug {
    fn has_debug(&self) -> bool {
        true
    }
}

impl<T: fmt::Debug> HasDebug for DebugProbe<T> {}

trait NoDebug {
    fn has_debug(&self) -> bool {
        false
    }
}

impl<T> NoDebug for &DebugProbe<T> {}

#[test]
fn a_font_has_no_debug_and_crosses_threads() {
    let probe = DebugProbe::<Font>(std::marker::PhantomData);
    assert!(!(&probe).has_debug(), "Font implements Debug");
    assert!(DebugProbe::<FontData>(std::marker::PhantomData).has_debug());
    fn send_and_sync<T: Send + Sync>() {}
    send_and_sync::<Font>();
}

/// Prints the time of `Font::from_data` and the part of it in `probe::Model::load`, for the
/// fixtures and, on a Mac, Hiragino Sans GB and Apple Color Emoji.
#[test]
#[ignore = "a benchmark: run with --release --ignored --nocapture"]
fn font_open_time() {
    use crate::test_support::{full_bytes, latin_bytes, noto_colrv1_bytes};
    use std::time::Instant;
    const ROUNDS: u32 = 20;
    let mut fonts = vec![
        ("MPLUS1p-Latin", FontData::from(latin_bytes())),
        ("MPLUS1p-Regular", FontData::from(full_bytes())),
        ("Noto COLRv1 subset", FontData::from(noto_colrv1_bytes())),
    ];
    for (name, path) in [
        (
            "Hiragino Sans GB",
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
        ),
        (
            "Apple Color Emoji",
            "/System/Library/Fonts/Apple Color Emoji.ttc",
        ),
    ] {
        match std::fs::read(path) {
            Ok(bytes) => fonts.push((name, FontData::from(bytes))),
            Err(_) => println!("{name}: absent, skipped"),
        }
    }
    for (name, data) in fonts {
        let us = |f: &dyn Fn()| {
            let start = Instant::now();
            for _ in 0..ROUNDS {
                f();
            }
            start.elapsed().as_secs_f64() * 1e6 / f64::from(ROUNDS)
        };
        let open = us(&|| assert!(Font::from_data(data.clone(), 0).is_ok(), "{name} opens"));
        let model = us(&|| assert!(probe::Model::load(&data, 0).is_some(), "{name}'s model"));
        println!("{name}: open {open:.1} us, of which model and probe {model:.1} us");
    }
}
