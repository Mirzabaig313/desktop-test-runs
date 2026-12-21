use super::*;
use crate::fallback::Hint;
use crate::font::{MAX_COLLECTION_FACES, find_postscript};
use crate::test_support::{Reads, full_bytes, latin_bytes};
use crate::{Font, TextPainter};
use framebind_render::color::Rgba;
use framebind_render::scene::Scene;
use framebind_render::testing;
use std::sync::{Arc, Mutex};

type Tables = Vec<([u8; 4], Vec<u8>)>;

fn be16(at: &[u8], i: usize) -> usize {
    usize::from(u16::from_be_bytes([at[i], at[i + 1]]))
}

fn be32(at: &[u8], i: usize) -> usize {
    u32::from_be_bytes([at[i], at[i + 1], at[i + 2], at[i + 3]]) as usize
}

/// The tables of face 0 of a plain sfnt file.
fn tables_of(font: &[u8]) -> Tables {
    (0..be16(font, 4))
        .map(|i| {
            let record = 12 + 16 * i;
            let (at, len) = (be32(font, record + 8), be32(font, record + 12));
            let tag = [
                font[record],
                font[record + 1],
                font[record + 2],
                font[record + 3],
            ];
            (tag, font[at..at + len].to_vec())
        })
        .collect()
}

/// `tables` with the table `tag` set to `data`, in tag order as a table directory needs.
fn with_table(mut tables: Tables, tag: &[u8; 4], data: Vec<u8>) -> Tables {
    tables.retain(|(t, _)| t != tag);
    tables.push((*tag, data));
    tables.sort_by_key(|(t, _)| *t);
    tables
}

/// A `name` table (format 0) of (platform, name id, text): platform 3 is written as UTF-16BE
/// and platform 1 as one byte per character.
fn name_table(names: &[(u16, u16, &str)]) -> Vec<u8> {
    let mut storage = Vec::new();
    let mut records = Vec::new();
    for &(platform, id, text) in names {
        let bytes: Vec<u8> = if platform == 3 {
            text.encode_utf16().flat_map(u16::to_be_bytes).collect()
        } else {
            text.as_bytes().to_vec()
        };
        let encoding = u16::from(platform == 3);
        let language = if platform == 3 { 0x409 } else { 0 };
        for field in [
            platform,
            encoding,
            language,
            id,
            bytes.len() as u16,
            storage.len() as u16,
        ] {
            records.extend(field.to_be_bytes());
        }
        storage.extend(bytes);
    }
    let mut table = Vec::new();
    for field in [0, names.len() as u16, 6 + 12 * names.len() as u16] {
        table.extend(field.to_be_bytes());
    }
    table.extend(records);
    table.extend(storage);
    table
}

/// An `fvar` table with one weight axis and instances of (subfamily name id, PostScript name
/// id).
fn fvar_table(instances: &[(u16, u16)]) -> Vec<u8> {
    let mut table = Vec::new();
    for field in [1, 0, 16, 2, 1, 20, instances.len() as u16, 10] {
        table.extend(u16::to_be_bytes(field));
    }
    table.extend(*b"wght");
    for fixed in [100u32 << 16, 400 << 16, 900 << 16] {
        table.extend(fixed.to_be_bytes());
    }
    table.extend([0, 0, 1, 0]);
    for &(subfamily, postscript) in instances {
        table.extend(subfamily.to_be_bytes());
        table.extend([0, 0]);
        table.extend((400u32 << 16).to_be_bytes());
        table.extend(postscript.to_be_bytes());
    }
    table
}

/// A font collection file whose faces have these tables. The directories come first and the
/// tables after them, each face keeping its own copy.
fn collection(faces: &[Tables]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend(*b"ttcf");
    out.extend(0x0001_0000u32.to_be_bytes());
    out.extend((faces.len() as u32).to_be_bytes());
    let mut directory = 12 + 4 * faces.len();
    let mut offsets = Vec::new();
    for face in faces {
        offsets.push(directory);
        out.extend((directory as u32).to_be_bytes());
        directory += 12 + 16 * face.len();
    }
    let mut data = directory;
    let mut body = Vec::new();
    for face in faces {
        body.extend(0x0001_0000u32.to_be_bytes());
        body.extend((face.len() as u16).to_be_bytes());
        body.extend([0; 6]);
        for (tag, table) in face {
            body.extend(*tag);
            body.extend([0; 4]);
            body.extend((data as u32).to_be_bytes());
            body.extend((table.len() as u32).to_be_bytes());
            data += table.len().next_multiple_of(4);
        }
    }
    for face in faces {
        for (_, table) in face {
            body.extend(table);
            body.resize(body.len().next_multiple_of(4), 0);
        }
    }
    out.extend(body);
    out
}

