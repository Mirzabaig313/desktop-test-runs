use super::*;
use crate::test_support::font;

/// `text` shaped as a whole paragraph in `font`, with a buffer of its own.
fn run(font: &Font, text: &str, px: f32, weight: u16, ltr: bool) -> Run {
    let config = ShapeConfig::paragraph(px, weight, ltr);
    shape_run(&mut Shaper::new(), font, 0, text, config)
}

#[test]
fn shapes_seven_letter_word_to_seven_advancing_glyphs() {
    let g = shape(&font(), "Network", 32.0);
    assert_eq!(g.len(), 7);
    assert!(g.windows(2).all(|w| w[1].x > w[0].x));
    assert!(g.iter().all(|g| g.id != 0));
}

#[test]
fn missing_glyph_shapes_to_notdef() {
    let g = shape(&font(), "\u{1F600}", 32.0);
    assert_eq!(g.len(), 1);
    assert_eq!(g[0].id, 0);
}

#[test]
fn empty_text_shapes_to_nothing() {
    assert!(shape(&font(), "", 32.0).is_empty());
}

#[test]
fn variable_face_advances_widen_with_the_weight() {
    use crate::test_support::{ADVANCE_AT_900, variable_latin_bytes};
    use crate::weight::{BOLD, MAX, REGULAR};
    let vf = Font::from_bytes(variable_latin_bytes(), 0).expect("font");
    let at = |f: &Font, w: u16| run(f, "Network", 32.0, w, false).advance;
    // 700 is 0.6 of the way from the default (400) to 900: each of the seven glyphs gains
    // 0.6 of the delta, in units of 1/1000 em at 32 px.
    let upem = f32::from(
        vf.call(crate::font::units_per_em)
            .flatten()
            .expect("a head"),
    );
    let gain = 7.0 * (0.6 * f32::from(ADVANCE_AT_900)).round() * 32.0 / upem;
    let widened = at(&vf, BOLD) - at(&vf, REGULAR);
    assert!((widened - gain).abs() < 0.01, "{widened} {gain}");
    assert!(
        at(&vf, MAX) > at(&vf, BOLD),
        "1000 reaches the axis's end, 900"
    );
    // 900 is the axis's end: every advance gains the whole delta.
    let gain_900 = 7.0 * f32::from(ADVANCE_AT_900) * 32.0 / upem;
    let widened_900 = at(&vf, 900) - at(&vf, REGULAR);
    assert!(
        (widened_900 - gain_900).abs() < 0.01,
        "{widened_900} {gain_900}"
    );
    // A static face keeps its advances at any weight.
    assert_eq!(at(&font(), BOLD), at(&font(), REGULAR));
}

/// SFNS, the Mac's variable system font (`wght` with `HVAR` and `avar`), at 400, 700 and 900:
/// each text's advance in font units equals HarfBuzz 15.2.0's (the sum of
/// `hb-shape --variations=wght=<w> --font-size=2048` advances on macOS 27.3). Shaped at 2,048
/// px, SFNS's units per em, so a pixel is a unit. Ignored: the font is the system's.
#[test]
#[ignore = "reads this Mac's system font"]
fn sfns_weights_advance_as_harfbuzz_does() {
    const HARFBUZZ: [(&str, [f32; 3]); 3] = [
        ("0123456789 3.14 1,024", [21208.0, 22717.0, 23720.0]),
        (
            "office fluffy AVATAR Type Wave To",
            [29084.0, 31683.0, 33396.0],
        ),
        ("Привет, мир! Καλημέρα κόσμε", [26974.0, 29336.0, 30894.0]),
    ];
    let font = match Font::load_file(std::path::Path::new("/System/Library/Fonts/SFNS.ttf")) {
        Ok(font) => font,
        Err(crate::TextError::Io(std::io::ErrorKind::NotFound)) => {
            println!("SFNS: not on this machine, skipped");
            return;
        }
        Err(e) => panic!("SFNS: {e}"),
    };
    let mut differ = Vec::new();
    for (text, want) in HARFBUZZ {
        for (weight, want) in [400, 700, 900].into_iter().zip(want) {
            let got = run(&font, text, 2048.0, weight, true).advance;
            if got != want {
                differ.push(format!("{text:?} at {weight}: {got}, HarfBuzz {want}"));
            }
        }
    }
    assert!(differ.is_empty(), "{differ:#?}");
}

/// The shaping corpus: the ten kinds of text of the font-crate spike (Latin ligatures and
/// kerning pairs, Cyrillic and Greek, digits, Japanese, mixed Latin and Cyrillic, Arabic,
/// Devanagari conjuncts, Hebrew, emoji sequences, combining marks), each with its name. The
/// Arabic and Hebrew carry vowel marks and the combining text has sequences with no
/// precomposed form, so mark offsets (x and y) are in the corpus.
const CORPUS: [(&str, &str); 10] = [
    ("latin", "office fluffy AVATAR Type Wave To"),
    ("cyrillic_greek", "Привет, мир! Καλημέρα κόσμε"),
    ("digits", "0123456789 3.14 1,024"),
    ("japanese", "日本語のテキストです。"),
    ("mixed", "Hello Привет world мир"),
    ("arabic", "مَرْحَبًا بالعالم"),
    ("devanagari", "क्षत्रिय ज्ञान श्री"),
    ("hebrew", "שָׁלוֹם עולם"),
    (
        "emoji",
        "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} \u{1F44D}\u{1F3FD} 1\u{FE0F}\u{20E3}",
    ),
    (
        "combining",
        "e\u{301} x\u{323}\u{301} q\u{308} o\u{302}\u{323}",
    ),
];

/// The corpus size in pixels per em.
const CORPUS_PX: f32 = 17.0;

/// The four cases of each text, in the order of a pin row: (weight, direction forced left to
/// right).
const CORPUS_CASES: [(u16, bool); 4] = [(400, false), (400, true), (700, false), (700, true)];

