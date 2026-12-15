//! The fontconfig calls over a fake library: C functions written here that hand out counted
//! objects, so each is seen destroyed once, and answers as a broken library could give them.

use std::cell::RefCell;
use std::ffi::{CStr, c_char, c_int, c_uchar, c_void};
use std::ptr;

use super::{
    FcCharSet, FcConfig, FcFontSet, FcLangSet, FcPattern, Library, MAX_FORMAT_BYTES, copy_bounded,
    sort,
};
use crate::fonts::{SortedFont, SortedFonts};

/// A failure no function of fontconfig used here gives for a match.
const NO_MATCH: c_int = 1;

/// The addresses of the config and the pattern `sort` makes, never read, and unlike each other so
/// one passed for the other is seen.
const CONFIG: *mut FcConfig = ptr::without_provenance_mut(0x1000);
const PATTERN: *mut FcPattern = ptr::without_provenance_mut(0x2000);

/// One font of the fake answer.
#[derive(Clone)]
struct Font {
    file: Option<&'static CStr>,
    index: Option<c_int>,
    format: Option<&'static CStr>,
    languages: &'static [&'static CStr],
}

const SANS: Font = Font {
    file: Some(c"/usr/share/fonts/a.ttf"),
    index: Some(2),
    format: Some(c"TrueType"),
    languages: &[c"ja", c"zh-tw"],
};

/// What the fake library does and has done on this thread.
#[derive(Default)]
struct Fake {
    fonts: Vec<Font>,
    /// The patterns of the answer: pointers to its fonts, then nulls.
    patterns: Vec<*mut FcPattern>,
    /// `nfont`, when it is not the count of `patterns`.
    count: Option<c_int>,
    /// The function that fails, by its name here.
    fails: &'static str,
    calls: Vec<String>,
}

thread_local! {
    static FAKE: RefCell<Fake> = RefCell::new(Fake::default());
}

/// Logs `call`, and says whether it succeeds.
fn called(call: &str) -> bool {
    FAKE.with_borrow_mut(|fake| {
        fake.calls.push(call.to_owned());
        fake.fails != call
    })
}

/// [`called`] for a call whose arguments are `right`; else it is logged as one with wrong
/// arguments, which no test expects. An assertion here would abort the test binary: a panic does
/// not leave a C function.
fn called_with(call: &str, right: bool) -> bool {
    if right {
        called(call)
    } else {
        called(&format!("{call} with wrong arguments"))
    }
}

extern "C" fn init() -> *mut FcConfig {
    if called("config") {
        CONFIG
    } else {
        ptr::null_mut()
    }
}

extern "C" fn config_destroy(config: *mut FcConfig) {
    called_with("-config", config == CONFIG);
}

extern "C" fn substitute(config: *mut FcConfig, pattern: *mut FcPattern, kind: c_int) -> c_int {
    // 0 is `FcMatchPattern`; the other kinds run other rules of the configuration.
    let right = config == CONFIG && pattern == PATTERN && kind == 0;
    c_int::from(called_with("substitute", right))
}

extern "C" fn config_defaults(config: *mut FcConfig, pattern: *mut FcPattern) {
    let right = config == CONFIG && pattern == PATTERN;
    called_with("defaults of the config", right);
}

extern "C" fn defaults(pattern: *mut FcPattern) {
    called_with("defaults", pattern == PATTERN);
}

extern "C" fn pattern_create() -> *mut FcPattern {
    if called("pattern") {
        PATTERN
    } else {
        ptr::null_mut()
    }
}

extern "C" fn pattern_destroy(pattern: *mut FcPattern) {
    called_with("-pattern", pattern == PATTERN);
}

unsafe extern "C" fn add(
    pattern: *mut FcPattern,
    name: *const c_char,
    value: *const c_uchar,
) -> c_int {
    // SAFETY: `sort` passes two NUL-terminated strings.
    let (name, value) = unsafe { (CStr::from_ptr(name), CStr::from_ptr(value.cast())) };
    let call = format!("{}={}", name.to_string_lossy(), value.to_string_lossy());
    c_int::from(called_with(&call, pattern == PATTERN))
}