/// A face of the Latin fixture font, or of the full one that has Japanese, named `name`.
fn face_of(font: &[u8], names: &[(u16, u16, &str)]) -> Tables {
    with_table(tables_of(font), b"name", name_table(names))
}

/// Two faces: the Latin font called "Face-A", and the full font called "Face-B".
fn two_faces() -> Vec<u8> {
    collection(&[
        face_of(&latin_bytes(), &[(3, 6, "Face-A")]),
        face_of(&full_bytes(), &[(3, 6, "Face-B")]),
    ])
}

/// A loader that serves these files and logs the files it was asked for.
fn serving(files: Vec<(&'static str, Vec<u8>)>) -> (Reads, impl FnMut(&str) -> Option<Vec<u8>>) {
    let reads: Reads = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&reads);
    let load = move |file: &str| {
        log.lock().expect("log").push(file.to_owned());
        files
            .iter()
            .find(|(name, _)| *name == file)
            .map(|(_, bytes)| bytes.clone())
    };
    (reads, load)
}

fn entry(file: &str, langs: &[&str]) -> ChainFont {
    ChainFont::new(
        file.to_owned(),
        FaceName::Index(0),
        langs.iter().map(|l| (*l).to_owned()).collect(),
    )
}

fn named(file: &str, name: &str, langs: &[&str]) -> ChainFont {
    let mut font = entry(file, langs);
    font.face = FaceName::PostScript(name.to_owned());
    font
}

/// The Latin font as every file the chain names.
fn latin_chain(
    primary: ChainFont,
    fallbacks: Vec<ChainFont>,
    prefer_lang: Option<&str>,
) -> FontCollection {
    let load = |_: &str| Some(latin_bytes());
    FontCollection::from_chain(primary, fallbacks, prefer_lang, load).expect("a chain")
}

fn files(c: &FontCollection) -> Vec<&str> {
    c.slots.iter().map(|s| s.file.as_str()).collect()
}

#[test]
fn from_chain_keeps_its_order() {
    let fallbacks = vec![entry("a", &[]), entry("b", &[]), entry("c", &[])];
    let c = latin_chain(entry("p", &[]), fallbacks, None);
    assert_eq!(files(&c), ["p", "a", "b", "c"]);
    assert!(c.slots[0].is_loaded());
    assert!(
        c.slots[1..]
            .iter()
            .all(|s| matches!(s.state, State::Unread))
    );
}

#[test]
fn duplicates_merge_their_tags() {
    let fallbacks = vec![
        entry("a", &[]),
        entry("b", &["ja"]),
        entry("a", &["und-Zsye"]),
    ];
    let c = latin_chain(entry("p", &[]), fallbacks, None);
    // One slot for "a", in its first place, with the tag of the later entry.
    assert_eq!(files(&c), ["p", "a", "b"]);
    assert!(c.slots[1].is_emoji());
    assert!(c.slots[2].fits(Hint::CJK));
    // The same file with another face is no duplicate, and nor is the same index of a file
    // named by its PostScript name.
    let fallbacks = vec![
        entry("a", &[]),
        ChainFont::new("a".to_owned(), FaceName::Index(1), vec![]),
        named("a", "A-Regular", &[]),
        named("a", "A-Regular", &["ko"]),
    ];
    let c = latin_chain(entry("p", &[]), fallbacks, None);
    assert_eq!(files(&c), ["p", "a", "a", "a"]);
    assert!(c.slots[3].fits(Hint::CJK));
}

