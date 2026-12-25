use super::*;

const FONTS_XML: &str = include_str!("../../../tests/fixtures/fonts.xml");

fn font(file: &str, weight: u16, italic: bool, index: u32, fallback_for: bool) -> FontEntry {
    FontEntry {
        file: file.to_owned(),
        weight,
        italic,
        index,
        fallback_for,
    }
}

#[test]
fn parses_the_android_subset() {
    let families = parse(FONTS_XML).expect("fixture parses");
    assert_eq!(families.len(), 16);
    let sans = &families[0];
    assert_eq!(sans.name.as_deref(), Some("sans-serif"));
    assert_eq!(sans.fonts.len(), 4);
    // The file name is the text before the <axis> children, trimmed.
    assert_eq!(
        sans.fonts[2],
        font("Roboto-Regular.ttf", 400, false, 0, false)
    );
    assert_eq!(
        sans.fonts[1],
        font("Roboto-Regular.ttf", 400, true, 0, false)
    );
    let arabic = &families[4];
    assert_eq!(arabic.name, None);
    assert_eq!(arabic.langs, vec!["und-Arab"]);
    assert_eq!(arabic.variant.as_deref(), Some("elegant"));
    let ethiopic = &families[6];
    assert!(ethiopic.fonts[1].fallback_for);
    assert_eq!(ethiopic.fonts[0].file, "NotoSansEthiopic-VF.ttf");
    let zh_hant = &families[11];
    assert_eq!(zh_hant.langs, vec!["zh-Hant", "zh-Bopo"]);
    assert_eq!(
        zh_hant.fonts,
        vec![font("NotoSansCJK-Regular.ttc", 400, false, 3, false)]
    );
    // Unknown attributes are ignored; single quotes work (the aliases use them).
    assert_eq!(families[7].langs, vec!["und-Hebr"]);
}

#[test]
fn entities_comments_and_self_closing_tags() {
    let xml = "<?xml version='1.0'?>\n<!-- a -- comment -->\n<familyset>\
        <family name=\"a&amp;b\" lang='x'><font weight=\"700\">A&lt;&gt;&quot;&apos;.ttf<!-- c --></font></family>\
        <family/><alias name=\"z\" to=\"a&amp;b\"/></familyset>\n";
    let families = parse(xml).expect("parses");
    assert_eq!(families.len(), 2);
    assert_eq!(families[0].name.as_deref(), Some("a&b"));
    assert_eq!(
        families[0].fonts,
        vec![font("A<>\"'.ttf", 700, false, 0, false)]
    );
    assert!(families[1].fonts.is_empty());
}

#[test]
fn leading_byte_order_mark_is_skipped() {
    let xml = "\u{FEFF}<?xml version='1.0'?>\n<familyset><family name='a'/></familyset>";
    let families = parse(xml).expect("parses");
    assert_eq!(families.len(), 1);
    // Only at the very start.
    assert_eq!(
        parse("<familyset>\u{FEFF}x</familyset>").map(|f| f.len()),
        Ok(0)
    );
    assert_eq!(parse(" \u{FEFF}<familyset/>"), Err(XmlError));
}

#[test]
fn odd_attribute_values_are_tolerated() {
    let xml = "<familyset><family>\
        <font weight=\"heavy\" index=\"1\">a.ttf</font>\
        <font index=\"-1\">skipped.ttf</font>\
        <font>   </font>\
        </family></familyset>";
    let families = parse(xml).expect("parses");
    // A weight that is not a number counts as 400; a bad index or an empty name drops the font.
    assert_eq!(families[0].fonts, vec![font("a.ttf", 400, false, 1, false)]);
}

#[test]
fn malformed_input_is_an_error() {
    let bad = [
        "",
        "   ",
        "garbage",
        "<familyset>",
        "<familyset></family>",
        "<familyset></familyset><familyset></familyset>",
        "<fontset></fontset>",
        "<familyset><family name=\"x></family></familyset>",
        "<familyset><family name=x></family></familyset>",
        "<familyset><font>&bogus;</font></familyset>",
        "<familyset><font>&#65;</font></familyset>",
        "<!DOCTYPE familyset><familyset></familyset>",
        "<familyset><![CDATA[x]]></familyset>",
        "<familyset><!-- never closed </familyset>",
        "<?xml version='1.0'",
        "text<familyset></familyset>",
        "<familyset></familyset>text",
        "<familyset><family name=\"a\" name<></family></familyset>",
        "<familyset><fam\u{e9}ly/></familyset>",
    ];
    for xml in bad {
        assert_eq!(parse(xml), Err(XmlError), "{xml:?}");
    }
}

#[test]
fn more_than_the_family_limit_is_refused() {
    let file = |families: usize| {
        format!(
            "<familyset>{}</familyset>",
            "<family><font>a.ttf</font></family>".repeat(families)
        )
    };
    let at_limit = parse(&file(MAX_FAMILIES)).expect("the limit itself parses");
    assert_eq!(at_limit.len(), MAX_FAMILIES);
    assert!(parse(&file(MAX_FAMILIES + 1)).is_err());
}

#[test]
fn truncated_and_mangled_fixture_never_panics() {
    let full = FONTS_XML.trim_end();
    // Every cut that loses the closing tag is an error.
    for (cut, _) in full.char_indices().skip(1) {
        assert_eq!(parse(&full[..cut]), Err(XmlError), "cut at {cut}");
    }
    // Byte-level damage: only checks that nothing panics.
    let mut seed: u32 = 7;
    let mut next = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        seed >> 8
    };
    let bytes = full.as_bytes();
    for _ in 0..2000 {
        let mut damaged = bytes.to_vec();
        for _ in 0..1 + next() % 4 {
            let at = next() as usize % damaged.len();
            damaged[at] = b"<>/=\"'&!?- a\n"[next() as usize % 13];
        }
        if let Ok(s) = std::str::from_utf8(&damaged) {
            let _ = parse(s);
        }
    }
}