unsafe extern "C" fn font_sort(
    config: *mut FcConfig,
    pattern: *mut FcPattern,
    trim: c_int,
    wanted: *mut *mut FcCharSet,
    result: *mut c_int,
) -> *mut FcFontSet {
    // 1 is `FcTrue`: the list is trimmed.
    let right = config == CONFIG && pattern == PATTERN && trim == 1;
    if !called_with("sort", right && wanted.is_null() && !result.is_null()) {
        return ptr::null_mut();
    }
    FAKE.with_borrow_mut(|fake| {
        let nfont = c_int::try_from(fake.patterns.len()).expect("few");
        Box::into_raw(Box::new(FcFontSet {
            nfont: fake.count.unwrap_or(nfont),
            sfont: nfont,
            fonts: if fake.patterns.is_empty() {
                ptr::null_mut()
            } else {
                fake.patterns.as_mut_ptr()
            },
        }))
    })
}

unsafe extern "C" fn set_destroy(set: *mut FcFontSet) {
    called("-set");
    // SAFETY: `font_sort` made it with `Box::into_raw`, and it is destroyed once (a second time
    // is what the tests look for in the calls).
    drop(unsafe { Box::from_raw(set) });
}

/// Whether a getter is asked for the first value of `object`. For another object or value the
/// getters answer [`NO_MATCH`], as fontconfig does for one a pattern does not have.
///
/// # Safety
/// `name` is NUL-terminated.
unsafe fn asks_for(object: &CStr, name: *const c_char, n: c_int) -> bool {
    // SAFETY: the caller's duty.
    unsafe { CStr::from_ptr(name) == object && n == 0 }
}

/// The fake font behind `pattern`.
fn font_of(pattern: *const FcPattern) -> Font {
    // SAFETY: the patterns of the answer point to the fonts `with_fonts` keeps alive.
    unsafe { (*pattern.cast::<Font>()).clone() }
}

unsafe extern "C" fn get_string(
    pattern: *const FcPattern,
    name: *const c_char,
    n: c_int,
    value: *mut *mut c_uchar,
) -> c_int {
    let font = font_of(pattern);
    // SAFETY: `SortedSet::string` passes a NUL-terminated name.
    let asks_for = |object| unsafe { asks_for(object, name, n) };
    let text = if asks_for(c"file") {
        font.file
    } else if asks_for(c"fontformat") {
        font.format
    } else {
        None
    };
    let Some(text) = text else { return NO_MATCH };
    // SAFETY: `value` takes one pointer.
    unsafe { *value = text.as_ptr().cast_mut().cast() };
    0
}

unsafe extern "C" fn get_integer(
    pattern: *const FcPattern,
    name: *const c_char,
    n: c_int,
    value: *mut c_int,
) -> c_int {
    // SAFETY: `SortedSet::font` passes a NUL-terminated name.
    let asked = unsafe { asks_for(c"index", name, n) };
    let Some(index) = font_of(pattern).index.filter(|_| asked) else {
        return NO_MATCH;
    };
    // SAFETY: `value` takes one `int`.
    unsafe { *value = index };
    0
}

unsafe extern "C" fn get_lang_set(
    pattern: *const FcPattern,
    name: *const c_char,
    n: c_int,
    value: *mut *mut FcLangSet,
) -> c_int {
    // SAFETY: `SortedSet::tags` passes a NUL-terminated name.
    let asked = unsafe { asks_for(c"lang", name, n) };
    if !asked || font_of(pattern).languages.is_empty() {
        return NO_MATCH;
    }
    // The language set of a font is the font.
    // SAFETY: `value` takes one pointer.
    unsafe { *value = pattern.cast_mut().cast() };
    0
}

unsafe extern "C" fn has_lang(set: *const FcLangSet, language: *const c_uchar) -> c_int {
    // SAFETY: `SortedSet::tags` passes a NUL-terminated language.
    let language = unsafe { CStr::from_ptr(language.cast()) };
    let languages = font_of(set.cast()).languages;
    // 1: the language in another territory, which is not this one.
    c_int::from(!languages.contains(&language))
}