#[test]
fn a_fallback_equal_to_the_primary_is_dropped() {
    let other_face = ChainFont::new("p".to_owned(), FaceName::Index(1), vec![]);
    let fallbacks = vec![entry("p", &["ja"]), other_face, entry("a", &[])];
    let c = latin_chain(entry("p", &[]), fallbacks, None);
    assert_eq!(files(&c), ["p", "p", "a"]);
    assert_eq!(c.slots[1].index, 1);
    // A primary named by PostScript is dropped from the fallbacks by its name and by its face.
    let loader = |_: &str| Some(two_faces());
    let fallbacks = vec![
        named("p", "Face-B", &[]),
        ChainFont::new("p".to_owned(), FaceName::Index(1), vec![]),
        ChainFont::new("p".to_owned(), FaceName::Index(0), vec![]),
    ];
    let c = FontCollection::from_chain(named("p", "Face-B", &[]), fallbacks, None, loader)
        .expect("a chain");
    assert_eq!(files(&c), ["p", "p"]);
    assert_eq!(c.slots[1].index, 0);
}

/// The files of the chain of one tagged entry per language, after two untagged ones.
fn language_files(prefer_lang: Option<&str>) -> Vec<String> {
    let fallbacks = vec![
        entry("u1", &[]),
        entry("ja", &["ja"]),
        entry("hans", &["zh-Hans"]),
        entry("hant", &["zh-Hant"]),
        entry("hk", &["zh-Hant-HK"]),
        entry("ko", &["ko"]),
        entry("u2", &[]),
    ];
    let c = latin_chain(entry("p", &[]), fallbacks, prefer_lang);
    c.slots.iter().skip(1).map(|s| s.file.clone()).collect()
}

#[test]
fn prefer_lang_moves_its_language_first() {
    let given = ["u1", "ja", "hans", "hant", "hk", "ko", "u2"];
    assert_eq!(language_files(None), given);
    // No language matches "en" or "und", and a language the chain lacks changes nothing.
    for lang in ["en", "und", "", "fr-FR"] {
        assert_eq!(language_files(Some(lang)), given, "{lang}");
    }
    let ja = ["ja", "u1", "hans", "hant", "hk", "ko", "u2"];
    assert_eq!(language_files(Some("ja-JP")), ja);
    // Chinese: the script first, then the other script of the language, then the rest.
    let hans = ["hans", "hant", "hk", "u1", "ja", "ko", "u2"];
    assert_eq!(language_files(Some("zh-Hans")), hans);
    assert_eq!(language_files(Some("zh-CN")), hans);
    let hant = ["hant", "hk", "hans", "u1", "ja", "ko", "u2"];
    assert_eq!(language_files(Some("zh-HK")), hant);
    assert_eq!(language_files(Some("zh-Hant")), hant);
    assert_eq!(
        language_files(Some("ko")),
        ["ko", "u1", "ja", "hans", "hant", "hk", "u2"]
    );
}

#[test]
fn a_postscript_face_is_found() {
    let (_, load) = serving(vec![("p", latin_bytes()), ("faces", two_faces())]);
    let fallbacks = vec![named("faces", "Face-B", &[])];
    let mut c = FontCollection::from_chain(entry("p", &[]), fallbacks, None, load).expect("chain");
    // Face 1 of the file is the one with Japanese: the Latin face 0 would leave "日" to the
    // primary font.
    assert_eq!(c.itemise("日"), vec![(0..3, 1)]);
    assert!(c.font(1).is_some());
}

#[test]
fn a_postscript_face_is_found_on_the_worker() {
    let (_, load) = serving(vec![("p", latin_bytes()), ("faces", two_faces())]);
    let fallbacks = vec![named("faces", "Face-B", &[])];
    let mut c = FontCollection::from_chain(entry("p", &[]), fallbacks, None, load).expect("chain");
    let (ready, notified) = std::sync::mpsc::channel();
    c.read_in_background(move || {
        let _ = ready.send(());
    })
    .expect("the worker starts");
    // The primary font has no "日", so the cluster waits for the worker's answer.
    assert_eq!(c.itemise("日"), vec![(0..3, 0)]);
    notified
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("the worker answers");
    assert!(c.poll());
    assert_eq!(c.itemise("日"), vec![(0..3, 1)]);
}

#[test]
fn a_postscript_primary_is_resolved() {
    let (_, load) = serving(vec![("faces", two_faces())]);
    let c = FontCollection::from_chain(named("faces", "Face-B", &[]), vec![], None, load)
        .expect("chain");
    assert_eq!(c.slots[0].index, 1);
    // The primary font is face 1: it has "日" itself.
    assert!(c.coverage(0).is_some_and(|c| c.has('日')));
}

