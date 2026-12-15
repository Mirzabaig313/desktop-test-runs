//! The host's fonts over hand-written answers of `FcFontSort`, with the paths Debian gives its
//! font packages: the chain, its bound, what is refused, and what the fonts' start logs.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use framebind_core::{
    App, BuildCx, Capitalize, EditBuffer, EditColors, EnterAction, InputConfig, InputKind, Rgba,
    Signal, TextInputConfig, TextStyle, signal,
};
use framebind_host::app_config::START_REFUSED_EXIT_CODE;
use framebind_host::host::Log;
use framebind_host::testing::{lines, recording_log};
use framebind_text::{FaceName, FontCollection, TextPainter};

use super::{
    FontList, MAX_FONT_ENTRIES, MAX_FONT_PATH_BYTES, MAX_SORTED_FONTS, SortedFont, SortedFonts,
    font_list, host_fonts, tags_of,
};

const LATIN: &[u8] = include_bytes!("../../../framebind-text/tests/fixtures/MPLUS1p-Latin.ttf");
const CJK: &[u8] = include_bytes!("../../../../../website/public/pdf-fonts/MPLUS1p-Regular.ttf");

const SANS: &str = "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf";
const CJK_FILE: &str = "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc";
const EMOJI: &str = "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf";

/// A hang guard for the font worker's answers.
const WAIT: Duration = Duration::from_secs(30);

/// A sorted answer held in memory: `None` is an entry fontconfig gives no file for.
struct Recorded(Vec<Option<SortedFont>>);

impl SortedFonts for Recorded {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn font(&self, at: usize) -> Option<SortedFont> {
        self.0[at].clone()
    }
}

