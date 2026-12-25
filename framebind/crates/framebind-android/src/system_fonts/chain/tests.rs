use std::sync::{Arc, Mutex};

use framebind_text::{TextPainter, TextStyle};

use super::*;

/// Modelled on Android 14's file; the test support of framebind-text and framebind-gallery holds
/// the chain it gives.
const FONTS_XML: &str = include_str!("../../../tests/fixtures/fonts.xml");
const LATIN: &[u8] = include_bytes!("../../../../framebind-text/tests/fixtures/MPLUS1p-Latin.ttf");
const CJK: &str = "NotoSansCJK-Regular.ttc";

fn entry(file: &str, index: u32, langs: &[&str]) -> ChainFont {
    ChainFont::new(
        file.to_owned(),
        FaceName::Index(index),
        langs.iter().map(|&l| l.to_owned()).collect(),
    )
}

/// The fallbacks of `xml` as (file, face index), in order.
fn fallbacks(xml: &str, prefer_lang: Option<&str>) -> Vec<(String, u32)> {
    let (_, fonts) = font_list(xml, prefer_lang).expect("a font list");
    fonts
        .into_iter()
        .map(|font| match font.face {
            FaceName::Index(index) => (font.file, index),
            other => panic!("fonts.xml gives indices only: {other:?}"),
        })
        .collect()
}

/// The files `fonts` asks its loader for when text has a character that no font has and no
/// script hint names: the primary font, then every fallback in the order of the chain. Only the
/// primary font is there.
fn files_read(
    build: impl FnOnce(Box<dyn FnMut(&str) -> Option<Vec<u8>> + Send>) -> FontCollection,
) -> Vec<String> {
    let reads = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&reads);
    let fonts = build(Box::new(move |file| {
        log.lock().expect("log").push(file.to_owned());
        (file == "p").then(|| LATIN.to_vec())
    }));
    assert_eq!(*reads.lock().expect("log"), ["p"], "fallbacks are lazy");
    TextPainter::with_collection(fonts).layout("\u{16A0}", &TextStyle::default(), None);
    reads.lock().expect("log").clone()
}

#[test]
fn the_fixture_gives_the_chain() {
    let (primary, fonts) = font_list(FONTS_XML, None).expect("a font list");
    assert_eq!(primary, entry("Roboto-Regular.ttf", 0, &[]));
    let want = [
        entry("NotoNaskhArabicUI-Regular.ttf", 0, &["und-Arab"]),
        entry("NotoSansEthiopic-VF.ttf", 0, &["und-Ethi"]),
        entry("NotoSansHebrew-Regular.ttf", 0, &["und-Hebr"]),
        entry("NotoSansThaiUI-Regular.ttf", 0, &["und-Thai"]),
        entry(CJK, 2, &["zh-Hans"]),
        entry(CJK, 3, &["zh-Hant", "zh-Bopo"]),
        entry(CJK, 0, &["ja"]),
        entry(CJK, 1, &["ko"]),
        entry("NotoColorEmoji.ttf", 0, &["und-Zsye"]),
        entry("NotoSansSymbols-Regular-Subsetted2.ttf", 0, &["und-Zsym"]),
    ];
    assert_eq!(fonts, want);
}

#[test]
fn the_locale_moves_its_cjk_faces_to_the_front() {
    let cjk = |lang| -> Vec<u32> {
        let fonts = fallbacks(FONTS_XML, lang);
        assert_eq!(fonts.len(), 10, "{lang:?}");
        let faces = fonts.iter().filter(|(file, _)| file == CJK);
        faces.map(|&(_, index)| index).collect()
    };
    let first = |lang| fallbacks(FONTS_XML, lang)[0].clone();
    for (lang, want) in [
        ("ja-JP", [0, 2, 3, 1]),
        ("ko", [1, 2, 3, 0]),
        ("zh-CN", [2, 3, 0, 1]),
        ("zh-Hant-HK", [3, 2, 0, 1]),
        ("zh-TW", [3, 2, 0, 1]),
        ("zh-Hans-HK", [2, 3, 0, 1]),
    ] {
        assert_eq!(cjk(Some(lang)), want, "{lang}");
        assert_eq!(first(Some(lang)), (CJK.to_owned(), want[0]), "{lang}");
    }
    // Another language, and none, leave the order of the file.
    for lang in [None, Some("en-US"), Some("und"), Some("")] {
        assert_eq!(fallbacks(FONTS_XML, lang), fallbacks(FONTS_XML, None));
    }
}