#[test]
fn an_instance_name_finds_its_face() {
    let face_b = with_table(
        face_of(
            &full_bytes(),
            &[(3, 6, "Face-B-Default"), (3, 257, "Face-B-Bold")],
        ),
        b"fvar",
        fvar_table(&[(256, 258), (256, 257)]),
    );
    let ttc = collection(&[face_of(&latin_bytes(), &[(3, 6, "Face-A")]), face_b]);
    let (_, load) = serving(vec![("p", latin_bytes()), ("faces", ttc)]);
    let fallbacks = vec![named("faces", "Face-B-Bold", &[])];
    let mut c = FontCollection::from_chain(entry("p", &[]), fallbacks, None, load).expect("chain");
    assert_eq!(c.itemise("日"), vec![(0..3, 1)]);
}

#[test]
fn a_face_name_beats_an_instance_name() {
    let instance_of_face_0 = with_table(
        face_of(
            &latin_bytes(),
            &[
                (3, 6, "Face-A"),
                (3, 300, "Shared"),
                (3, 301, "Only-Instance"),
            ],
        ),
        b"fvar",
        fvar_table(&[(256, 300), (256, 301)]),
    );
    let ttc = collection(&[
        instance_of_face_0,
        face_of(&full_bytes(), &[(3, 6, "Shared")]),
    ]);
    assert_eq!(find_postscript(&ttc, "Shared"), Some(1));
    // A name only an instance carries gives that instance's face.
    assert_eq!(find_postscript(&ttc, "Only-Instance"), Some(0));
}

#[test]
fn the_first_instance_match_wins() {
    let face = |own: &str| {
        with_table(
            face_of(&latin_bytes(), &[(3, 6, own), (3, 300, "Shared")]),
            b"fvar",
            fvar_table(&[(256, 300)]),
        )
    };
    let ttc = collection(&[face("Face-A"), face("Face-B")]);
    assert_eq!(find_postscript(&ttc, "Shared"), Some(0));
}

#[test]
fn a_macintosh_name_matches_too() {
    let ttc = collection(&[
        face_of(&latin_bytes(), &[(1, 6, "Mac-A")]),
        face_of(&latin_bytes(), &[(1, 4, "Mac-B"), (1, 6, "Mac-B-Face")]),
    ]);
    assert_eq!(find_postscript(&ttc, "Mac-B-Face"), Some(1));
    // Only the PostScript name (id 6) names a face; another name id with the same text does
    // not.
    assert_eq!(find_postscript(&ttc, "Mac-B"), None);
}

#[test]
fn a_single_face_file_has_one_face() {
    let font = face_of(&latin_bytes(), &[(3, 6, "Only")]);
    let ttf = single(&font);
    assert_eq!(find_postscript(&ttf, "Only"), Some(0));
    assert_eq!(find_postscript(&ttf, "Other"), None);
    assert_eq!(find_postscript(&ttf, ""), None);
}