/// FNV-1a over `bytes`, continuing from `h`.
fn fnv1a(h: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(h, |h, &byte| {
        (h ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

/// One hash of a shaped run: per glyph its id, cluster, pen x (so its advance) and drawn x and
/// y (so its offsets), then the run's advance, each float by its exact bits.
fn run_hash(run: &Run) -> u64 {
    let mut h = FNV_OFFSET;
    for g in &run.glyphs {
        h = fnv1a(h, &g.glyph.id.to_le_bytes());
        h = fnv1a(h, &(g.cluster as u64).to_le_bytes());
        for v in [g.pen_x, g.glyph.x, g.glyph.y] {
            h = fnv1a(h, &v.to_bits().to_le_bytes());
        }
    }
    fnv1a(h, &run.advance.to_bits().to_le_bytes())
}

/// `text` shaped as a whole paragraph as layout shapes it: itemised into runs by script (one
/// font, so no font run splits it), each run shaped with its script.
fn paragraph(fonts: &mut FontCollection, text: &str, weight: u16, ltr: bool) -> Run {
    let config = ShapeConfig::paragraph(CORPUS_PX, weight, ltr);
    shape_text(fonts, &mut Shaper::new(), text, config)
}

/// The corpus shaped with `font` alone, as layout shapes a paragraph ([`paragraph`]): a row per
/// text, a column per [`CORPUS_CASES`] entry.
///
/// The `cyrillic_greek` and `mixed` texts are several runs each, one per script, so their x
/// positions are sums over runs, which differ from those of the text shaped as one run in their
/// last bits (at most 2e-5 px); their glyph ids, clusters and offsets are the same.
fn corpus_hashes(font: Font) -> [[u64; 4]; 10] {
    let mut fonts = FontCollection::single(font);
    CORPUS.map(|(_, text)| {
        CORPUS_CASES.map(|(weight, ltr)| run_hash(&paragraph(&mut fonts, text, weight, ltr)))
    })
}

/// Names every case of `font` whose hash differs from its pin, and prints the rows as found,
/// ready to paste when a change is meant.
fn corpus_differences(name: &str, font: Font, pins: &[[u64; 4]; 10]) -> Vec<String> {
    let found = corpus_hashes(font);
    let mut differ = Vec::new();
    for (t, (text, _)) in CORPUS.iter().enumerate() {
        for (c, (weight, ltr)) in CORPUS_CASES.iter().enumerate() {
            if found[t][c] != pins[t][c] {
                differ.push(format!("{name} {text} {weight} ltr={ltr}"));
            }
        }
    }
    if !differ.is_empty() {
        println!("{name}: found");
        for row in &found {
            println!(
                "    [{:#018x}, {:#018x}, {:#018x}, {:#018x}],",
                row[0], row[1], row[2], row[3]
            );
        }
    }
    differ
}

const LATIN_PINS: [[u64; 4]; 10] = [
    [
        0xc254ed192ae8c125,
        0xc254ed192ae8c125,
        0xc254ed192ae8c125,
        0xc254ed192ae8c125,
    ],
    [
        0x618a4c8e52493186,
        0x618a4c8e52493186,
        0x618a4c8e52493186,
        0x618a4c8e52493186,
    ],
    [
        0xd9403ae3d44b3698,
        0xd9403ae3d44b3698,
        0xd9403ae3d44b3698,
        0xd9403ae3d44b3698,
    ],
    [
        0xd6474426e21d5099,
        0xd6474426e21d5099,
        0xd6474426e21d5099,
        0xd6474426e21d5099,
    ],
    [
        0xe3be301f31f0a413,
        0xe3be301f31f0a413,
        0xe3be301f31f0a413,
        0xe3be301f31f0a413,
    ],
    [
        0x3ae5b0786ae713a3,
        0x6026b80138fdaea7,
        0x3ae5b0786ae713a3,
        0x6026b80138fdaea7,
    ],
    [
        0xe594d7bafd9878eb,
        0xe594d7bafd9878eb,
        0xe594d7bafd9878eb,
        0xe594d7bafd9878eb,
    ],
    [
        0xa7c9e2ecd8b3a9d8,
        0x0f46f3e5edffd27d,
        0xa7c9e2ecd8b3a9d8,
        0x0f46f3e5edffd27d,
    ],
    [
        0xd85812f2f7d5cdae,
        0xd85812f2f7d5cdae,
        0xd85812f2f7d5cdae,
        0xd85812f2f7d5cdae,
    ],
    [
        0xec574f421ac83ee6,
        0xec574f421ac83ee6,
        0xec574f421ac83ee6,
        0xec574f421ac83ee6,
    ],
];
/// The emoji subset has no glyph for the Arabic, Devanagari, Hebrew and combining texts, so
/// their marks are `.notdef`. harfrust places those marks as HarfBuzz 15.2.0 does (`hb-shape`
/// on the fixture): Arabic marks 10.58 px right and 1.06 px up, Devanagari ones 10.59 px left,
/// Hebrew and combining ones 1.06 px up or down. rustybuzz 0.20.1 placed them 21.17 px left
/// (Devanagari, combining) or not at all. Ids, clusters and advances are unchanged.
const NOTO_PINS: [[u64; 4]; 10] = [
    [
        0x1a5e27b8bebd4cbb,
        0x1a5e27b8bebd4cbb,
        0x1a5e27b8bebd4cbb,
        0x1a5e27b8bebd4cbb,
    ],
    [
        0xffae7ee3b6d50f24,
        0xffae7ee3b6d50f24,
        0xffae7ee3b6d50f24,
        0xffae7ee3b6d50f24,
    ],
    [
        0x6c80b0008baf37e0,
        0x6c80b0008baf37e0,
        0x6c80b0008baf37e0,
        0x6c80b0008baf37e0,
    ],
    [
        0x7e44f67dd85de5cf,
        0x7e44f67dd85de5cf,
        0x7e44f67dd85de5cf,
        0x7e44f67dd85de5cf,
    ],
    [
        0x33622739207fcb6b,
        0x33622739207fcb6b,
        0x33622739207fcb6b,
        0x33622739207fcb6b,
    ],
    [
        0x8ec80c1a92e36071,
        0xf4e07996e1c2cf2c,
        0x8ec80c1a92e36071,
        0xf4e07996e1c2cf2c,
    ],
    [
        0x329259065866876e,
        0x329259065866876e,
        0x329259065866876e,
        0x329259065866876e,
    ],
    [
        0x8dd6f41f75e8f121,
        0x2cfe447be7ed8c4d,
        0x8dd6f41f75e8f121,
        0x2cfe447be7ed8c4d,
    ],
    [
        0x3bd52a72b0c8a03b,
        0x3bd52a72b0c8a03b,
        0x3bd52a72b0c8a03b,
        0x3bd52a72b0c8a03b,
    ],
    [
        0xd634292e9018b976,
        0xd634292e9018b976,
        0xd634292e9018b976,
        0xd634292e9018b976,
    ],
];
const MPLUS_PINS: [[u64; 4]; 10] = [
    [
        0x4150985015c3fcb9,
        0x4150985015c3fcb9,
        0x4150985015c3fcb9,
        0x4150985015c3fcb9,
    ],
    [
        0x15cb238b3f3a89e6,
        0x15cb238b3f3a89e6,
        0x15cb238b3f3a89e6,
        0x15cb238b3f3a89e6,
    ],
    [
        0xd9403ae3d44b3698,
        0xd9403ae3d44b3698,
        0xd9403ae3d44b3698,
        0xd9403ae3d44b3698,
    ],
    [
        0xedf0065deec90139,
        0xedf0065deec90139,
        0xedf0065deec90139,
        0xedf0065deec90139,
    ],
    [
        0x3c0d91d91c0b4bf9,
        0x3c0d91d91c0b4bf9,
        0x3c0d91d91c0b4bf9,
        0x3c0d91d91c0b4bf9,
    ],
    [
        0x3ae5b0786ae713a3,
        0x6026b80138fdaea7,
        0x3ae5b0786ae713a3,
        0x6026b80138fdaea7,
    ],
    [
        0xe594d7bafd9878eb,
        0xe594d7bafd9878eb,
        0xe594d7bafd9878eb,
        0xe594d7bafd9878eb,
    ],
    [
        0xf046bed5f9d0df7b,
        0x1262aaa08b1153a6,
        0xf046bed5f9d0df7b,
        0x1262aaa08b1153a6,
    ],
    [
        0xd85812f2f7d5cdae,
        0xd85812f2f7d5cdae,
        0xd85812f2f7d5cdae,
        0xd85812f2f7d5cdae,
    ],
    [
        0x6d99b9d4a09ad267,
        0x6d99b9d4a09ad267,
        0x6d99b9d4a09ad267,
        0x6d99b9d4a09ad267,
    ],
];
const VARIABLE_PINS: [[u64; 4]; 10] = [
    [
        0xc254ed192ae8c125,
        0xc254ed192ae8c125,
        0x374817fd3e3f8089,
        0x374817fd3e3f8089,
    ],
    [
        0x618a4c8e52493186,
        0x618a4c8e52493186,
        0xa522dbcef49e051f,
        0xa522dbcef49e051f,
    ],
    [
        0xd9403ae3d44b3698,
        0xd9403ae3d44b3698,
        0x20b097989156381f,
        0x20b097989156381f,
    ],
    [
        0xd6474426e21d5099,
        0xd6474426e21d5099,
        0x86ce35f1f7c437b4,
        0x86ce35f1f7c437b4,
    ],
    [
        0xe3be301f31f0a413,
        0xe3be301f31f0a413,
        0x7a104df48f71da45,
        0x7a104df48f71da45,
    ],
    [
        0x3ae5b0786ae713a3,
        0x6026b80138fdaea7,
        0xda26cef4147e304a,
        0xb4fb063b5b01bb37,
    ],
    [
        0xe594d7bafd9878eb,
        0xe594d7bafd9878eb,
        0x55bf3ae206ab4333,
        0x55bf3ae206ab4333,
    ],
    [
        0xa7c9e2ecd8b3a9d8,
        0x0f46f3e5edffd27d,
        0x79d6d2a1b0ba3afb,
        0x6f96f93b17306164,
    ],
    [
        0xd85812f2f7d5cdae,
        0xd85812f2f7d5cdae,
        0xd791297b80e5648a,
        0xd791297b80e5648a,
    ],
    [
        0xec574f421ac83ee6,
        0xec574f421ac83ee6,
        0xf2c1f10ec3e7dcea,
        0xf2c1f10ec3e7dcea,
    ],
];

#[test]
fn shaping_corpus_matches_its_pins() {
    use crate::test_support::{full_bytes, latin_bytes, noto_colrv1_bytes, variable_latin_bytes};
    let load = |bytes: Vec<u8>| Font::from_bytes(bytes, 0).expect("fixture font");
    let mut differ = corpus_differences("latin", load(latin_bytes()), &LATIN_PINS);
    differ.extend(corpus_differences(
        "noto",
        load(noto_colrv1_bytes()),
        &NOTO_PINS,
    ));
    differ.extend(corpus_differences("mplus", load(full_bytes()), &MPLUS_PINS));
    let variable = load(variable_latin_bytes());
    differ.extend(corpus_differences("variable", variable, &VARIABLE_PINS));
    assert!(differ.is_empty(), "shaping changed: {differ:?}");
}

/// FNV-1a over script tags, and the tags as text for a failure message.
fn scripts_hash(tags: &[u32]) -> (u64, Vec<String>) {
    let h = tags
        .iter()
        .fold(FNV_OFFSET, |h, tag| fnv1a(h, &tag.to_be_bytes()));
    let text = tags
        .iter()
        .map(|t| String::from_utf8_lossy(&t.to_be_bytes()).into_owned())
        .collect();
    (h, text)
}

/// The script [`shape_run`] shapes each run with, read through its test seam: once per run of
/// each text with one font, and once per run of [`shape_text`] with the fixture collection,
/// where a text in several fonts is several runs. Both give one run per script: the font runs
/// of the collection split at script changes too, so the two lists are the same.
#[test]
fn corpus_run_scripts_match_their_pins() {
    let mut one = FontCollection::single(font());
    take_run_scripts();
    for (_, text) in CORPUS {
        paragraph(&mut one, text, 400, false);
    }
    let (h, tags) = scripts_hash(&take_run_scripts());
    assert_eq!(h, 0x6b5f_95cb_674b_ed8c, "one font: {tags:?}");
    let (mut fonts, _) = crate::test_support::fixture_collection(None);
    for (_, text) in CORPUS {
        let config = ShapeConfig::paragraph(CORPUS_PX, 400, true);
        shape_text(&mut fonts, &mut Shaper::new(), text, config);
    }
    let (h, tags) = scripts_hash(&take_run_scripts());
    assert_eq!(h, 0x6b5f_95cb_674b_ed8c, "collection: {tags:?}");
}

/// The Mac fonts of the spike, read where this machine has them: Arabic, Devanagari, Hebrew
/// and the variable system font. Pinned on harfrust 0.16.2 and macOS 27.3. Two rows differ
/// from rustybuzz 0.20.1's: Kohinoor's Hebrew, whose `.notdef` marks harfrust moves 12.95 px
/// up or down as HarfBuzz 15.2.0 does; and SFNS's Cyrillic and Greek and digits at 700,
/// whose advances now equal HarfBuzz 15.2.0's (`hb-shape --variations=wght=700`), where
/// rustybuzz applied the varied `GPOS` adjustments differently (the unshaped advances and the
/// normalised coordinates of both crates are equal).
/// Geeza's `cyrillic_greek`, `japanese` and `mixed` rows and Kohinoor's `cyrillic_greek` and
/// `mixed` rows are recorded with runs split by script (see [`corpus_hashes`]): ids, clusters
/// and offsets as one run gives them, x positions within 2e-5 px.
const MAC_FONTS: [(&str, &str, [[u64; 4]; 10]); 4] = [
    (
        "geeza",
        "/System/Library/Fonts/GeezaPro.ttc",
        [
            [
                0x470351bca2dd9acf,
                0x470351bca2dd9acf,
                0x470351bca2dd9acf,
                0x470351bca2dd9acf,
            ],
            [
                0x9447a58abf604cd7,
                0x9447a58abf604cd7,
                0x9447a58abf604cd7,
                0x9447a58abf604cd7,
            ],
            [
                0x64e0b33bea17a631,
                0x64e0b33bea17a631,
                0x64e0b33bea17a631,
                0x64e0b33bea17a631,
            ],
            [
                0x6d534c7d95f2e2c8,
                0x6d534c7d95f2e2c8,
                0x6d534c7d95f2e2c8,
                0x6d534c7d95f2e2c8,
            ],
            [
                0x43c32512b682828e,
                0x43c32512b682828e,
                0x43c32512b682828e,
                0x43c32512b682828e,
            ],
            [
                0x34c03b421b2356b8,
                0x51c66c53a42ffd2d,
                0x34c03b421b2356b8,
                0x51c66c53a42ffd2d,
            ],
            [
                0x5fa4133f7c77e1ba,
                0x5fa4133f7c77e1ba,
                0x5fa4133f7c77e1ba,
                0x5fa4133f7c77e1ba,
            ],
            [
                0x05c626a5f8f95186,
                0x7da4ca1d0be1676a,
                0x05c626a5f8f95186,
                0x7da4ca1d0be1676a,
            ],
            [
                0x755a42a71ee8d9bc,
                0x755a42a71ee8d9bc,
                0x755a42a71ee8d9bc,
                0x755a42a71ee8d9bc,
            ],
            [
                0x71b3183c342aa856,
                0x71b3183c342aa856,
                0x71b3183c342aa856,
                0x71b3183c342aa856,
            ],
        ],
    ),
    (
        "kohinoor",
        "/System/Library/Fonts/Kohinoor.ttc",
        [
            [
                0x2bb7ce541c56bb34,
                0x2bb7ce541c56bb34,
                0x2bb7ce541c56bb34,
                0x2bb7ce541c56bb34,
            ],
            [
                0x7099919173ba9817,
                0x7099919173ba9817,
                0x7099919173ba9817,
                0x7099919173ba9817,
            ],
            [
                0xc777d784af882ea3,
                0xc777d784af882ea3,
                0xc777d784af882ea3,
                0xc777d784af882ea3,
            ],
            [
                0x37d1708c8df8b24d,
                0x37d1708c8df8b24d,
                0x37d1708c8df8b24d,
                0x37d1708c8df8b24d,
            ],
            [
                0xb500fe545c1be733,
                0xb500fe545c1be733,
                0xb500fe545c1be733,
                0xb500fe545c1be733,
            ],
            [
                0x374c74dda2aea9cd,
                0x25960ea19e8be299,
                0x374c74dda2aea9cd,
                0x25960ea19e8be299,
            ],
            [
                0x85e60cdc61fddd43,
                0x85e60cdc61fddd43,
                0x85e60cdc61fddd43,
                0x85e60cdc61fddd43,
            ],
            [
                0xae7e65ef6b53c13e,
                0xde320b7675a74cc2,
                0xae7e65ef6b53c13e,
                0xde320b7675a74cc2,
            ],
            [
                0x61325abdb8383bc6,
                0x61325abdb8383bc6,
                0x61325abdb8383bc6,
                0x61325abdb8383bc6,
            ],
            [
                0x208fab3a75eecb4c,
                0x208fab3a75eecb4c,
                0x208fab3a75eecb4c,
                0x208fab3a75eecb4c,
            ],
        ],
    ),
    (
        "sf_hebrew",
        "/System/Library/Fonts/SFHebrew.ttf",
        [
            [
                0x2e68efb244f3aad7,
                0x2e68efb244f3aad7,
                0xdf1309c30aca387f,
                0xdf1309c30aca387f,
            ],
            [
                0x25fcd1d5a301c258,
                0x25fcd1d5a301c258,
                0x3a10b305d14e792a,
                0x3a10b305d14e792a,
            ],
            [
                0xa5635ba21821ba02,
                0xa5635ba21821ba02,
                0x202569dc82ce08b2,
                0x202569dc82ce08b2,
            ],
            [
                0x1f407e7f51a77be2,
                0x1f407e7f51a77be2,
                0x1f407e7f51a77be2,
                0x1f407e7f51a77be2,
            ],
            [
                0xf5ffa7b63e9ccd35,
                0xf5ffa7b63e9ccd35,
                0xd0afd98c92c81935,
                0xd0afd98c92c81935,
            ],
            [
                0xc71552a1de41755c,
                0x1f5d5e8a584b8fe0,
                0xc6edae814303f7bc,
                0x06d03fec6a1b6ea0,
            ],
            [
                0x56d3461ea3772b45,
                0x56d3461ea3772b45,
                0x421cb9bb33f12405,
                0x421cb9bb33f12405,
            ],
            [
                0x7e3e41e7eeeafcb0,
                0xbc740579d02ca316,
                0x9f1256e34891b060,
                0x32647e12b805d065,
            ],
            [
                0x93212241b485e7b3,
                0x93212241b485e7b3,
                0xbe9e4e7be1c22233,
                0xbe9e4e7be1c22233,
            ],
            [
                0x74fd318ce738253a,
                0x74fd318ce738253a,
                0xbe1c720c05771e3a,
                0xbe1c720c05771e3a,
            ],
        ],
    ),
    (
        "sfns",
        "/System/Library/Fonts/SFNS.ttf",
        [
            [
                0x4a899d311d9454ce,
                0x4a899d311d9454ce,
                0x68affcdc77a9466c,
                0x68affcdc77a9466c,
            ],
            [
                0xcbfffc84304051fe,
                0xcbfffc84304051fe,
                0x99c46d10eb0d42ea,
                0x99c46d10eb0d42ea,
            ],
            [
                0x8137347a2f7eb6f8,
                0x8137347a2f7eb6f8,
                0x037aba944e458e46,
                0x037aba944e458e46,
            ],
            [
                0x1f407e7f51a77be2,
                0x1f407e7f51a77be2,
                0x1f407e7f51a77be2,
                0x1f407e7f51a77be2,
            ],
            [
                0xafad624ab6fbedec,
                0xafad624ab6fbedec,
                0x09a6c5e0cc68de8f,
                0x09a6c5e0cc68de8f,
            ],
            [
                0x2fe16c24bce5877b,
                0x9d6b62361da10977,
                0x418b58256f36a47b,
                0x4d3983c9a4408b77,
            ],
            [
                0x25e3573775ea979e,
                0x25e3573775ea979e,
                0x12048433e95f945e,
                0x12048433e95f945e,
            ],
            [
                0xd5193a1314710d52,
                0x3673b92c3cf73cce,
                0x1661af284fa19b92,
                0x01de639f60882fce,
            ],
            [
                0xccaaaa64550047a6,
                0xccaaaa64550047a6,
                0x4063c92b4fb98f1d,
                0x4063c92b4fb98f1d,
            ],
            [
                0x7d40b450ace432dd,
                0x7d40b450ace432dd,
                0xa5ed1d87d9acc55e,
                0xa5ed1d87d9acc55e,
            ],
        ],
    ),
];

/// The corpus on the Mac fonts. Ignored: the fonts are the system's, and change with it.
/// Run with `cargo test -p framebind-text mac_fonts -- --ignored`.
#[test]
#[ignore = "reads this Mac's system fonts"]
fn mac_fonts_shape_the_corpus_as_pinned() {
    let mut differ = Vec::new();
    for (name, path, pins) in &MAC_FONTS {
        match Font::load_file(std::path::Path::new(path)) {
            Ok(font) => differ.extend(corpus_differences(name, font, pins)),
            Err(crate::TextError::Io(std::io::ErrorKind::NotFound)) => {
                println!("{name}: not on this machine, skipped");
            }
            Err(e) => panic!("{name}: {e}"),
        }
    }
    assert!(differ.is_empty(), "shaping changed: {differ:?}");
}

/// One kept buffer shapes every corpus case as a new buffer does, with the paragraph flags
/// set on some runs and not on others: what a run sets (text, flags, direction, script)
/// does not reach the next.
#[test]
fn a_kept_buffer_shapes_as_a_fresh_one() {
    use crate::test_support::{full_bytes, noto_colrv1_bytes, variable_latin_bytes};
    let fonts = [full_bytes(), noto_colrv1_bytes(), variable_latin_bytes()]
        .map(|bytes| Font::from_bytes(bytes, 0).expect("fixture font"));
    let mut kept = Shaper::new();
    let texts = CORPUS.iter().map(|(_, text)| *text).chain(["\u{301}a"]);
    for (font, text) in fonts
        .iter()
        .flat_map(|f| texts.clone().map(move |t| (f, t)))
    {
        for (k, (weight, ltr)) in CORPUS_CASES.into_iter().enumerate() {
            let config = ShapeConfig {
                starts_paragraph: k % 2 == 0,
                ends_paragraph: k < 2,
                ..ShapeConfig::paragraph(CORPUS_PX, weight, ltr)
            };
            let in_kept = shape_run(&mut kept, font, 0, text, config);
            let in_new = shape_run(&mut Shaper::new(), font, 0, text, config);
            assert_eq!(run_hash(&in_kept), run_hash(&in_new), "{text:?} case {k}");
        }
    }
}

/// A combining mark that starts a paragraph is drawn on a dotted circle (U+25CC), as HarfBuzz
/// draws it with `BEGINNING_OF_TEXT`; the same mark at the start of a later run of the
/// paragraph is not.
#[test]
fn a_leading_mark_gets_a_dotted_circle() {
    use crate::test_support::full_bytes;
    use crate::wrap::TextStyle;
    let font = Font::from_bytes(full_bytes(), 0).expect("font");
    let circle = shape(&font, "\u{25CC}", CORPUS_PX)[0].id;
    let first = |config: ShapeConfig| {
        shape_run(&mut Shaper::new(), &font, 0, "\u{301}a", config).glyphs[0]
            .glyph
            .id
    };
    let paragraph = ShapeConfig::paragraph(CORPUS_PX, 400, true);
    assert_eq!(first(paragraph), circle);
    let later_run = ShapeConfig {
        starts_paragraph: false,
        ..paragraph
    };
    assert_ne!(first(later_run), circle);
    // A painter's layout shapes a paragraph as a paragraph.
    let mut painter = crate::TextPainter::new(Font::from_bytes(full_bytes(), 0).expect("font"));
    let layout = painter.layout("\u{301}a", &TextStyle::default(), None);
    assert_eq!(layout.lines[0].glyphs[0].id, circle);
}

/// A run whose shaping panics with its text in the buffer retires its font and comes back
/// empty; the kept buffer then shapes the next run, in another font, as a new buffer does.
#[test]
fn a_kept_buffer_is_reusable_after_a_panic() {
    use crate::test_support::{full_bytes, latin_bytes};
    let doomed = Font::from_bytes(full_bytes(), 0).expect("font");
    let other = Font::from_bytes(latin_bytes(), 0).expect("font");
    let config = ShapeConfig::paragraph(CORPUS_PX, 400, true);
    let mut kept = Shaper::new();
    let text = CORPUS[0].1;
    assert!(
        !shape_run(&mut kept, &doomed, 0, text, config)
            .glyphs
            .is_empty()
    );
    panic_in_next_shaping();
    assert!(
        shape_run(&mut kept, &doomed, 0, text, config)
            .glyphs
            .is_empty()
    );
    assert!(doomed.is_retired(), "the panic retired the font");
    let in_kept = shape_run(&mut kept, &other, 0, text, config);
    let in_new = shape_run(&mut Shaper::new(), &other, 0, text, config);
    assert_eq!(run_hash(&in_kept), run_hash(&in_new));
}

/// Of a paragraph shaped in several font runs, the first run starts it and the last ends it;
/// the runs between do neither.
#[test]
fn only_outer_runs_start_or_end_a_paragraph() {
    let (mut fonts, _) = crate::test_support::fixture_collection(None);
    let text = "Hi \u{65E5}\u{672C} there \u{1F600} end";
    let runs = fonts.itemise(text).len();
    assert!(runs >= 3, "{runs} runs");
    take_run_edges();
    let config = ShapeConfig::paragraph(CORPUS_PX, 400, true);
    shape_text(&mut fonts, &mut Shaper::new(), text, config);
    let mut want = vec![(false, false); runs];
    want[0].0 = true;
    want[runs - 1].1 = true;
    assert_eq!(take_run_edges(), want);
}

/// A paragraph shaped in chunks starts with its first chunk and ends with its last.
#[test]
fn a_chunked_paragraph_starts_and_ends_once() {
    let mut painter = crate::TextPainter::new(font());
    painter.paras_mut().set_chunk_bytes(64);
    let text = "The quick brown fox jumps over the lazy dog. ".repeat(8);
    take_run_edges();
    painter.layout(&text, &crate::wrap::TextStyle::default(), None);
    let edges = take_run_edges();
    assert!(edges.len() >= 3, "{} chunks", edges.len());
    let last = edges.len() - 1;
    for (k, edge) in edges.into_iter().enumerate() {
        assert_eq!(edge, (k == 0, k == last), "chunk {k}");
    }
}

/// A sensitive layout shapes in a buffer of its own: the painter's kept buffer still holds
/// what the last plain layout left there, and none of the secret's glyphs.
#[test]
fn a_sensitive_layout_leaves_the_kept_buffer_alone() {
    use crate::wrap::TextStyle;
    let mut painter = crate::TextPainter::new(font());
    painter.layout("plain", &TextStyle::default(), None);
    let before = painter.kept_shaper().glyph_ids();
    assert_eq!(before.len(), 5);
    let secret = TextStyle {
        sensitive: true,
        ..TextStyle::default()
    };
    painter.layout("hunter2", &secret, None);
    assert_eq!(painter.kept_shaper().glyph_ids(), before);
}

/// A wipe drops the kept buffer: nothing of the last plain run (its glyph ids, which the
/// font's `cmap` maps back to the text) is left in the painter after a lock.
#[test]
fn a_wipe_leaves_the_kept_buffer_empty() {
    use crate::wrap::TextStyle;
    let mut painter = crate::TextPainter::new(font());
    painter.layout("plain", &TextStyle::default(), None);
    assert_eq!(painter.kept_shaper().glyph_ids().len(), 5);
    painter.wipe();
    assert!(painter.kept_shaper().glyph_ids().is_empty());
}

/// What a shaper's wipe leaves: every item the buffer held reads zero, and it shows as many
/// as the most it held (the text's characters, which a ligature makes more than its glyphs).
#[test]
fn a_wiped_shaper_holds_only_zeros() {
    let mut shaper = Shaper::sensitive();
    let config = ShapeConfig::paragraph(CORPUS_PX, 400, true);
    let text = "office, fiffle: hunter2";
    let run = shape_run(&mut shaper, &font(), 0, text, config);
    assert!(!run.glyphs.is_empty());
    assert!(
        shaper.glyph_ids().iter().any(|&id| id != 0),
        "the run left glyphs"
    );
    take_wiped_buffers();
    shaper.wipe();
    assert_eq!(take_wiped_buffers().len(), 1);
    let items = shaper.glyph_ids();
    assert!(items.len() >= text.chars().count(), "{} items", items.len());
    assert!(items.iter().all(|&id| id == 0));
}

/// A sensitive layout shapes in a buffer of its own, which is zeroed when the layout returns.
#[test]
fn a_sensitive_layout_leaves_a_zero_buffer() {
    use crate::wrap::TextStyle;
    let mut painter = crate::TextPainter::new(font());
    let secret = TextStyle {
        sensitive: true,
        ..TextStyle::default()
    };
    let text = "hunter2 and more";
    take_wiped_buffers();
    painter.layout(text, &secret, None);
    let wiped = take_wiped_buffers();
    assert!(wiped.iter().all(|&(_, used)| used == 0), "{wiped:?}");
    let longest = wiped.iter().map(|&(items, _)| items).max();
    assert!(longest >= Some(text.chars().count()), "{wiped:?}");
}

/// A longer run grows harfrust's lists, which frees the blocks they had: the buffer is wiped
/// between runs, before the new run's text is pushed in.
#[test]
fn a_sensitive_shaper_wipes_before_each_run() {
    let mut shaper = Shaper::sensitive();
    let config = ShapeConfig::paragraph(CORPUS_PX, 400, true);
    shape_run(&mut shaper, &font(), 0, "ab", config);
    take_wiped_buffers();
    shape_run(
        &mut shaper,
        &font(),
        0,
        "a much longer second run of text",
        config,
    );
    let wiped = take_wiped_buffers();
    let first = wiped.first().copied();
    assert!(
        first.is_some_and(|(items, used)| items >= 2 && used == 0),
        "{wiped:?}"
    );
}

/// A panic that unwinds through a layout skips any call made after the shaping: the buffer wipes
/// itself when it drops.
#[test]
fn a_sensitive_shaper_is_wiped_on_unwind() {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    let text = "hunter2";
    let unwound = catch_unwind(AssertUnwindSafe(|| {
        let mut shaper = Shaper::sensitive();
        let config = ShapeConfig::paragraph(CORPUS_PX, 400, true);
        shape_run(&mut shaper, &font(), 0, text, config);
        take_wiped_buffers();
        panic!("the shaper's owner unwinds");
    }));
    assert!(unwound.is_err());
    let wiped = take_wiped_buffers();
    assert!(
        wiped
            .iter()
            .any(|&(items, used)| items >= text.len() && used == 0),
        "{wiped:?}"
    );
}

/// A sensitive run's buffer is made with room for twice its text and a little more before the
/// text is pushed in, so harfrust's own growth while it shapes rarely frees a block that holds
/// the run; the wipe zeroes all of that room. A plain run is not given any.
#[test]
fn a_sensitive_run_has_room_before_shaping() {
    let config = ShapeConfig::paragraph(CORPUS_PX, 400, true);
    let before = reserved_runs();
    shape_run(&mut Shaper::new(), &font(), 0, "plain", config);
    assert_eq!(reserved_runs(), before);
    let mut shaper = Shaper::sensitive();
    let text = "hunter2";
    shape_run(&mut shaper, &font(), 0, text, config);
    assert_eq!(reserved_runs(), before + 1);
    take_wiped_buffers();
    shaper.wipe();
    let wiped = take_wiped_buffers();
    let room = 2 * text.chars().count() + SENSITIVE_ROOM_SLACK;
    assert_eq!(wiped, [(room, 0)]);
}

/// The painter's kept buffer, which holds the last plain run, is wiped before it is dropped.
#[test]
fn clearing_the_text_caches_wipes_the_kept_buffer() {
    use crate::wrap::TextStyle;
    let mut painter = crate::TextPainter::new(font());
    let text = "plain text";
    painter.layout(text, &TextStyle::default(), None);
    take_wiped_buffers();
    painter.clear_text_caches();
    let wiped = take_wiped_buffers();
    assert!(
        wiped
            .iter()
            .any(|&(items, used)| items >= text.len() && used == 0),
        "{wiped:?}"
    );
}

/// Emoji take the script of the text before them (they are Common), so an emoji font's run
/// may be shaped as Latin, Devanagari or Arabic: each gives the glyphs the shaper's own guess
/// (no script) gives.
#[test]
fn emoji_shape_the_same_under_any_script() {
    use crate::test_support::noto_colrv1_bytes;
    use harfrust::Script;
    let font = Font::from_bytes(noto_colrv1_bytes(), 0).expect("the Noto subset parses");
    let texts = [
        "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
        "\u{1F44D}\u{1F3FD}",
        "1\u{FE0F}\u{20E3}",
        "\u{1F600}\u{1F600}",
    ];
    let config = ShapeConfig::paragraph(CORPUS_PX, 400, true);
    for text in texts {
        let shaped = |script| {
            let context = RunContext {
                script,
                ..RunContext::NONE
            };
            run_hash(&shape_run_in_context(
                &mut Shaper::new(),
                &font,
                0,
                text,
                config,
                context,
            ))
        };
        let guessed = shaped(Script::COMMON);
        for script in [
            Script::LATIN,
            Script::DEVANAGARI,
            Script::ARABIC,
            Script::HAN,
        ] {
            assert_eq!(shaped(script), guessed, "{script:?}");
        }
    }
}

/// The shaper's buffer holds no context once a run is shaped: a kept buffer would hold the
/// text around the last run, and a sensitive layout's own buffer is dropped with it.
#[test]
fn a_shaped_run_leaves_no_context_behind() {
    let font = crate::test_support::full_bytes();
    let mut fonts = FontCollection::single(Font::from_bytes(font, 0).expect("M+ 1p parses"));
    let mut shaper = Shaper::new();
    take_run_contexts();
    let config = ShapeConfig::paragraph(CORPUS_PX, 400, true);
    shape_text(&mut fonts, &mut shaper, "Hello мир, good day", config);
    let given = take_run_contexts();
    assert!(
        given
            .iter()
            .any(|(before, _, after)| !before.is_empty() && !after.is_empty()),
        "the middle run is shaped with text on both sides"
    );
    assert!(shaper.buffer.pre_context_codepoints().is_empty());
    assert!(shaper.buffer.post_context_codepoints().is_empty());
}

/// A run takes the script the itemiser's rule gives, not the shaper's guess: digits after a
/// chunk cut that followed Cyrillic are shaped as Cyrillic, where the shaper alone finds no
/// script in them.
#[test]
fn a_run_is_shaped_with_the_rule_script() {
    let font = crate::test_support::full_bytes();
    let mut fonts = FontCollection::single(Font::from_bytes(font, 0).expect("M+ 1p parses"));
    let after_cyrillic = Carry {
        script: Some(harfrust::Script::CYRILLIC),
        ..Carry::default()
    };
    let config = ShapeConfig::paragraph(CORPUS_PX, 400, true);
    take_run_scripts();
    let around = Around::default();
    shape_text_after(
        &mut fonts,
        &mut Shaper::new(),
        "42 ",
        config,
        after_cyrillic,
        around,
    );
    let (_, tags) = scripts_hash(&take_run_scripts());
    assert_eq!(tags, ["Cyrl"]);
}

/// A note line in Japanese, many runs of Han, Hiragana and Katakana by turns.
const JAPANESE_LINE: &str = "日本語のテキストです。これはメモの文章で、毎日書きます。";

/// A font builds one shape plan per script it shapes, not one per run: a Japanese line is many
/// runs of three scripts, and shaping it again builds none.
#[test]
fn a_paragraph_builds_one_plan_per_script() {
    let font = Font::from_bytes(crate::test_support::full_bytes(), 0).expect("M+ 1p parses");
    let mut fonts = FontCollection::single(font);
    let config = ShapeConfig::paragraph(CORPUS_PX, 400, true);
    take_run_scripts();
    let before = plan_builds();
    shape_text(&mut fonts, &mut Shaper::new(), JAPANESE_LINE, config);
    let runs = take_run_scripts();
    let mut scripts = runs.clone();
    scripts.sort_unstable();
    scripts.dedup();
    assert!(runs.len() > scripts.len(), "{} runs", runs.len());
    assert_eq!(plan_builds() - before, scripts.len() as u64);
    shape_text(&mut fonts, &mut Shaper::new(), JAPANESE_LINE, config);
    assert_eq!(plan_builds() - before, scripts.len() as u64, "none again");
}

/// A font keeps at most [`plans::MAX_SHAPE_PLANS`] plans: one more replaces the oldest, which
/// is built again when its script comes back, while the others are found.
#[test]
fn plans_past_the_bound_replace_the_oldest() {
    use harfrust::{Direction, Script};
    use plans::{MAX_SHAPE_PLANS, ShapePlans};
    let font = Font::from_bytes(crate::test_support::full_bytes(), 0).expect("M+ 1p parses");
    let kept = ShapePlans::default();
    let scripts = [
        Script::LATIN,
        Script::CYRILLIC,
        Script::GREEK,
        Script::HAN,
        Script::HIRAGANA,
        Script::KATAKANA,
        Script::ARABIC,
        Script::HEBREW,
        Script::DEVANAGARI,
    ];
    assert!(scripts.len() > MAX_SHAPE_PLANS);
    let plan_for = |script: Script| {
        font.call(|model| {
            kept.get(model, Some(script), Direction::LeftToRight);
        })
        .expect("the font is not retired");
    };
    for script in scripts {
        plan_for(script);
    }
    assert_eq!(kept.len(), MAX_SHAPE_PLANS);
    let before = plan_builds();
    plan_for(scripts[1]);
    assert_eq!(plan_builds(), before, "a kept plan is found");
    plan_for(scripts[0]);
    assert_eq!(plan_builds(), before + 1, "the oldest was replaced");
    assert_eq!(kept.len(), MAX_SHAPE_PLANS);
}

/// The painter's wipe drops every font's shape plans, and so does a font's retirement.
#[test]
fn wipe_and_retirement_drop_the_plans() {
    let font = Font::from_bytes(crate::test_support::full_bytes(), 0).expect("M+ 1p parses");
    let mut painter = crate::TextPainter::with_collection(FontCollection::single(font));
    let plans = |p: &crate::TextPainter| p.fonts().font(0).map(|f| f.shape_plans().len());
    painter.layout(JAPANESE_LINE, &crate::TextStyle::default(), None);
    assert_eq!(plans(&painter), Some(3));
    painter.wipe();
    assert_eq!(plans(&painter), Some(0));
    painter.layout("Hello мир", &crate::TextStyle::default(), None);
    assert_eq!(plans(&painter), Some(2));
    let fonts = painter.fonts();
    let primary = fonts.font(0).expect("the primary font");
    primary.retire_by_panic();
    assert_eq!(primary.shape_plans().len(), 0);
}

/// A panic while a run is shaped leaves no context in the buffer: the wipe runs after the
/// call into the font, outside its panic boundary.
#[test]
fn a_panic_leaves_no_context_behind() {
    let font = Font::from_bytes(crate::test_support::full_bytes(), 0).expect("M+ 1p parses");
    let mut fonts = FontCollection::single(font);
    let mut shaper = Shaper::new();
    let config = ShapeConfig::paragraph(CORPUS_PX, 400, true);
    panic_in_next_shaping();
    let run = shape_text(&mut fonts, &mut shaper, "Hello мир, good day", config);
    assert!(run.glyphs.is_empty(), "the panic retired the only font");
    assert!(shaper.buffer.pre_context_codepoints().is_empty());
    assert!(shaper.buffer.post_context_codepoints().is_empty());
}

/// A fallback font that a panic retires in one group of runs draws nothing in its later
/// groups of the same text, and the runs of other fonts between them still draw.
#[test]
fn a_retired_fallback_skips_its_later_runs() {
    let (mut fonts, _) = crate::test_support::fixture_collection(None);
    let text = "\u{65E5}\u{672C} text \u{65E5}\u{672C}";
    let fonts_of_runs: Vec<u32> = fonts.itemise(text).into_iter().map(|(_, f)| f).collect();
    let cjk = fonts_of_runs[0];
    assert_eq!(
        fonts_of_runs,
        [cjk, 0, cjk],
        "two groups of the fallback font"
    );
    let config = ShapeConfig::paragraph(CORPUS_PX, 400, true);
    panic_in_next_shaping();
    let run = shape_text(&mut fonts, &mut Shaper::new(), text, config);
    assert!(fonts.is_retired(cjk), "the panic retired the fallback font");
    assert!(!run.glyphs.is_empty());
    assert!(
        run.glyphs.iter().all(|g| g.glyph.font == 0),
        "only the primary font draws"
    );
}

/// A plan found again becomes the one used last, so a plan the font keeps using outlives
/// plans built after it and not used since.
#[test]
fn a_used_plan_outlives_older_ones() {
    use harfrust::{Direction, Script};
    use plans::{MAX_SHAPE_PLANS, ShapePlans};
    let font = Font::from_bytes(crate::test_support::full_bytes(), 0).expect("M+ 1p parses");
    let kept = ShapePlans::default();
    let scripts = [
        Script::LATIN,
        Script::CYRILLIC,
        Script::GREEK,
        Script::HAN,
        Script::HIRAGANA,
        Script::KATAKANA,
        Script::ARABIC,
        Script::HEBREW,
        Script::DEVANAGARI,
    ];
    let plan_for = |script: Script| {
        font.call(|model| {
            kept.get(model, Some(script), Direction::LeftToRight);
        })
        .expect("the font is not retired");
    };
    for script in &scripts[..MAX_SHAPE_PLANS] {
        plan_for(*script);
    }
    // Latin, the first kept, is used again, then a ninth script comes.
    plan_for(Script::LATIN);
    plan_for(scripts[MAX_SHAPE_PLANS]);
    let before = plan_builds();
    plan_for(Script::LATIN);
    assert_eq!(plan_builds(), before, "the plan used again is kept");
    plan_for(Script::CYRILLIC);
    assert_eq!(plan_builds(), before + 1, "the one used longest ago went");
}
