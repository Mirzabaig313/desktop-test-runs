//! The fonts of a real Windows. Every panic message holds counts and fixed words only.

use std::path::Path;
use std::sync::Arc;

use framebind_host::host::Log;
use framebind_host::testing::{lines, recording_log};
use framebind_text::{FontCollection, TextPainter};

use super::super::direct_write::DirectWrite;
use super::super::files::{FontBytes, font_folders, open_font};
use super::super::*;

fn source() -> DirectWrite {
    let quiet: Log = Arc::new(|_: &str| {});
    DirectWrite::open(&quiet).unwrap_or_else(|| panic!("no DirectWrite"))
}

#[test]
fn the_machines_fonts_open() {
    let (recorded, log) = recording_log();
    let log: Log = Arc::new(log);
    let code = system_fonts(&log).err();
    // The lines hold counts and fixed words only.
    let lines = lines(&recorded);
    assert_eq!(code, None, "{lines:?}");
    assert!(lines.iter().any(|line| line == "fonts=1"), "{lines:?}");
    let chain = lines
        .iter()
        .find_map(|line| line.strip_prefix("fonts_chain="));
    let chain: usize = chain.and_then(|n| n.parse().ok()).unwrap_or(0);
    eprintln!("{lines:?}");
    assert!(chain >= 1, "{lines:?}");
    assert!(
        !lines.iter().any(|line| line.contains("panic=")),
        "{lines:?}"
    );
}

#[test]
fn the_machines_first_font_parses() {
    let source = source();
    let primary = source.primary();
    let primary = primary.unwrap_or_else(|| panic!("no primary font"));
    let (face, kind) = (primary.face, primary.kind);
    let font = chain_font(primary, None, &source);
    let font = font.unwrap_or_else(|| panic!("refused: face {face}, kind {kind}"));
    let folders = font_folders(&(Arc::new(|_: &str| {}) as Log));
    assert_eq!(folders.len(), 1, "the fonts folder was dropped");
    let opened = open_font(&font.file, &folders);
    assert!(matches!(opened, Some(FontBytes::Mapped(_))), "not mapped");
    let open = move |file: &str| open_font(file, &folders);
    let fonts = FontCollection::from_chain(font, Vec::new(), None, open);
    let fonts = fonts.unwrap_or_else(|_| panic!("it does not parse"));
    let mut painter = TextPainter::with_collection(fonts);
    let style = framebind_core::TextStyle::new(16.0);
    assert!(painter.layout("Framebind", &style, None).width > 10.0);
}

#[test]
fn the_machines_fallback_answers() {
    let source = source();
    let found = |sample, language| source.fallback(sample, language).is_some();
    // Every Windows has the emoji font. The others depend on its languages.
    assert!(found("😀", "en-US"));
    let count = PROBES
        .iter()
        .filter(|probe| found(probe.sample, probe.language))
        .count();
    eprintln!("probes={} fonts_found={count}", PROBES.len());
    assert!(language_tag(&source.user_language()).is_some());
    // The system's disk, and a letter no machine of the tests has.
    assert!(source.is_local_drive(b'C'));
    assert!(!source.is_local_drive(b'Q'));
}

#[test]
fn a_font_outside_the_folder_is_read() {
    let name = format!("framebind-windows-font-{}.ttf", std::process::id());
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, b"font").expect("temp file");
    let folders = font_folders(&(Arc::new(|_: &str| {}) as Log));
    let opened = path.to_str().and_then(|file| open_font(file, &folders));
    std::fs::remove_file(&path).expect("removed");
    assert!(matches!(opened, Some(FontBytes::Read(bytes)) if bytes == b"font"));
    assert!(
        !folders
            .iter()
            .any(|folder| Path::new(folder) == std::env::temp_dir())
    );
}

#[test]
#[expect(
    unsafe_code,
    reason = "the calls DirectWrite makes into the probe's text"
)]
fn the_probes_text_answers_in_bounds() {
    use windows::Win32::Foundation::E_POINTER;
    use windows::Win32::Graphics::DirectWrite::{IDWriteFactory, IDWriteTextAnalysisSource};
    use windows::core::{IUnknown, Interface};

    use super::super::probe_text::probe_text;

    let log: Log = Arc::new(|_: &str| {});
    let source = probe_text("😀", "en-US", &log);
    let again: IDWriteTextAnalysisSource = source.clone();
    drop(source);
    let unknown: windows::core::Result<IUnknown> = again.cast();
    assert!(unknown.is_ok(), "it is an IUnknown");
    assert!(again.cast::<IDWriteFactory>().is_err(), "and nothing else");
    drop(unknown);
    // Two units: the text from each place, and the text before it.
    for (position, from, before) in [(0, 2, 0), (1, 1, 1), (2, 0, 2), (9, 0, 2)] {
        let (mut text, mut len, mut locale) = (std::ptr::null_mut(), 9, std::ptr::null_mut());
        let mut substitution = None;
        // SAFETY: `again` is held, and each address is of a variable here.
        let lens = unsafe {
            let _ = again.GetTextAtPosition(position, &mut text, &mut len);
            let at = (len, text.is_null());
            let _ = again.GetTextBeforePosition(position, &mut text, &mut len);
            let ahead = (len, text.is_null());
            let _ = again.GetLocaleName(position, &mut len, &mut locale);
            let named = (len, locale.is_null());
            len = 9;
            let given = again.GetNumberSubstitution(position, &mut len, &mut substitution);
            [
                at,
                ahead,
                named,
                (len, given.is_ok() && substitution.is_none()),
            ]
        };
        let expected = [
            (from, from == 0),
            (before, before == 0),
            (from, false),
            (from, true),
        ];
        assert_eq!(lens, expected, "position {position}");
    }
    // SAFETY: a null address is refused, not written.
    let refused = unsafe { again.GetTextAtPosition(0, std::ptr::null_mut(), std::ptr::null_mut()) };
    assert_eq!(refused.err().map(|error| error.code()), Some(E_POINTER));
    // SAFETY: as above.
    let refused =
        unsafe { again.GetNumberSubstitution(0, std::ptr::null_mut(), std::ptr::null_mut()) };
    assert_eq!(refused.err().map(|error| error.code()), Some(E_POINTER));
}