/// A plain sfnt file of `tables`.
fn single(tables: &Tables) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend(0x0001_0000u32.to_be_bytes());
    out.extend((tables.len() as u16).to_be_bytes());
    out.extend([0; 6]);
    let mut at = 12 + 16 * tables.len();
    for (tag, table) in tables {
        out.extend(*tag);
        out.extend([0; 4]);
        out.extend((at as u32).to_be_bytes());
        out.extend((table.len() as u32).to_be_bytes());
        at += table.len().next_multiple_of(4);
    }
    for (_, table) in tables {
        out.extend(table);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

#[test]
fn a_missing_name_makes_the_slot_missing() {
    let (_, load) = serving(vec![("p", latin_bytes()), ("faces", two_faces())]);
    let fallbacks = vec![named("faces", "Face-C", &[]), entry("none", &[])];
    let mut c = FontCollection::from_chain(entry("p", &[]), fallbacks, None, load).expect("chain");
    // The lookup reads every fallback that could have "日": neither does.
    assert_eq!(c.itemise("日"), vec![(0..3, 0)]);
    assert!(matches!(c.slots[1].state, State::Missing));
    assert!(matches!(c.slots[2].state, State::Missing));
}

#[test]
fn a_primary_name_with_no_face_is_refused() {
    let (_, load) = serving(vec![("faces", two_faces())]);
    let primary = named("faces", "Face-C", &[]);
    let refused = FontCollection::from_chain(primary, vec![], None, load).err();
    assert!(matches!(refused, Some(TextError::BadFontList)));
}

#[test]
fn a_primary_that_cannot_be_used_is_refused() {
    let refused = |primary| {
        let (_, load) = serving(vec![("faces", two_faces()), ("junk", vec![1, 2, 3, 4])]);
        FontCollection::from_chain(primary, vec![], None, load).err()
    };
    assert!(matches!(
        refused(entry("missing", &[])),
        Some(TextError::BadFontList)
    ));
    assert!(matches!(
        refused(entry("junk", &[])),
        Some(TextError::BadFont)
    ));
    // A face index past the file's faces does not parse.
    let past = ChainFont::new("faces".to_owned(), FaceName::Index(9), vec![]);
    assert!(matches!(refused(past), Some(TextError::BadFont)));
}

/// A collection of `count` faces that hold a `name` table only, face `i` called `Edge-<i>`.
fn many_faces(count: u32) -> Vec<u8> {
    let faces: Vec<Tables> = (0..count)
        .map(|i| vec![(*b"name", name_table(&[(3, 6, &format!("Edge-{i}"))]))])
        .collect();
    collection(&faces)
}

#[test]
fn the_face_scan_stops_at_its_bound() {
    let ttc = many_faces(MAX_COLLECTION_FACES + 40);
    let last = MAX_COLLECTION_FACES - 1;
    assert_eq!(find_postscript(&ttc, &format!("Edge-{last}")), Some(last));
    // The next face is in the file and carries its name, and is not read.
    let beyond = format!("Edge-{MAX_COLLECTION_FACES}");
    assert_eq!(find_postscript(&ttc, &beyond), None);
    // The same through a chain: a primary with that name is refused, and a fallback with it
    // is a missing slot.
    let (_, load) = serving(vec![("many", ttc.clone())]);
    let primary = named("many", &beyond, &[]);
    let refused = FontCollection::from_chain(primary, vec![], None, load).err();
    assert!(matches!(refused, Some(TextError::BadFontList)));
    let (_, load) = serving(vec![("p", latin_bytes()), ("many", ttc)]);
    let fallbacks = vec![named("many", &beyond, &[])];
    let mut c = FontCollection::from_chain(entry("p", &[]), fallbacks, None, load).expect("chain");
    assert_eq!(c.itemise("日"), vec![(0..3, 0)]);
    assert!(matches!(c.slots[1].state, State::Missing));
}

#[test]
fn a_panic_in_the_name_scan_finds_nothing() {
    let ttc = two_faces();
    crate::font::panic_on_read();
    assert_eq!(find_postscript(&ttc, "Face-B"), None);
    assert_eq!(
        find_postscript(&ttc, "Face-B"),
        Some(1),
        "the seam fires once"
    );
}

#[test]
fn damaged_tables_never_panic() {
    let named_face = |fvar: Vec<u8>| {
        let names = [(3, 6, "Other"), (3, 300, "Wanted")];
        collection(&[with_table(face_of(&latin_bytes(), &names), b"fvar", fvar)])
    };
    // An fvar that claims 65,535 instances and holds one: that one is read.
    let mut claims_many = fvar_table(&[(256, 300)]);
    claims_many[12..14].copy_from_slice(&[0xFF; 2]);
    assert_eq!(find_postscript(&named_face(claims_many), "Wanted"), Some(0));
    // Axes that start past the table end, and instances of a size too small to name a
    // PostScript name, name nothing.
    let mut axes_past_end = fvar_table(&[(256, 300)]);
    axes_past_end[4..6].copy_from_slice(&[0xFF; 2]);
    assert_eq!(find_postscript(&named_face(axes_past_end), "Wanted"), None);
    let mut too_small = fvar_table(&[(256, 300)]);
    too_small[14..16].copy_from_slice(&[0, 8]);
    assert_eq!(find_postscript(&named_face(too_small), "Wanted"), None);
    // A name table cut short, and files that are not fonts.
    let mut cut = name_table(&[(3, 6, "Cut-Name")]);
    cut.truncate(10);
    let ttc = collection(&[with_table(tables_of(&latin_bytes()), b"name", cut)]);
    assert_eq!(find_postscript(&ttc, "Cut-Name"), None);
    for junk in [
        &b""[..],
        b"ttcf",
        b"ttcf\0\x01\0\0\xFF\xFF\xFF\xFF",
        b"\0\x01\0\0",
    ] {
        assert_eq!(find_postscript(junk, "x"), None);
    }
}

#[test]
fn lang_tags_steer_cjk_and_emoji() {
    let chain = || {
        let (reads, load) = serving(vec![
            ("p", latin_bytes()),
            ("plain", latin_bytes()),
            ("emoji", latin_bytes()),
            ("cjk", full_bytes()),
        ]);
        let fallbacks = vec![
            entry("plain", &[]),
            entry("emoji", &["und-Zsye"]),
            entry("cjk", &["ja"]),
        ];
        let c = FontCollection::from_chain(entry("p", &[]), fallbacks, None, load).expect("chain");
        (c, reads)
    };
    // A kana reads the file tagged Japanese and no other; an emoji, the one tagged for emoji
    // (the Latin font stands in: it has the copyright sign, an emoji with VS16).
    let (mut c, reads) = chain();
    assert_eq!(c.itemise("か"), vec![(0..3, 3)]);
    assert_eq!(*reads.lock().expect("log"), ["p", "cjk"]);
    let (mut c, reads) = chain();
    assert_eq!(c.itemise("\u{a9}\u{FE0F}"), vec![(0..5, 2)]);
    assert_eq!(*reads.lock().expect("log"), ["p", "emoji"]);
}

#[test]
fn fonts_xml_chains_are_unchanged() {
    const XML: &str = r#"<familyset version="23">
        <family name="sans-serif"><font weight="400" style="normal">p</font></family>
        <family lang="ja"><font weight="400" style="normal" index="0">cjk</font></family>
        <family lang="zh-Hans"><font weight="400" style="normal" index="2">cjk</font></family>
        <family><font weight="400" style="normal">plain</font></family>
        <family lang="und-Zsye"><font weight="400" style="normal">emoji</font></family>
        <family lang="zh-Hant ko"><font weight="400" style="normal" index="1">cjk</font></family>
    </familyset>"#;
    let at = |file: &str, index: u32, langs: &[&str]| {
        let mut font = entry(file, langs);
        font.face = FaceName::Index(index);
        font
    };
    let fallbacks = || {
        vec![
            at("cjk", 0, &["ja"]),
            at("cjk", 2, &["zh-Hans"]),
            at("plain", 0, &[]),
            at("emoji", 0, &["und-Zsye"]),
            at("cjk", 1, &["zh-Hant", "ko"]),
        ]
    };
    let shape = |c: &FontCollection| -> Vec<(String, u32, u16)> {
        c.slots
            .iter()
            .map(|s| (s.file.clone(), s.index, s.hints.0))
            .collect()
    };
    for lang in [None, Some("ja"), Some("zh-HK"), Some("ko-KR"), Some("en")] {
        let from_xml = FontCollection::from_fonts_xml(XML, lang, |_: &str| Some(latin_bytes()))
            .expect("xml chain");
        let from_chain = latin_chain(at("p", 0, &[]), fallbacks(), lang);
        assert_eq!(shape(&from_xml), shape(&from_chain), "{lang:?}");
    }
}

#[test]
fn fonts_xml_drops_duplicates_without_merging_tags() {
    const XML: &str = r#"<familyset version="23">
        <family name="sans-serif"><font weight="400" style="normal">p</font></family>
        <family><font weight="400" style="normal">a</font></family>
        <family lang="ja"><font weight="400" style="normal">a</font></family>
    </familyset>"#;
    let c = FontCollection::from_fonts_xml(XML, None, |_: &str| Some(latin_bytes())).expect("xml");
    assert_eq!(files(&c), ["p", "a"]);
    assert!(!c.slots[1].fits(Hint::CJK));
}

#[test]
fn face_name_debug_hides_the_name() {
    assert_eq!(format!("{:?}", FaceName::Index(3)), "Index(3)");
    let name = FaceName::PostScript("Secret-Face-Name".to_owned());
    assert!(!format!("{name:?}").contains("Secret"));
    let font = ChainFont::new(
        "/System/Library/Fonts/Secret-File.ttc".to_owned(),
        name,
        vec!["ja".to_owned(), "und-Zsye".to_owned()],
    );
    let shown = format!("{font:?}");
    assert!(
        !shown.contains("Secret") && !shown.contains("System"),
        "{shown}"
    );
    assert!(
        shown.contains("file_len: 37") && shown.contains("langs: 2"),
        "{shown}"
    );
}

/// The bytes of a file of this Mac's system fonts; `None`, with one printed line, where the
/// file is absent (another machine).
fn system_font(path: &str) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok();
    if bytes.is_none() {
        eprintln!("skipped: a system font file is absent");
    }
    bytes
}