#[test]
fn a_family_gives_its_regular_font() {
    let file_of = |fonts: &str| {
        let xml = format!("<familyset><family>{fonts}</family></familyset>");
        font_list(&xml, None).ok().map(|(primary, _)| primary.file)
    };
    let light_and_medium = "<font weight=\"300\">light</font><font weight=\"500\">medium</font>";
    for (fonts, want) in [
        // The upright font nearest 400, the first of two as near.
        (
            "<font weight=\"700\">bold</font><font>regular</font>",
            Some("regular"),
        ),
        (light_and_medium, Some("light")),
        (
            "<font style=\"italic\">i</font><font weight=\"900\">black</font>",
            Some("black"),
        ),
        // No upright font: the first.
        (
            "<font weight=\"700\" style=\"italic\">a</font><font style=\"italic\">b</font>",
            Some("a"),
        ),
        // A font that stands in for the serif family only is never one.
        (
            "<font fallbackFor=\"serif\">s</font><font weight=\"100\">thin</font>",
            Some("thin"),
        ),
        ("<font fallbackFor=\"serif\">s</font>", None),
    ] {
        assert_eq!(file_of(fonts).as_deref(), want, "{fonts}");
    }
}

#[test]
fn the_primary_is_sans_serif_or_the_first_family() {
    let xml = "<familyset><family name=\"serif\"><font>s</font></family>\
        <family name=\"sans-serif\"><font>p</font></family><family><font>p</font></family>\
        </familyset>";
    let (primary, _) = font_list(xml, None).expect("a font list");
    assert_eq!(primary.file, "p");
    // The primary's own face is no fallback of it.
    assert_eq!(
        files_read(|load| collection(xml, None, load).expect("xml")),
        ["p"]
    );
    let without = xml.replace("sans-serif", "other");
    let (primary, _) = font_list(&without, None).expect("a font list");
    assert_eq!(primary.file, "s");
}

#[test]
fn fonts_xml_drops_duplicates_without_merging_tags() {
    let xml = "<familyset><family name=\"sans-serif\"><font>p</font></family>\
        <family><font>a</font></family><family><font>b</font></family>\
        <family lang=\"ja\"><font>a</font></family></familyset>";
    let list = |lang| font_list(xml, lang).expect("a font list").1;
    assert_eq!(list(None), [entry("a", 0, &[]), entry("b", 0, &[])]);
    // The language is looked at first, so the entry it prefers is the one that stays.
    assert_eq!(
        list(Some("ja")),
        [entry("a", 0, &["ja"]), entry("b", 0, &[])]
    );
}

/// The rule for the language is written here and in `FontCollection::from_chain`; for a list with
/// no duplicates both must give one order.
#[test]
fn the_order_is_from_chains() {
    let tags = [
        "ja",
        "zh-Hans",
        "",
        "und-Zsye",
        "zh-Hant ko",
        "zh-Hant,zh-Bopo",
        "zh",
        "KO",
        "zh_hant",
        "ja-Latn",
        "en-GB",
    ];
    let mut xml = String::from("<familyset><family name=\"sans-serif\"><font>p</font></family>");
    let mut fonts = Vec::new();
    for (i, tag) in tags.iter().enumerate() {
        xml.push_str(&format!(
            "<family lang=\"{tag}\"><font>f{i}</font></family>"
        ));
        let langs: Vec<&str> = tag.split([',', ' ']).filter(|l| !l.is_empty()).collect();
        fonts.push(entry(&format!("f{i}"), 0, &langs));
    }
    xml.push_str("</familyset>");
    let langs = [
        "ja",
        "ja-JP",
        "zh",
        "zh-CN",
        "zh-HK",
        "zh_TW",
        "ZH-hant",
        "zh-Hans-MO",
        "ko-KR",
        "en",
        "und",
        "",
    ];
    for lang in langs.into_iter().map(Some).chain([None]) {
        let ours = files_read(|load| collection(&xml, lang, load).expect("xml"));
        let theirs = files_read(|load| {
            FontCollection::from_chain(entry("p", 0, &[]), fonts.clone(), lang, load)
                .expect("a chain")
        });
        assert_eq!(ours.len(), 1 + tags.len(), "{lang:?}");
        assert_eq!(ours, theirs, "{lang:?}");
    }
}

#[test]
fn malformed_xml_is_refused() {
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
        let Err(e) = collection(xml, None, |_| None::<Vec<u8>>) else {
            panic!("{xml:?} gave a collection");
        };
        assert!(matches!(e, TextError::BadFontList), "{xml:?}: {e:?}");
        assert_eq!(
            e.to_string(),
            "the font list is malformed or has no usable default font"
        );
    }
    // A default font that is there and does not parse is the other error.
    let xml = "<familyset><family><font>junk</font></family></familyset>";
    let refused = collection(xml, None, |_| Some(vec![1u8, 2, 3, 4])).err();
    assert!(matches!(refused, Some(TextError::BadFont)));
}