const FAKE_LIBRARY: Library = Library {
    init_load_config_and_fonts: init,
    config_destroy,
    config_substitute: substitute,
    config_set_default_substitute: Some(config_defaults),
    default_substitute: defaults,
    pattern_create,
    pattern_destroy,
    pattern_add_string: add,
    pattern_get_string: get_string,
    pattern_get_integer: get_integer,
    pattern_get_lang_set: get_lang_set,
    lang_set_has_lang: has_lang,
    font_sort,
    font_set_destroy: set_destroy,
};

/// The fake library's functions by their C names.
const SYMBOLS: [(&CStr, *const ()); 14] = [
    (c"FcInitLoadConfigAndFonts", init as *const ()),
    (c"FcConfigDestroy", config_destroy as *const ()),
    (c"FcConfigSubstitute", substitute as *const ()),
    (CONFIG_DEFAULTS, config_defaults as *const ()),
    (c"FcDefaultSubstitute", defaults as *const ()),
    (c"FcPatternCreate", pattern_create as *const ()),
    (c"FcPatternDestroy", pattern_destroy as *const ()),
    (c"FcPatternAddString", add as *const ()),
    (c"FcPatternGetString", get_string as *const ()),
    (c"FcPatternGetInteger", get_integer as *const ()),
    (c"FcPatternGetLangSet", get_lang_set as *const ()),
    (c"FcLangSetHasLang", has_lang as *const ()),
    (c"FcFontSort", font_sort as *const ()),
    (c"FcFontSetDestroy", set_destroy as *const ()),
];

/// The function an older fontconfig lacks.
const CONFIG_DEFAULTS: &CStr = c"FcConfigSetDefaultSubstitute";

/// The fake library as [`Library::open`] finds it, without the function `missing`.
fn library_without(missing: &CStr) -> Option<Library> {
    let address = |name: &CStr| {
        let found = SYMBOLS.iter().find(|(n, _)| *n == name && *n != missing);
        found.map_or(ptr::null_mut(), |(_, function)| {
            function.cast_mut().cast::<c_void>()
        })
    };
    // SAFETY: each address is null or the fake function of that name, which has its C signature
    // (`FAKE_LIBRARY` takes each one in the field of that name) and is part of this binary.
    unsafe { Library::from_symbols(address) }
}

/// Sets the fake library up with `fonts` and `nulls` null patterns after them.
fn with_fonts(fonts: Vec<Font>, nulls: usize) {
    FAKE.with_borrow_mut(|fake| {
        *fake = Fake::default();
        fake.fonts = fonts;
        let fonts = fake
            .fonts
            .iter()
            .map(|f| ptr::from_ref(f).cast_mut().cast());
        fake.patterns = fonts.chain((0..nulls).map(|_| ptr::null_mut())).collect();
    });
}

fn calls() -> Vec<String> {
    FAKE.with_borrow(|fake| fake.calls.clone())
}