#[test]
fn hiragino_ui_face_is_face_one() {
    let path = "/System/Library/Fonts/ヒラギノ角ゴシック W4.ttc";
    let Some(bytes) = system_font(path) else {
        return;
    };
    assert_eq!(find_postscript(&bytes, ".HiraKakuInterface-W4"), Some(1));
    assert_eq!(find_postscript(&bytes, "HiraginoSans-W4"), Some(0));
}

#[test]
fn pingfang_sc_is_an_instance_of_face_zero() {
    let path = "/System/Library/PrivateFrameworks/FontServices.framework/Resources/Reserved/PingFangUI.ttc";
    let Some(bytes) = system_font(path) else {
        return;
    };
    // Face 0's own name is the "Default" one; "Regular" is one of its named instances.
    assert_eq!(
        find_postscript(&bytes, ".PingFangUITextSC-Default"),
        Some(0)
    );
    assert_eq!(
        find_postscript(&bytes, ".PingFangUITextSC-Regular"),
        Some(0)
    );
    // Traditional and Hong Kong follow as faces 1 and 2, in the same form.
    assert_eq!(
        find_postscript(&bytes, ".PingFangUITextTC-Regular"),
        Some(1)
    );
    assert_eq!(
        find_postscript(&bytes, ".PingFangUITextHK-Regular"),
        Some(2)
    );
}

