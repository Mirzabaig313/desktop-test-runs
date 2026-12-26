use super::*;
use framebind_core::MAX_LOCALE_TAG_BYTES;

/// framebind-text's checked-in fixtures: a Latin-only font and others.
fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../framebind-text/tests/fixtures")
}

fn kotlin_font() -> Result<Font, TextError> {
    Ok(crate::test_support::font())
}

#[test]
fn plain_file_names_only() {
    for ok in [
        "Roboto-Regular.ttf",
        "NotoSansCJK-Regular.ttc",
        "NotoSansSymbols-Regular-Subsetted2.ttf",
        "Font_v1+x.otf",
    ] {
        assert!(is_plain_file_name(ok), "{ok}");
    }
    let long = "a".repeat(256);
    for bad in [
        "",
        ".",
        "..",
        ".hidden.ttf",
        "../etc/passwd",
        "/data/local/tmp/x.ttf",
        "sub/dir.ttf",
        "a\\b.ttf",
        "a\0.ttf",
        "with space.ttf",
        "caf\u{e9}.ttf",
        long.as_str(),
    ] {
        assert!(!is_plain_file_name(bad), "{bad:?}");
    }
    let longest = "a".repeat(MAX_FONT_FILE_NAME_BYTES);
    assert!(is_plain_file_name(&longest), "a name at the bound");
    let past = "a".repeat(MAX_FONT_FILE_NAME_BYTES + 1);
    assert!(!is_plain_file_name(&past), "a name one byte past the bound");
    // A refused name never reaches the file system.
    assert!(read_font(&fixtures(), "../fixtures/MPLUS1p-Latin.ttf").is_none());
    assert!(read_font(&fixtures(), "MPLUS1p-Latin.ttf").is_some());
}

#[test]
fn only_short_ascii_locale_tags_are_used() {
    for ok in ["ja-JP", "zh-Hant-TW", "en"] {
        assert!(is_usable_locale_tag(ok), "{ok}");
    }
    // The font list takes the tags `Locale::parse` takes, so it and `Env::locale` agree: an
    // underscore, an empty subtag and a subtag past 8 characters are not tags.
    for bad in ["", "und", "caf\u{e9}", "en_GB", "en--GB", "abcdefghi"] {
        assert!(!is_usable_locale_tag(bad), "{bad:?}");
    }
    let longest = format!("{}a", "abcdefgh-".repeat(7));
    assert_eq!(longest.len(), MAX_LOCALE_TAG_BYTES);
    assert!(is_usable_locale_tag(&longest), "a tag at the bound");
    let past = format!("{longest}a");
    assert!(
        !is_usable_locale_tag(&past),
        "a tag one byte past the bound"
    );
}

#[test]
fn only_regular_files_are_read() {
    // A directory, and a device that reads as empty: neither is a font file.
    assert!(read_capped(&fixtures(), MAX_FONT_BYTES).is_none());
    assert!(read_capped(Path::new("/dev/null"), MAX_FONT_BYTES).is_none());
    assert!(read_capped(&fixtures().join("MPLUS1p-Latin.ttf"), MAX_FONT_BYTES).is_some());
}

#[test]
fn fonts_outside_the_system_partitions_are_read_with_the_cap() {
    let path = fixtures().join("MPLUS1p-Latin.ttf");
    let bytes = std::fs::read(&path).expect("fixture");
    let len = bytes.len() as u64;
    // Not on a system partition, so not mapped: read into memory, whole and within the cap.
    assert!(map_font(&path, len).is_none());
    let read = read_font_file(&path, len).expect("read");
    assert_eq!(read.as_bytes(), bytes.as_slice());
    assert!(read_font_file(&path, len - 1).is_none(), "over the cap");
    assert!(
        read_font_file(&fixtures(), MAX_FONT_BYTES).is_none(),
        "directory"
    );
    // The font Kotlin names goes the same way, and keeps its error kinds.
    assert!(load_font_file(&path).is_ok());
    assert!(matches!(
        load_font_file(&fixtures().join("missing.ttf")),
        Err(TextError::Io(std::io::ErrorKind::NotFound))
    ));
}

#[test]
fn missing_fonts_xml_uses_the_kotlin_font() {
    let missing = fixtures().join("no-such-fonts.xml");
    let (_, source) = load(&missing, &fixtures(), None, kotlin_font).expect("fonts");
    assert_eq!(source, FontSource::Single(FontsXmlProblem::Unreadable));
    // The fixture names Roboto-Regular.ttf, which is not in the fixtures directory.
    let xml = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fonts.xml");
    let (_, source) = load(&xml, &fixtures(), None, kotlin_font).expect("fonts");
    assert_eq!(source, FontSource::Single(FontsXmlProblem::Refused));
    // When the Kotlin font fails too, that error is the result.
    let failed = load(&missing, &fixtures(), None, || Err(TextError::BadFont));
    assert!(matches!(failed, Err(TextError::BadFont)));
}

#[test]
fn fonts_xml_from_disk_builds_the_chain() {
    // framebind-text's fixtures directory as the fonts directory, the Latin font as the default.
    let xml = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fonts-latin.xml");
    let result = load(&xml, &fixtures(), Some("ja"), kotlin_font);
    let (fonts, source) = result.expect("fonts");
    assert_eq!(source, FontSource::System);
    // The fallback names its font by a path that leaves the directory, so it is never opened:
    // Japanese stays .notdef from the default font.
    let mut painter = framebind_text::TextPainter::with_collection(fonts);
    let layout = painter.layout("a\u{65E5}", &framebind_text::TextStyle::default(), None);
    let glyphs: Vec<(u32, u16)> = layout.lines[0]
        .glyphs
        .iter()
        .map(|g| (g.font, g.id))
        .collect();
    assert_eq!(glyphs.len(), 2);
    assert!(glyphs[0].1 != 0);
    assert_eq!(glyphs[1], (0, 0));
}

#[test]
fn fallbacks_can_be_read_on_a_worker() {
    let xml = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fonts-latin.xml");
    let (ready, notified) = std::sync::mpsc::channel();
    let notify = move || {
        let _ = ready.send(());
    };
    let result = load_in_background(&xml, &fixtures(), Some("ja"), kotlin_font, notify);
    let (fonts, source) = result.expect("fonts");
    assert_eq!(source, FontSource::System);
    let mut painter = framebind_text::TextPainter::with_collection(fonts);
    let style = framebind_text::TextStyle::default();
    let glyphs = |p: &mut framebind_text::TextPainter| -> Vec<(u32, u16)> {
        let layout = p.layout("a\u{65E5}", &style, None);
        layout.lines[0]
            .glyphs
            .iter()
            .map(|g| (g.font, g.id))
            .collect()
    };
    // The Japanese waits for the worker, which finds the fallback refused (outside the
    // directory): after one answer it stays .notdef, and nothing is pending.
    assert_eq!(glyphs(&mut painter)[1], (0, 0));
    assert!(painter.fonts_pending());
    notified
        .recv_timeout(std::time::Duration::from_secs(30))
        .expect("the worker answers");
    assert!(painter.poll_fonts());
    assert_eq!(glyphs(&mut painter)[1], (0, 0));
    assert!(!painter.fonts_pending());
    assert_eq!(
        FontSource::NoWorker.log_line(),
        "fonts=system fallback=none reason=NoWorkerThread"
    );
}
