//! The seed files of the font fuzz targets (`fuzz/fuzz_targets/{font_open,shape,outline,colr,
//! strike_png}.rs`): the fonts and PNGs the tests build, each with the tail its target reads
//! (`docs/guides/testing.md`, "Fuzzing"). `FONT_FUZZ_SEEDS=<folder>` makes the test write them to
//! `<folder>/<target>/<name>`; `fuzz/seed-font-targets.sh` does that and copies the committed
//! fixtures beside them. Without the variable the test checks each seed against what it is
//! for: a font that must open opens, one the pre-pass must refuse is refused, and each seed
//! fits the `-max_len` its target runs with, so libFuzzer does not cut its tail off.

use super::tests::{
    cff2_font, collection_21, collection_21_shared, colr_v1_table_cases, compact_blend_bomb_font,
    faces_missing_core_tables, font_with_cmap14, font_with_dmap, font_with_lookup, font_with_range,
    fonts_without_a_directory, fvar_and_two_hvars, hostile_cff2_stores,
    variation_stores_past_the_spec, with_repeated_record,
};
use super::*;
use crate::raster::work::tests::hostile::{dense_font, hostile_outlines};
use crate::test_support::{
    both_versions_font_bytes, colr_v1_list_table, cpal_table, item_variation_store, latin_bytes,
    latin_glyph, latin_num_glyphs, noto_colrv1_bytes, strike_font_with_graph_bytes,
    variable_latin_bytes, with_cmap, with_table,
};

/// The `-max_len` each target runs with, the same numbers as the testing guide's run lines.
const MAX_LENS: [(&str, usize); 5] = [
    ("font_open", 262_144),
    ("shape", 65_536),
    ("outline", 262_144),
    ("colr", 65_536),
    ("strike_png", 65_536),
];

/// The pixel size 32 as a target's `px_of` reads it: (63 % 2047 + 1) / 2.
const PX_32: u16 = 63;

/// One seed: the input is `body` then `tail`. `opens` says whether the font in `body` (face 0, or
/// the face the tail names) must open, for the font targets; a PNG seed's body must decode.
struct Seed {
    target: &'static str,
    name: String,
    body: Vec<u8>,
    tail: Vec<u8>,
    opens: bool,
}

impl Seed {
    fn font(target: &'static str, name: &str, body: Vec<u8>, tail: &[u8], opens: bool) -> Seed {
        Seed {
            target,
            name: name.replace([' ', ','], "-"),
            body,
            tail: tail.to_vec(),
            opens,
        }
    }
}

fn le16(v: u16) -> [u8; 2] {
    v.to_le_bytes()
}

/// `font_open`'s tail: the face index.
fn open_tail(index: u8) -> Vec<u8> {
    vec![index]
}

/// `outline`'s tail: size, weight, sub-pixel bucket, first glyph.
fn outline_tail(weight: u16, start: u16) -> Vec<u8> {
    [&le16(PX_32)[..], &le16(weight), &[2], &le16(start)].concat()
}

/// `colr`'s tail: size and first glyph.
fn colr_tail() -> Vec<u8> {
    [&le16(PX_32)[..], &le16(0)].concat()
}

/// `shape`'s whole tail for `text`: the text, then its length, the size and the weight.
fn shape_tail(text: &str, weight: u16) -> Vec<u8> {
    let len = u16::try_from(text.len()).expect("a short text");
    [text.as_bytes(), &le16(len), &le16(PX_32), &le16(weight)].concat()
}

/// The fonts of the pre-pass tests, for `font_open`: each refused one is a seed that stops at a
/// check, each accepted one a seed that goes on to the parsers.
fn open_seeds() -> Vec<Seed> {
    let mut seeds = Vec::new();
    let mut add = |name: &str, body: Vec<u8>, opens: bool| {
        seeds.push(Seed::font("font_open", name, body, &open_tail(0), opens));
    };
    for (what, store, at, expected) in hostile_cff2_stores() {
        add(
            &format!("cff2 {what}"),
            cff2_font(&store, at),
            expected.is_some(),
        );
    }
    add("blend bomb 64", compact_blend_bomb_font(64), true);
    for indexes in [65, 511, 32_000] {
        add(
            &format!("blend bomb {indexes}"),
            compact_blend_bomb_font(indexes),
            false,
        );
    }
    for (what, bytes) in fonts_without_a_directory() {
        add(what, bytes, false);
    }
    for (what, bytes) in faces_missing_core_tables() {
        add(what, bytes, false);
    }
    for (what, bytes) in variation_stores_past_the_spec() {
        add(&format!("store {what}"), bytes, false);
    }
    count_seeds(&mut add);
    collection_seeds(&mut add);
    for (what, bytes, _) in colr_v1_table_cases() {
        add(&format!("colr {what}"), bytes, true);
    }
    add("both versions", both_versions_font_bytes(), true);
    add("strike with a graph", strike_font_with_graph_bytes(), true);
    seeds
}