/// A font's file, index, format and tags.
type Parts = (Vec<u8>, i32, Vec<u8>, Vec<&'static str>);

/// What a font of the answer reads as.
fn read(font: Option<SortedFont>) -> Option<Parts> {
    font.map(|font| (font.file, font.index, font.format, font.tags))
}

#[test]
fn every_object_is_destroyed_once() {
    with_fonts(vec![SANS], 0);
    let sorted = sort(FAKE_LIBRARY).expect("sorted");
    let before = [
        "config",
        "pattern",
        "family=sans-serif",
        "substitute",
        "defaults of the config",
        "sort",
        "-pattern",
    ];
    assert_eq!(calls(), before);
    drop(sorted);
    assert_eq!(calls()[before.len()..], ["-set", "-config"]);
}

/// With our config named, fontconfig does not load one of its own beside it.
#[test]
fn the_defaults_come_from_our_config() {
    with_fonts(vec![SANS], 0);
    let library = library_without(c"").expect("every function");
    assert!(sort(library).is_some());
    let calls = calls();
    assert!(
        calls.iter().any(|c| c == "defaults of the config"),
        "{calls:?}"
    );
    assert!(!calls.iter().any(|c| c == "defaults"), "{calls:?}");
}

#[test]
fn an_older_library_fills_in_its_own_defaults() {
    with_fonts(vec![SANS], 0);
    let library = library_without(CONFIG_DEFAULTS).expect("the function is optional");
    assert!(sort(library).is_some());
    let calls = calls();
    assert!(calls.iter().any(|c| c == "defaults"), "{calls:?}");
    let of_config = calls.iter().any(|c| c.starts_with("defaults of"));
    assert!(!of_config, "{calls:?}");
}

#[test]
fn a_library_lacking_another_function_is_missing() {
    for (name, _) in SYMBOLS {
        if name != CONFIG_DEFAULTS {
            assert!(library_without(name).is_none(), "{name:?}");
        }
    }
}

#[test]
fn a_failed_step_destroys_what_was_made() {
    for (fails, destroyed) in [
        ("config", vec![]),
        ("pattern", vec!["-config"]),
        ("family=sans-serif", vec!["-pattern", "-config"]),
        ("substitute", vec!["-pattern", "-config"]),
        ("sort", vec!["-pattern", "-config"]),
    ] {
        with_fonts(vec![SANS], 0);
        FAKE.with_borrow_mut(|fake| fake.fails = fails);
        assert!(sort(FAKE_LIBRARY).is_none(), "{fails}");
        let calls = calls();
        let at = calls.iter().position(|c| c == fails).expect("called");
        assert_eq!(calls[at + 1..], destroyed, "{fails}");
    }
}

#[test]
fn a_font_is_copied_out_with_its_tags() {
    with_fonts(vec![SANS], 0);
    let sorted = sort(FAKE_LIBRARY).expect("sorted");
    assert_eq!(sorted.len(), 1);
    let expected = (
        b"/usr/share/fonts/a.ttf".to_vec(),
        2,
        b"TrueType".to_vec(),
        vec!["ja", "zh-Hant"],
    );
    assert_eq!(read(sorted.font(0)), Some(expected));
    assert_eq!(read(sorted.font(1)), None, "past the end");
}

#[test]
fn a_font_with_parts_missing_is_none() {
    let no_file = Font { file: None, ..SANS };
    let no_index = Font {
        index: None,
        ..SANS
    };
    let bare = Font {
        format: None,
        languages: &[],
        ..SANS
    };
    with_fonts(vec![no_file, no_index, bare], 1);
    let sorted = sort(FAKE_LIBRARY).expect("sorted");
    assert_eq!(sorted.len(), 4);
    assert_eq!(read(sorted.font(0)), None, "no file");
    assert_eq!(read(sorted.font(1)), None, "no index");
    let expected = (b"/usr/share/fonts/a.ttf".to_vec(), 2, vec![], vec![]);
    assert_eq!(read(sorted.font(2)), Some(expected), "no format, no tags");
    assert_eq!(read(sorted.font(3)), None, "a null pattern");
}

#[test]
fn a_broken_count_reads_as_empty() {
    for (case, fonts, count) in [("negative", vec![SANS], -1), ("no array", vec![], 5)] {
        with_fonts(fonts, 0);
        FAKE.with_borrow_mut(|fake| fake.count = Some(count));
        let sorted = sort(FAKE_LIBRARY).expect("sorted");
        assert_eq!(sorted.len(), 0, "{case}");
        assert_eq!(read(sorted.font(0)), None, "{case}");
    }
}

#[test]
fn a_string_is_read_within_its_bound() {
    let text = c"TrueType".to_bytes_with_nul().as_ptr();
    // SAFETY: the string is NUL-terminated and static.
    let (exact, over) = unsafe { (copy_bounded(text, 8), copy_bounded(text, 7)) };
    assert_eq!(exact.as_deref(), Some(b"TrueType".as_slice()));
    assert_eq!(over, None);
    // No NUL in reach: exactly `max + 1` bytes are readable, so a longer read is out of bounds.
    let endless = [b'a'; MAX_FORMAT_BYTES + 1];
    // SAFETY: `max + 1` bytes are readable.
    let read = unsafe { copy_bounded(endless.as_ptr(), MAX_FORMAT_BYTES) };
    assert_eq!(read, None);
}

#[test]
fn an_absent_library_opens_as_none() {
    assert!(Library::open(c"libframebind-no-such-library.so.1").is_none());
}