#[test]
fn sf_devanagari_is_face_one() {
    let Some(bytes) = system_font("/System/Library/Fonts/SFIndia.ttc") else {
        return;
    };
    assert_eq!(find_postscript(&bytes, ".SFDevanagari-Regular"), Some(1));
}

#[test]
fn korean_and_thai_faces_are_read() {
    let Some(korean) = system_font("/System/Library/Fonts/AppleSDGothicNeo.ttc") else {
        return;
    };
    assert_eq!(
        find_postscript(&korean, ".AppleSDGothicNeoI-Regular"),
        Some(1)
    );
    let Some(thai) = system_font("/System/Library/Fonts/ThonburiUI.ttc") else {
        return;
    };
    assert_eq!(find_postscript(&thai, ".ThonburiUI-Regular"), Some(0));
}

const EMOJI_FILE_PATH: &str = "/System/Library/Fonts/Apple Color Emoji.ttc";

/// The UI face (face 1) of Apple Color Emoji.
fn emoji_ui_font() -> Option<Font> {
    let bytes = system_font(EMOJI_FILE_PATH)?;
    Some(Font::from_bytes(bytes, 1).expect("the UI face"))
}

/// The (color, grey) glyph instances drawn for `text` with `font` as the only font.
fn drawn_glyphs(font: Font, text: &str) -> (usize, usize) {
    let mut painter = TextPainter::new(font);
    let mut scene = Scene::default();
    painter.draw(
        &mut scene,
        text,
        (0.0, 60.0),
        48.0,
        Rgba(255, 255, 255, 255),
    );
    let instances = testing::instances(&scene);
    (instances.color_glyphs.len(), instances.glyphs.len())
}

/// A family of three joined by ZWJ, a flag of two regional indicators and a thumb with a skin
/// tone: sequences Apple Color Emoji forms with its `morx` table, which the file has in place
/// of a `GSUB` table.
#[test]
#[ignore = "reads a large system font file"]
fn emoji_zwj_sequences_form_one_glyph() {
    let sequences = [
        "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
        "\u{1F1E9}\u{1F1EA}",
        "\u{1F44D}\u{1F3FB}",
    ];
    for text in sequences {
        let Some(font) = emoji_ui_font() else {
            return;
        };
        // One colour glyph and no grey one: the shaper applies `morx`.
        assert_eq!(drawn_glyphs(font, text), (1, 0), "{text:?}");
    }
}

#[test]
#[ignore = "reads a large system font file"]
fn the_emoji_ui_face_is_face_one() {
    let Some(bytes) = system_font(EMOJI_FILE_PATH) else {
        return;
    };
    assert_eq!(find_postscript(&bytes, ".AppleColorEmojiUI"), Some(1));
}