/// Fonts whose counts run past their tables (the pre-pass's `cmap` and `COLR` checks), each with
/// its well-formed twin.
fn count_seeds(add: &mut impl FnMut(&str, Vec<u8>, bool)) {
    for format in [12, 13] {
        let at = |count| with_cmap(&latin_bytes(), format, count, &[(0x41, 0x5A, 34)]);
        add(&format!("cmap {format} fine"), at(1), true);
        add(&format!("cmap {format} count max"), at(u32::MAX), false);
    }
    add("cmap 14 fine", font_with_cmap14(1, 1, 1), true);
    for (what, bytes) in [
        ("records", font_with_cmap14(u32::MAX, 1, 1)),
        ("ranges", font_with_cmap14(1, u32::MAX, 1)),
        ("mappings", font_with_cmap14(1, 1, u32::MAX)),
        ("records past", font_with_cmap14(1000, 1, 1)),
    ] {
        add(&format!("cmap 14 {what}"), bytes, false);
    }
    add("dmap 64 records", font_with_dmap(64, 1), true);
    add("dmap 65 records", font_with_dmap(65, 1), false);
    add("dmap groups max", font_with_dmap(1, u32::MAX), false);
    let colr = |patch: &dyn Fn(&mut Vec<u8>)| {
        let mut t = colr_v1_list_table(&[(1, 0)]);
        patch(&mut t);
        let cpal = cpal_table(&[[255, 0, 0, 255]]);
        with_table(&with_table(&latin_bytes(), b"COLR", &t), b"CPAL", &cpal)
    };
    add("colr lists fine", colr(&|_| {}), true);
    add(
        "colr base list max",
        colr(&|t| {
            let at = u32::from_be_bytes([t[14], t[15], t[16], t[17]]) as usize;
            t[at..at + 4].copy_from_slice(&u32::MAX.to_be_bytes());
        }),
        false,
    );
    add(
        "colr layer list max",
        colr(&|t| {
            let at = t.len() as u32;
            t[18..22].copy_from_slice(&at.to_be_bytes());
            t.extend(u32::MAX.to_be_bytes());
        }),
        false,
    );
}

/// 2.1 collections whose two offset lists name faces that agree or not, and a tag repeated past
/// the pre-pass's bound.
fn collection_seeds(add: &mut impl FnMut(&str, Vec<u8>, bool)) {
    use crate::test_support::with_table;
    let (fvar, fine, bad) = fvar_and_two_hvars();
    let clean = with_table(&fvar, b"HVAR", &fine);
    let hostile = with_table(&fvar, b"HVAR", &bad);
    add("collection shared", collection_21_shared(&clean), true);
    add(
        "collection shared hostile",
        collection_21_shared(&hostile),
        false,
    );
    add(
        "collection lists clean clean",
        collection_21(&clean, &clean),
        true,
    );
    add(
        "collection first hostile",
        collection_21(&hostile, &clean),
        true,
    );
    add(
        "collection second hostile",
        collection_21(&clean, &hostile),
        false,
    );
    add(
        "hvar repeated 3",
        with_repeated_record(&clean, b"HVAR", 3),
        true,
    );
    add(
        "hvar repeated 4",
        with_repeated_record(&clean, b"HVAR", 4),
        false,
    );
}