fn font(file: &str, index: i32, tags: &[&'static str]) -> Option<SortedFont> {
    Some(SortedFont {
        file: file.as_bytes().to_vec(),
        index,
        format: b"TrueType".to_vec(),
        tags: tags.to_vec(),
    })
}

/// The answer for an English user with Noto's core, CJK and emoji packages.
fn noto() -> Recorded {
    Recorded(vec![
        font(SANS, 0, &["el-Grek", "ru-Cyrl"]),
        font(CJK_FILE, 2, &["ja", "zh-Hans"]),
        font(EMOJI, 0, &["und-Zsye"]),
    ])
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

/// [`host_fonts`] over `sorted`, its files from `open`, with the lines it logs.
fn started(
    sorted: Option<Recorded>,
    open: impl FnMut(&str) -> Option<Vec<u8>> + Clone + Send + 'static,
) -> (Result<FontCollection, i32>, Vec<String>) {
    let (recorded, log) = recording_log();
    let log: Log = Arc::new(log);
    let fonts = host_fonts(sorted, open, &log, || {});
    (fonts, lines(&recorded))
}

#[test]
fn a_recorded_sort_builds_the_chain_in_order() {
    let list = font_list(&noto());
    assert_eq!(
        entries(&list),
        [
            (SANS, 0, vec!["el-Grek", "ru-Cyrl"]),
            (CJK_FILE, 2, vec!["ja", "zh-Hans"]),
            (EMOJI, 0, vec!["und-Zsye"]),
        ]
    );
    assert_eq!(list.skipped, 0);
    let (fonts, log) = started(Some(noto()), |file| (file == SANS).then(|| LATIN.to_vec()));
    assert!(fonts.is_ok());
    assert_eq!(log, ["fonts=1", "fonts_chain=2"]);
}

#[test]
fn entries_past_the_bound_are_skipped_and_counted() {
    let sorted = |n: usize| {
        Recorded(
            (0..n)
                .map(|i| font(&format!("/usr/share/fonts/{i}.ttf"), 0, &[]))
                .collect(),
        )
    };
    let list = font_list(&sorted(MAX_FONT_ENTRIES));
    assert_eq!((list.fonts.len(), list.skipped), (MAX_FONT_ENTRIES, 0));
    let list = font_list(&sorted(MAX_FONT_ENTRIES + 3));
    assert_eq!((list.fonts.len(), list.skipped), (MAX_FONT_ENTRIES, 3));
    assert_eq!(list.fonts[0].file, "/usr/share/fonts/0.ttf");
    let (_, log) = started(Some(sorted(MAX_FONT_ENTRIES + 3)), |_| Some(LATIN.to_vec()));
    assert_eq!(log, ["fonts=1", "fonts_chain=255", "fonts_skipped=3"]);
}

/// The count of fontconfig's list on Ubuntu 24.04 with Noto's core, CJK and emoji packages.
#[test]
fn a_noto_install_keeps_every_font() {
    let script = |i| font(&format!("/usr/share/fonts/{i}.ttf"), 0, &[]);
    let list = font_list(&Recorded((0..164).map(script).collect()));
    assert_eq!((list.fonts.len(), list.skipped), (164, 0));
}

#[test]
fn a_long_list_is_read_to_its_bound() {
    let mut sorted = vec![None; MAX_SORTED_FONTS - 1];
    sorted.extend([font(SANS, 0, &[]), font(EMOJI, 0, &["und-Zsye"])]);
    let list = font_list(&Recorded(sorted));
    assert_eq!(entries(&list), [(SANS, 0, vec![])]);
    assert_eq!(list.skipped, MAX_SORTED_FONTS, "the one past it counts too");
}

#[test]
fn a_languages_first_font_stays_past_the_bound() {
    // As many one-script fonts as the chain takes sort before the CJK and the emoji font.
    let script = |i: usize| font(&format!("/usr/share/fonts/{i}.ttf"), 0, &[]);
    let mut sorted: Vec<_> = (0..MAX_FONT_ENTRIES).map(script).collect();
    sorted.push(font(CJK_FILE, 0, &["ja", "zh-Hans"]));
    sorted.push(font("/usr/share/fonts/second.ttf", 0, &["ja"]));
    sorted.push(font(EMOJI, 0, &["und-Zsye"]));
    let list = font_list(&Recorded(sorted));
    assert_eq!((list.fonts.len(), list.skipped), (MAX_FONT_ENTRIES, 3));
    let files: Vec<_> = entries(&list).iter().map(|e| e.0).collect();
    assert_eq!(files[0], "/usr/share/fonts/0.ttf");
    let last = format!("/usr/share/fonts/{}.ttf", MAX_FONT_ENTRIES - 3);
    assert_eq!(files[MAX_FONT_ENTRIES - 3..], [&last, CJK_FILE, EMOJI]);
}

#[test]
fn a_face_index_reaches_the_chain() {
    // Below the instance bits, the face; a variable font's named instances are one face of it.
    let list = font_list(&Recorded(vec![
        font(CJK_FILE, 3, &[]),
        font(CJK_FILE, 1, &[]),
        font("/v.ttf", 0x0002_0001, &[]),
        font("/v.ttf", 0x0005_0001, &[]),
    ]));
    let faces: Vec<_> = entries(&list).iter().map(|e| (e.0, e.1)).collect();
    assert_eq!(faces, [(CJK_FILE, 3), (CJK_FILE, 1), ("/v.ttf", 1)]);
    assert_eq!(list.skipped, 0, "an instance of a kept face is no skip");
}

#[test]
fn malformed_entries_are_skipped_and_counted() {
    let raw = |file: &[u8], index: i32, format: &[u8]| {
        Some(SortedFont {
            file: file.to_vec(),
            index,
            format: format.to_vec(),
            tags: vec![],
        })
    };
    let long = format!("/{}", "a".repeat(MAX_FONT_PATH_BYTES));
    for (case, bad) in [
        ("no file", None),
        ("empty path", raw(b"", 0, b"TrueType")),
        ("relative path", raw(b"fonts/a.ttf", 0, b"TrueType")),
        ("not utf-8", raw(b"/fonts/\xff.ttf", 0, b"TrueType")),
        ("nul inside", raw(b"/fonts/a\0.ttf", 0, b"TrueType")),
        ("long path", raw(long.as_bytes(), 0, b"TrueType")),
        ("negative index", raw(b"/a.ttf", -1, b"TrueType")),
        ("face past the bound", raw(b"/a.ttf", 256, b"TrueType")),
        ("a bitmap font", raw(b"/a.pcf", 0, b"PCF")),
        ("a Type 1 font", raw(b"/a.pfb", 0, b"Type 1")),
        ("no format", raw(b"/a.ttf", 0, b"")),
    ] {
        let list = font_list(&Recorded(vec![bad, font(SANS, 0, &[])]));
        assert_eq!(entries(&list), [(SANS, 0, vec![])], "{case}");
        assert_eq!(list.skipped, 1, "{case}");
    }
}

#[test]
fn a_missing_library_is_the_start_up_error() {
    let no_open = |_: &str| -> Option<Vec<u8>> { panic!("no file is opened") };
    for (case, sorted) in [
        ("no library", None),
        ("an empty list", Some(Recorded(vec![]))),
        ("nothing usable", Some(Recorded(vec![None]))),
    ] {
        let (fonts, log) = started(sorted, no_open);
        assert_eq!(fonts.err(), Some(START_REFUSED_EXIT_CODE), "{case}");
        assert_eq!(log, ["start_error=NoFonts"], "{case}");
    }
    let (fonts, log) = started(Some(noto()), |_| None);
    assert_eq!(fonts.err(), Some(START_REFUSED_EXIT_CODE));
    assert_eq!(log, ["start_error=NoFonts"], "no file that opens");
}

#[test]
fn an_unreadable_first_font_is_passed_over() {
    let (fonts, log) = started(Some(noto()), |file| match file {
        SANS => Some(b"not a font".to_vec()),
        CJK_FILE => None,
        _ => Some(LATIN.to_vec()),
    });
    assert!(fonts.is_ok());
    assert_eq!(log, ["fonts=1", "fonts_chain=0", "fonts_skipped=2"]);
}

#[test]
fn each_language_gives_its_tag() {
    assert_eq!(tags_of(|_| false), Vec::<&str>::new());
    let zh_tw = tags_of(|lang| lang == c"zh-tw");
    assert_eq!(zh_tw, ["zh-Hant"]);
    let emoji = tags_of(|lang| lang == c"und-zsye");
    assert_eq!(emoji, ["und-Zsye"]);
}

/// How many answers the worker gives before Japanese shows in a focused text input of `kind`,
/// whose app has the host's fonts: a Latin font, then the Japanese one, which records each read
/// with the name of the thread it runs on.
fn answers_until_japanese_shows(kind: InputKind) -> (usize, Vec<(String, bool)>) {
    let reads = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&reads);
    let this = std::thread::current().id();
    let open = move |file: &str| {
        let off_thread = std::thread::current().id() != this;
        record
            .lock()
            .expect("log")
            .push((file.to_owned(), off_thread));
        match file {
            SANS => Some(LATIN.to_vec()),
            CJK_FILE => Some(CJK.to_vec()),
            _ => None,
        }
    };
    let sorted = Recorded(vec![font(SANS, 0, &[]), font(CJK_FILE, 0, &["ja"])]);
    let (notify, notified): (Sender<()>, _) = channel();
    let log: Log = Arc::new(|_: &str| {});
    let fonts = host_fonts(Some(sorted), open, &log, move || {
        let _ = notify.send(());
    })
    .expect("the fonts build");
    let mut app = input_app(fonts, kind);
    let mut answers = 0;
    for frame in 1.. {
        app.repaint_all();
        app.frame(frame * 16_666_667);
        if !app.text_painter_mut().fonts_pending() {
            break;
        }
        loop {
            notified.recv_timeout(WAIT).expect("the worker answers");
            if app.text_painter_mut().poll_fonts() {
                break;
            }
        }
        app.fonts_changed();
        answers += 1;
    }
    let reads = reads.lock().expect("log").clone();
    (answers, reads)
}

/// An app of one text input of `kind` that holds Japanese.
fn input_app(fonts: FontCollection, kind: InputKind) -> App {
    let made: Rc<Cell<Option<Signal<EditBuffer>>>> = Rc::new(Cell::new(None));
    let m = Rc::clone(&made);
    let mut app = App::new(TextPainter::with_collection(fonts), move || {
        let buffer = signal(EditBuffer::new(""));
        m.set(Some(buffer));
        move |cx: &mut BuildCx| {
            let ink = Rgba(20, 20, 20, 255);
            let text = cx.text(String::new, move || (TextStyle::new(16.0), ink));
            let colors = move || EditColors::new(ink, ink, ink);
            let editable = cx.editable(text, buffer, || false, || true, colors);
            let config = InputConfig::new(kind, EnterAction::Done, false, Capitalize::None);
            let input = TextInputConfig {
                editable,
                buffer,
                input_config: Box::new(move || config),
                on_action: None,
                on_menu: None,
            };
            cx.text_input(text, input);
            text
        }
    });
    app.set_viewport(800, 600, 1.0);
    app.frame(0);
    let buffer = made.get().expect("built");
    app.update(move || buffer.update(|b| b.insert("日本")));
    app
}

/// Duty 13 of the host contract's checklist: a revealed password over a plain buffer is laid out
/// sensitive, so the worker is told none of its characters. It is asked to look through the
/// fallback file, then to load it, where plain text gets the font it names in one answer.
#[test]
fn a_revealed_password_never_reaches_the_font_worker() {
    let (answers, reads) = answers_until_japanese_shows(InputKind::Text);
    assert_eq!(answers, 1, "plain text says what it needs");
    let expected = [(SANS.to_owned(), false), (CJK_FILE.to_owned(), true)];
    assert_eq!(reads, expected, "the fallback is read off the UI thread");
    let (answers, _) = answers_until_japanese_shows(InputKind::Secret { revealed: true });
    assert_eq!(answers, 2, "the password is not told: a look, then a load");
}

/// Over the machine's own `libfontconfig` and fonts, which the Linux container has.
#[cfg(target_os = "linux")]
#[test]
fn the_machines_fonts_open() {
    let (recorded, log) = recording_log();
    let log: Log = Arc::new(log);
    assert!(super::system_fonts(&log).is_ok());
    let lines = lines(&recorded);
    assert!(lines.iter().any(|line| line == "fonts=1"), "{lines:?}");
    assert!(
        lines.iter().any(|line| line.starts_with("fonts_chain=")),
        "{lines:?}"
    );
}