/// What a glyph the colour path cannot draw would fall back to: the `glyf` table holds a
/// non-empty outline for each of these emoji.
#[test]
#[ignore = "reads a large system font file"]
fn emoji_outline_fallback_is_recorded() {
    let Some(font) = emoji_ui_font() else {
        return;
    };
    use crate::raster::{Raster, RasterScratch, rasterise};
    use crate::test_support::{glyph_of, request_at_32px};
    let mut scratch = RasterScratch::default();
    for emoji in ['\u{1F600}', '\u{1F44D}', '\u{2764}'] {
        let glyph = glyph_of(&font, emoji).expect("a glyph");
        let request = request_at_32px(
            glyph,
            crate::weight::REGULAR,
            crate::font::ColorFormat::Mono,
        );
        let look = crate::weight::Raster::default();
        let drawn = rasterise(&font, &mut scratch, &request, &look);
        assert!(
            matches!(drawn, Some(Raster::Grey(b)) if b.w > 0),
            "{emoji:?}"
        );
    }
}

/// The system faces the chain tests name, as (file, face index).
fn system_faces() -> [(String, u32); 10] {
    let reserved = "/System/Library/PrivateFrameworks/FontServices.framework/Resources/Reserved";
    let hiragino = "/System/Library/Fonts/ヒラギノ角ゴシック W4.ttc";
    [
        (hiragino.into(), 0),
        (hiragino.into(), 1),
        (format!("{reserved}/PingFangUI.ttc"), 0),
        ("/System/Library/Fonts/SFIndia.ttc".into(), 0),
        ("/System/Library/Fonts/SFIndia.ttc".into(), 1),
        ("/System/Library/Fonts/AppleSDGothicNeo.ttc".into(), 1),
        ("/System/Library/Fonts/ThonburiUI.ttc".into(), 0),
        (EMOJI_FILE_PATH.into(), 0),
        (EMOJI_FILE_PATH.into(), 1),
        ("/System/Library/Fonts/SFNS.ttf".into(), 0),
    ]
}

/// The [`system_faces`], with what their `cmap` covers (the ranges' count, their code points
/// and their hash, `fallback::tests::coverage_summary`'s line) and their colour format, or
/// `None` where the face does not open. Recorded on macOS 27.3; SFIndia's two faces are variable
/// `CFF2` faces, recorded when they began to open (they were `None` while the pre-pass refused
/// such a face).
#[test]
#[ignore = "reads large system font files"]
fn system_face_coverage_is_pinned() {
    use crate::font::ColorFormat::{self, Bitmap, Mono};
    type Pin = Option<((usize, u64, u64), ColorFormat)>;
    let pins: [Pin; 10] = [
        Some(((5378, 13861, 0x9da6d3ea54e8b296), Mono)),
        Some(((5378, 13861, 0x9da6d3ea54e8b296), Mono)),
        Some(((3003, 34555, 0xde784c8b3a561de3), Mono)),
        Some(((20, 101, 0xe049143ee6a7ae8f), Mono)),
        Some(((7, 136, 0x2825f5129e4f92a6), Mono)),
        Some(((3593, 18067, 0xd49dd1981845df0), Mono)),
        Some(((11, 98, 0xd5b228b24d887f1b), Mono)),
        Some(((157, 1469, 0x6d36ca5b21477880), Bitmap)),
        Some(((157, 1469, 0x6d36ca5b21477880), Bitmap)),
        Some(((201, 1686, 0xde1555da5f5e2dcd), Mono)),
    ];
    let mut wrong = Vec::new();
    for ((path, face), pin) in system_faces().into_iter().zip(pins) {
        let Some(bytes) = system_font(&path) else {
            continue;
        };
        let got = Font::from_bytes(bytes, face).ok().map(|font| {
            let ranges = Coverage::of(&font).0;
            (
                crate::fallback::tests::coverage_summary(&ranges),
                font.color_format(),
            )
        });
        if got != pin {
            wrong.push(format!("{path} {face}: {got:?}, pinned {pin:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Each [`system_faces`] face that opens covers exactly the code points the shaper maps.
#[test]
#[ignore = "reads large system font files"]
fn system_face_coverage_is_what_the_shaper_maps() {
    let mut wrong = Vec::new();
    for (path, face) in system_faces() {
        let Some(bytes) = system_font(&path) else {
            continue;
        };
        let Ok(font) = Font::from_bytes(bytes, face) else {
            continue;
        };
        if Coverage::of(&font).0 != crate::fallback::tests::looked_up(&font) {
            wrong.push(format!("{path} {face}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
