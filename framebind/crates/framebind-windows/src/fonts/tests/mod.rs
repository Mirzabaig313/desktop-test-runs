//! The host's fonts over hand-written answers of DirectWrite, with the files Windows 11 has: the
//! chain, its order, what is refused, and what the fonts' start logs.

use std::sync::Arc;

use framebind_host::app_config::START_REFUSED_EXIT_CODE;
use framebind_host::host::Log;
use framebind_host::testing::{lines, recording_log};
use framebind_text::{FaceName, FontCollection, TextPainter};

use super::*;

#[cfg(target_os = "windows")]
mod machine;

const LATIN: &[u8] = include_bytes!("../../../../framebind-text/tests/fixtures/MPLUS1p-Latin.ttf");
const CJK: &[u8] = include_bytes!("../../../../../../website/public/pdf-fonts/MPLUS1p-Regular.ttf");

const UI: &str = r"C:\WINDOWS\FONTS\SEGOEUI.TTF";
const YU_GOTHIC: &str = r"C:\WINDOWS\FONTS\YUGOTHM.TTC";
const YAHEI: &str = r"C:\WINDOWS\FONTS\MSYH.TTC";
const EMOJI: &str = r"C:\WINDOWS\FONTS\SEGUIEMJ.TTF";

/// DirectWrite's kinds of a font file.
const TRUETYPE: i32 = 1;
const COLLECTION: i32 = 2;

/// An answer of DirectWrite held in memory: the primary font, the font of each sample, the
/// user's language, and the letters of the machine's own disks.
struct Recorded {
    primary: Option<SystemFont>,
    fallbacks: Vec<(&'static str, &'static str, SystemFont)>,
    language: Vec<u16>,
    disks: &'static [u8],
}

impl FontSource for Recorded {
    fn primary(&self) -> Option<SystemFont> {
        self.primary.clone()
    }

    fn fallback(&self, sample: &str, language: &str) -> Option<SystemFont> {
        let found = self
            .fallbacks
            .iter()
            .find(|(s, l, _)| *s == sample && *l == language);
        found.map(|(_, _, font)| font.clone())
    }

    fn user_language(&self) -> Vec<u16> {
        self.language.clone()
    }

    fn is_local_drive(&self, letter: u8) -> bool {
        self.disks.contains(&letter)
    }
}

fn font(file: &str, face: u32, kind: i32) -> SystemFont {
    SystemFont {
        file: file.encode_utf16().collect(),
        face,
        kind,
    }
}

/// An English Windows 11 with the Japanese and the Chinese fonts.
fn windows() -> Recorded {
    let ui = || font(UI, 0, TRUETYPE);
    Recorded {
        primary: Some(ui()),
        fallbacks: vec![
            ("あ", "ja-JP", font(YU_GOTHIC, 1, COLLECTION)),
            ("们", "zh-CN", font(YAHEI, 0, COLLECTION)),
            ("們", "zh-TW", font(YAHEI, 0, COLLECTION)),
            ("α", "el-GR", ui()),
            ("д", "ru-RU", ui()),
            ("😀", "en-US", font(EMOJI, 0, TRUETYPE)),
        ],
        language: "en-US".encode_utf16().collect(),
        disks: b"CD",
    }
}

/// The file, face index and tags of each entry.
fn entries(list: &FontList) -> Vec<(&str, u32, Vec<&str>)> {
    list.fonts
        .iter()
        .map(|font| {
            let FaceName::Index(index) = font.face else {
                panic!("a face by index");
            };
            let tags = font.langs.iter().map(String::as_str).collect();
            (font.file.as_str(), index, tags)
        })
        .collect()
}

/// [`host_fonts`] over `source`, its files from `open`, with the lines it logs.
fn started(
    source: Option<Recorded>,
    open: impl FnMut(&str) -> Option<Vec<u8>> + Clone + Send + 'static,
) -> (Result<FontCollection, i32>, Vec<String>) {
    let (recorded, log) = recording_log();
    let log: Log = Arc::new(log);
    let fonts = host_fonts(source, open, &log, || {});
    (fonts, lines(&recorded))
}

#[test]
fn the_chain_follows_the_probes() {
    let list = font_list(&windows());
    assert_eq!(
        entries(&list),
        [
            (UI, 0, vec!["el-Grek", "ru-Cyrl"]),
            (YU_GOTHIC, 1, vec!["ja"]),
            (YAHEI, 0, vec!["zh-Hans", "zh-Hant"]),
            (EMOJI, 0, vec!["und-Zsye"]),
        ],
        "a face once, with every language it was given for"
    );
    assert_eq!(list.skipped, 0, "a script with no font is no skip");
    assert_eq!(list.language.as_deref(), Some("en-US"));
    let (fonts, log) = started(Some(windows()), |file| (file == UI).then(|| LATIN.to_vec()));
    assert!(fonts.is_ok());
    assert_eq!(log, ["fonts=1", "fonts_chain=3"]);
}

#[test]
fn two_faces_of_a_file_are_two_fonts() {
    let mut source = windows();
    source.fallbacks[2].2 = font(YAHEI, 1, COLLECTION);
    let list = font_list(&source);
    let faces: Vec<_> = entries(&list).iter().map(|e| (e.0, e.1)).collect();
    assert_eq!(faces[2..4], [(YAHEI, 0), (YAHEI, 1)]);
}