/// The `shape` seeds: faces the shaper reads variation and layout tables of, at weights across
/// the `wght` axis, and the worst accepted `CFF2` glyph.
fn shape_seeds() -> Vec<Seed> {
    let mut seeds = Vec::new();
    let mut add = |name: &str, body: Vec<u8>, text: &str, weight: u16| {
        seeds.push(Seed::font(
            "shape",
            name,
            body,
            &shape_tail(text, weight),
            true,
        ));
    };
    let store = item_variation_store(1, (0, 0x4000, 0x4000), 0, 0, &[0], &[]);
    for weight in [100, 400, 900] {
        add(
            &format!("cff2 variable {weight}"),
            cff2_font(&store, None),
            "OO O",
            weight,
        );
        add(
            &format!("latin variable {weight}"),
            variable_latin_bytes(),
            "Network",
            weight,
        );
    }
    for table in [b"GSUB", b"GPOS"] {
        let n = latin_glyph('N');
        let tag = String::from_utf8_lossy(table).into_owned();
        add(
            &format!("{tag} range"),
            font_with_range(table, n, n),
            "Network",
            400,
        );
        add(
            &format!("{tag} backwards"),
            font_with_range(table, n, n - 1),
            "Network",
            400,
        );
        add(
            &format!("{tag} backwards far"),
            font_with_range(table, 1000, 0),
            "Network",
            400,
        );
    }
    add("blend bomb 64", compact_blend_bomb_font(64), "OOO", 400);
    // A substitute past the glyph count draws as a missing glyph.
    let (n, count) = (latin_glyph('N'), latin_num_glyphs());
    let past = font_with_lookup(b"GSUB", n, n, (count - n) as i16);
    add("gsub past the count", past, "Network", 400);
    // Strike glyphs ("I" and "O" have bitmaps in the strike fixtures, "H" a paint graph).
    add(
        "strike with a graph",
        strike_font_with_graph_bytes(),
        "OIH",
        400,
    );
    add("both versions", both_versions_font_bytes(), "OIH", 400);
    add(
        "both versions rtl",
        both_versions_font_bytes(),
        "\u{5d0}\u{5d1} OIH",
        400,
    );
    seeds
}

/// The `outline` seeds: the worst accepted `CFF2` glyph, variable faces at the ends of their
/// axis, the static Latin face at weights that embolden it, and for each step that can make a glyph
/// slow the font that takes as many of them as a glyph may, so that a mutation of one starts at the
/// limit.
fn outline_seeds() -> Vec<Seed> {
    let mut seeds = Vec::new();
    let mut add = |name: &str, body: Vec<u8>, weight: u16| {
        let start = latin_glyph('O');
        seeds.push(Seed::font(
            "outline",
            name,
            body,
            &outline_tail(weight, start),
            true,
        ));
    };
    add("blend bomb 64", compact_blend_bomb_font(64), 400);
    let store = item_variation_store(1, (0, 0x4000, 0x4000), 0, 0, &[0], &[]);
    for weight in [100, 900] {
        add(
            &format!("cff2 variable {weight}"),
            cff2_font(&store, None),
            weight,
        );
        add(
            &format!("latin variable {weight}"),
            variable_latin_bytes(),
            weight,
        );
    }
    for weight in [400, 700, 1000] {
        add(&format!("latin {weight}"), latin_bytes(), weight);
    }
    for (what, store, at, expected) in hostile_cff2_stores() {
        if expected.is_some() {
            add(&format!("cff2 {what}"), cff2_font(&store, at), 900);
        }
    }
    for hostile in hostile_outlines() {
        // Fewer where the font would be cut to the `-max_len` of the target.
        let mut most = hostile.most();
        while (hostile.font)(most).len() > 260_000 {
            most /= 2;
        }
        // Between two peaks of the fonts that vary, so scalars are worked out in full.
        add(hostile.what, (hostile.font)(most), 800);
    }
    add("dense lines", dense_font(4_000), 400);
    seeds
}

/// The `colr` seeds the tests build, beside the committed fixtures the script copies.
fn colr_seeds() -> Vec<Seed> {
    let mut seeds = Vec::new();
    let mut add = |name: &str, body: Vec<u8>| {
        seeds.push(Seed::font("colr", name, body, &colr_tail(), true));
    };
    add("both versions", both_versions_font_bytes());
    add("strike with a graph", strike_font_with_graph_bytes());
    add("noto colrv1 built", noto_colrv1_bytes());
    for (what, bytes, _) in colr_v1_table_cases() {
        add(what, bytes);
    }
    seeds
}

/// `strike_png`'s tails: (pixels per em, size raw, mode). Unscaled, scaled down, scaled up,
/// scaled past the colour limit, a strike of 0 ppem, and the unscaled one with the checksums
/// skipped.
const PNG_TAILS: [(&str, u16, u16, u8); 6] = [
    ("same", 32, PX_32, 0),
    ("down", 109, PX_32, 0),
    ("up", 16, PX_32, 0),
    ("huge", 8, 2046, 0),
    ("no-ppem", 0, PX_32, 0),
    ("skip", 32, PX_32, 1),
];