#[test]
fn malformed_fonts_are_skipped_and_counted() {
    let long = format!(r"C:\{}", "a".repeat(MAX_FONT_PATH_UNITS));
    let lone = SystemFont {
        file: vec![0x43, 0x3A, 0x5C, 0xD800],
        face: 0,
        kind: TRUETYPE,
    };
    for (case, bad) in [
        ("no file", font("", 0, TRUETYPE)),
        ("relative path", font(r"fonts\a.ttf", 0, TRUETYPE)),
        ("no folder after the drive", font("C:a.ttf", 0, TRUETYPE)),
        (
            "another machine",
            font(r"\\server\share\a.ttf", 0, TRUETYPE),
        ),
        ("a device", font(r"\\.\pipe\a", 0, TRUETYPE)),
        ("a network drive", font(r"Z:\a.ttf", 0, TRUETYPE)),
        ("no drive letter", font(r"1:\a.ttf", 0, TRUETYPE)),
        ("a lone surrogate", lone),
        ("nul inside", font("C:\\a\0.ttf", 0, TRUETYPE)),
        ("long path", font(&long, 0, TRUETYPE)),
        ("face past the bound", font(r"C:\a.ttc", 256, COLLECTION)),
        ("a Type 1 font", font(r"C:\a.pfm", 0, 3)),
        ("a bitmap font", font(r"C:\a.fon", 0, 5)),
        ("an unknown kind", font(r"C:\a.ttf", 0, -1)),
    ] {
        let mut source = windows();
        source.fallbacks = vec![("あ", "ja-JP", bad)];
        let list = font_list(&source);
        assert_eq!(entries(&list), [(UI, 0, vec![])], "{case}");
        assert_eq!(list.skipped, 1, "{case}");
    }
}

#[test]
fn a_disk_is_asked_by_its_capital() {
    let mut source = windows();
    source.fallbacks = vec![("あ", "ja-JP", font(r"d:\fonts\a.ttc", 0, COLLECTION))];
    let list = font_list(&source);
    assert_eq!(list.fonts.len(), 2, "a font of the second disk");
    assert_eq!(list.skipped, 0);
}

#[test]
fn no_font_is_the_start_up_error() {
    let no_open = |_: &str| -> Option<Vec<u8>> { panic!("no file is opened") };
    let empty = Recorded {
        primary: None,
        fallbacks: vec![],
        language: vec![],
        disks: b"C",
    };
    for (case, source) in [("no DirectWrite", None), ("no fonts", Some(empty))] {
        let (fonts, log) = started(source, no_open);
        assert_eq!(fonts.err(), Some(START_REFUSED_EXIT_CODE), "{case}");
        assert_eq!(log, ["start_error=NoFonts"], "{case}");
    }
    let (fonts, log) = started(Some(windows()), |_| None);
    assert_eq!(fonts.err(), Some(START_REFUSED_EXIT_CODE));
    assert_eq!(log, ["start_error=NoFonts"], "no file that opens");
}

#[test]
fn an_unreadable_first_font_is_passed_over() {
    let (fonts, log) = started(Some(windows()), |file| match file {
        UI => Some(b"not a font".to_vec()),
        YU_GOTHIC => None,
        _ => Some(LATIN.to_vec()),
    });
    assert!(fonts.is_ok());
    assert_eq!(log, ["fonts=1", "fonts_chain=1", "fonts_skipped=2"]);
}

#[test]
fn the_users_language_comes_first() {
    // Both Chinese fonts draw the character, and the user's language chooses the file opened.
    let opened = |language: &str| {
        let files = Arc::new(std::sync::Mutex::new(Vec::new()));
        let record = Arc::clone(&files);
        let mut source = windows();
        source.language = language.encode_utf16().collect();
        let (recorded, log) = recording_log();
        let log: Log = Arc::new(log);
        let (notify, notified) = std::sync::mpsc::channel();
        let open = move |file: &str| {
            record.lock().expect("log").push(file.to_owned());
            Some(if file == UI { LATIN } else { CJK }.to_vec())
        };
        let fonts = host_fonts(Some(source), open, &log, move || {
            let _ = notify.send(());
        });
        let mut painter = TextPainter::with_collection(fonts.expect("the fonts build"));
        let style = framebind_core::TextStyle::new(16.0);
        painter.layout("日", &style, None);
        while painter.fonts_pending() {
            notified
                .recv_timeout(framebind_host::testing::WAIT)
                .expect("the worker answers");
            painter.poll_fonts();
            painter.layout("日", &style, None);
        }
        assert_eq!(lines(&recorded)[0], "fonts=1");
        files.lock().expect("log").get(1).cloned()
    };
    assert_eq!(opened("ja-JP").as_deref(), Some(YU_GOTHIC));
    assert_eq!(opened("zh-CN").as_deref(), Some(YAHEI));
}

#[test]
fn a_bad_language_orders_nothing() {
    let read = |units: &[u16]| language_tag(units);
    let units = |text: &str| text.encode_utf16().collect::<Vec<u16>>();
    assert_eq!(read(&units("zh-Hant-HK")).as_deref(), Some("zh-Hant-HK"));
    for bad in ["", "ja_JP", "日本", "ja\0JP", &"a".repeat(86)] {
        assert_eq!(read(&units(bad)), None, "{} units", bad.len());
    }
    assert_eq!(read(&[0xD800]), None);
}

#[test]
fn each_probe_is_one_character_and_once() {
    for (at, probe) in PROBES.iter().enumerate() {
        assert_eq!(probe.sample.chars().count(), 1, "probe {at}");
        let same = |other: &Probe| (other.sample, other.language) == (probe.sample, probe.language);
        let first = PROBES.iter().position(same);
        assert_eq!(first, Some(at), "probe {at} is there twice");
    }
}

#[test]
fn a_font_prints_lengths_only() {
    let printed = format!("{:?}", font(UI, 2, TRUETYPE));
    assert!(
        !printed.contains("SEGOE") && !printed.contains("83"),
        "{printed}"
    );
    assert!(printed.contains("28"), "{printed}");
}