/// The PNGs of the decoder's tests and the Noto strikes, one seed for each tail, and two more
/// images: one past the side bound and one that scales past the colour limit.
fn png_seeds() -> Vec<Seed> {
    use crate::raster::png::tests::{encode, seed_pngs, spec};
    let wide_row = vec![0x55u8; 513];
    let big_rows: Vec<u8> = (0..64 * 64 * 4).map(|i| (i * 7) as u8).collect();
    let mut pngs = seed_pngs();
    pngs.push((
        "side-513".into(),
        encode::png(&spec(513, 1, 0, 8, &wide_row)),
    ));
    pngs.push((
        "rgba-64".into(),
        encode::png(&spec(64, 64, 6, 8, &big_rows)),
    ));
    let mut seeds = Vec::new();
    for (name, png) in pngs {
        for (suffix, ppem, px, mode) in PNG_TAILS {
            let tail = [&le16(ppem)[..], &le16(px), &[mode]].concat();
            seeds.push(Seed {
                target: "strike_png",
                name: format!("{name}-{suffix}"),
                body: png.clone(),
                tail,
                opens: true,
            });
        }
    }
    seeds.extend(bgra_seeds());
    seeds
}

/// Uncompressed 32-bit bitmaps for `strike_png`'s mode 2 (a width byte, a height byte, then the
/// pixels): two the right size and one a pixel short, each with the tails that scale it.
fn bgra_seeds() -> Vec<Seed> {
    let pixels = |w: u8, h: u8, short: usize| {
        let count = usize::from(w) * usize::from(h) * 4 - short;
        let mut body = vec![w, h];
        body.extend((0..count).map(|i| (i * 37 % 251) as u8));
        body
    };
    let bitmaps = [
        ("bgra-4x4", pixels(4, 4, 0)),
        ("bgra-2x3", pixels(2, 3, 0)),
        ("bgra-short", pixels(4, 4, 1)),
    ];
    let mut seeds = Vec::new();
    for (name, body) in bitmaps {
        for (suffix, ppem, px, _) in &PNG_TAILS[..4] {
            seeds.push(Seed {
                target: "strike_png",
                name: format!("{name}-{suffix}"),
                body: body.clone(),
                tail: [&le16(*ppem)[..], &le16(*px), &[2]].concat(),
                opens: name != "bgra-short",
            });
        }
    }
    seeds
}

/// Every seed of the five targets, in no order that matters.
fn all_seeds() -> Vec<Seed> {
    let mut seeds = open_seeds();
    seeds.extend(shape_seeds());
    seeds.extend(outline_seeds());
    seeds.extend(colr_seeds());
    seeds.extend(png_seeds());
    seeds
}

/// Each seed is what it is for, and fits its target's `-max_len`; with `FONT_FUZZ_SEEDS` set,
/// the files are written.
#[test]
fn font_fuzz_seeds_hold_and_are_written() {
    let seeds = all_seeds();
    for seed in &seeds {
        let max = MAX_LENS
            .iter()
            .find(|(t, _)| *t == seed.target)
            .expect("a target")
            .1;
        let len = seed.body.len() + seed.tail.len();
        assert!(
            len <= max,
            "{} {} is {len} bytes, over {max}",
            seed.target,
            seed.name
        );
        if seed.name.starts_with("bgra") {
            let (size, data) = (&seed.body[..2], &seed.body[2..]);
            let read = crate::raster::strike::bgra_pixels(
                data,
                (u32::from(size[0]), u32::from(size[1])),
                &crate::raster::work::Work::unbounded(),
            );
            let rgba = matches!(read, crate::raster::strike::Decoded::Rgba(_));
            assert_eq!(rgba, seed.opens, "{}", seed.name);
            continue;
        }
        if seed.target == "strike_png" {
            let size =
                |at: usize| u32::from_be_bytes(seed.body[at..at + 4].try_into().expect("4 bytes"));
            let decoded = crate::raster::png::decode(&seed.body, size(16), size(20));
            // The image past the side bound is the one a decoder refuses.
            assert_eq!(
                decoded.is_ok(),
                !seed.name.starts_with("side-513"),
                "{}",
                seed.name
            );
            continue;
        }
        let index = if seed.target == "font_open" {
            u32::from(seed.tail[0])
        } else {
            0
        };
        let font = Font::from_bytes(seed.body.clone(), index);
        assert_eq!(font.is_ok(), seed.opens, "{} {}", seed.target, seed.name);
    }
    let Some(dir) = std::env::var_os("FONT_FUZZ_SEEDS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    for seed in seeds {
        let folder = dir.join(seed.target);
        std::fs::create_dir_all(&folder).expect("the seed folder is made");
        let file = [seed.body, seed.tail].concat();
        std::fs::write(folder.join(&seed.name), file).expect("the seed is written");
    }
}

/// The names a target's seeds have are unique, or one file would replace another.
#[test]
fn font_fuzz_seed_names_are_unique() {
    let mut names: Vec<String> = all_seeds()
        .into_iter()
        .map(|s| format!("{}/{}", s.target, s.name))
        .collect();
    let total = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), total);
}
