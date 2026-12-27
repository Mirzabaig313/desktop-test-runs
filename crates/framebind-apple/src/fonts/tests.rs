use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use super::*;
use crate::MAX_MAPPED_FONT_BYTES;
use crate::codes::{
    FONT_FALLBACK, FONT_PRIMARY, FONT_PROBE_CHINESE_HONG_KONG, FONT_PROBE_CHINESE_SIMPLIFIED,
    FONT_PROBE_CHINESE_TRADITIONAL, FONT_PROBE_DEVANAGARI, FONT_PROBE_EMOJI, FONT_PROBE_JAPANESE,
    FONT_PROBE_KOREAN, FONT_PROBE_THAI,
};
use crate::test_support::{SYSTEM_FONT, TempDir, entry, named_entry, system_font_present};

/// Reads `entries` as the shell's array.
fn read(entries: &[FontEntry]) -> Result<Vec<Entry>, FontRefusal> {
    // SAFETY: the array is live and holds `len` entries, and the pointers inside each entry are
    // those of live buffers of the stated lengths (an entry that lies is refused before it is
    // read: the tests that build one say so).
    unsafe { read_entries(entries.as_ptr(), entries.len()) }
}

/// What reading and checking a lone primary entry for `path` refuses with, if it does.
fn refusal_of(path: &[u8]) -> Option<FontRefusal> {
    match read(&[entry(path, FONT_PRIMARY)]) {
        Err(refusal) => Some(refusal),
        Ok(entries) => collection(&entries, "").err(),
    }
}

#[test]
fn font_paths_outside_the_folder_are_refused() {
    let link_dir = TempDir::new();
    let link = link_dir.0.join("link.ttf");
    std::os::unix::fs::symlink(SYSTEM_FONT, &link).expect("symlink");
    let link_bytes = link.to_str().expect("utf-8 temp path").as_bytes().to_vec();
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("dot dot", b"/System/Library/Fonts/../../etc/hosts".to_vec()),
        ("relative", b"System/Library/Fonts/SFNS.ttf".to_vec()),
        ("other folder", b"/Library/Fonts/x.ttf".to_vec()),
        ("the folder itself", b"/System/Library/Fonts".to_vec()),
        ("nul", b"/System/Library/Fonts/x\0.ttf".to_vec()),
        ("not utf-8", b"/System/Library/Fonts/\xff\xfe.ttf".to_vec()),
        ("link from elsewhere", link_bytes),
    ];
    for (case, path) in &cases {
        assert_eq!(refusal_of(path), Some(FontRefusal::BadEntry), "{case}");
    }
}

#[test]
fn a_path_inside_the_folder_passes_the_check() {
    let path = checked_path("/System/Library/Fonts/SFNS.ttf", ALLOWED_FONT_DIRS).expect("inside");
    assert_eq!(path, Path::new(SYSTEM_FONT));
    assert!(checked_path("/System/Library/Fonts/../Fonts/SFNS.ttf", ALLOWED_FONT_DIRS).is_none());
}

#[test]
fn bad_entries_are_refused_before_any_open() {
    let ok = b"/System/Library/Fonts/SFNS.ttf";
    let good = entry(ok, FONT_PRIMARY);
    let mut unknown_kind = entry(ok, FONT_PRIMARY);
    unknown_kind.kind = 10;
    let mut null_path = entry(ok, FONT_PRIMARY);
    null_path.path = std::ptr::null();
    let mut long_name = entry(ok, FONT_FALLBACK);
    long_name.postscript_name = ok.as_ptr();
    long_name.postscript_name_len = MAX_POSTSCRIPT_NAME_BYTES + 1;
    let mut null_name = entry(ok, FONT_FALLBACK);
    null_name.postscript_name_len = 3;
    let mut bad_name = entry(ok, FONT_FALLBACK);
    bad_name.postscript_name = b"\xff\xfe".as_ptr();
    bad_name.postscript_name_len = 2;
    let mut long_path = entry(ok, FONT_PRIMARY);
    long_path.path_len = MAX_FONT_PATH_BYTES + 1;
    let mut empty_path = entry(ok, FONT_PRIMARY);
    empty_path.path_len = 0;
    for (case, bad) in [
        ("unknown kind", unknown_kind),
        ("null path", null_path),
        ("long name", long_name),
        ("null name", null_name),
        ("name not utf-8", bad_name),
        ("long path", long_path),
        ("empty path", empty_path),
    ] {
        assert_eq!(
            read(&[good, bad]).err(),
            Some(FontRefusal::BadEntry),
            "{case}"
        );
    }
}

#[test]
fn the_entry_list_is_bounded_and_needs_a_primary() {
    let ok = b"/System/Library/Fonts/SFNS.ttf";
    let entries: Vec<FontEntry> = (0..=crate::MAX_FONT_ENTRIES)
        .map(|_| entry(ok, FONT_FALLBACK))
        .collect();
    assert_eq!(read(&entries).err(), Some(FontRefusal::TooManyEntries));
    // SAFETY: a null pointer with a length is refused before it is read.
    let null = unsafe { read_entries(std::ptr::null(), 1) };
    assert_eq!(null.err(), Some(FontRefusal::BadEntry));
    // SAFETY: a zero length reads nothing.
    let none = unsafe { read_entries(std::ptr::null(), 0) }.expect("no entries decode");
    assert_eq!(collection(&none, "").err(), Some(FontRefusal::PrimaryCount));
    let falls = read(&[entry(ok, FONT_FALLBACK)]).expect("decodes");
    assert_eq!(
        collection(&falls, "").err(),
        Some(FontRefusal::PrimaryCount)
    );
    let twice = read(&[entry(ok, FONT_PRIMARY), entry(ok, FONT_PRIMARY)]).expect("decodes");
    assert_eq!(
        collection(&twice, "").err(),
        Some(FontRefusal::PrimaryCount)
    );
}

#[test]
fn a_misaligned_entry_array_is_refused() {
    let ok = b"/System/Library/Fonts/SFNS.ttf";
    let mut bytes = vec![0_u8; 2 * size_of::<FontEntry>() + 1];
    let offset = usize::from(bytes.as_ptr().align_offset(align_of::<FontEntry>()) == 0);
    let at = bytes[offset..].as_mut_ptr().cast::<FontEntry>();
    // SAFETY: the buffer holds room for one entry at `at`; the write is unaligned on purpose.
    unsafe { at.write_unaligned(entry(ok, FONT_PRIMARY)) };
    // SAFETY: a misaligned pointer is refused before it is read.
    let refused = unsafe { read_entries(at, 1) };
    assert_eq!(refused.err(), Some(FontRefusal::BadEntry));
}

#[test]
fn the_font_entry_has_the_c_layout() {
    assert_eq!(size_of::<FontEntry>(), 40);
    assert_eq!(align_of::<FontEntry>(), 8);
    assert_eq!(std::mem::offset_of!(FontEntry, kind), 32);
}

#[test]
fn the_system_font_maps() {
    if !system_font_present() {
        return;
    }
    // SAFETY: the system volume is sealed and mounted read-only: nothing changes the font.
    let mapped = unsafe {
        framebind_host::mapped_file::MappedFile::open_in(
            Path::new(SYSTEM_FONT),
            framebind_host::mapped_file::MAX_FONT_BYTES,
            ALLOWED_FONT_DIRS,
        )
    }
    .expect("the system font maps");
    assert!(!mapped.as_ref().is_empty());
    let decoded = read(&[entry(SYSTEM_FONT.as_bytes(), FONT_PRIMARY)]).expect("decodes");
    let built = collection(&decoded, "").expect("the collection builds");
    assert_eq!((built.faces, built.skipped), (1, 0));
}

#[test]
fn a_bad_fallback_is_skipped_and_counted() {
    if !system_font_present() {
        return;
    }
    let primary = entry(SYSTEM_FONT.as_bytes(), FONT_PRIMARY);
    let outside = entry(b"/Library/Fonts/x.ttf", FONT_FALLBACK);
    let relative = entry(b"System/Library/Fonts/x.ttf", FONT_FALLBACK);
    let missing = entry(b"/System/Library/Fonts/NoSuchFont.ttf", FONT_FALLBACK);
    let decoded = read(&[primary, outside, relative, missing]).expect("decodes");
    let built = collection(&decoded, "").expect("a skipped fallback does not refuse");
    // The two paths outside the folder are skipped; the one inside is not opened at all.
    assert_eq!((built.faces, built.skipped), (1, 2));
}

#[test]
fn a_missing_primary_in_the_folder_is_unreadable() {
    let missing = b"/System/Library/Fonts/NoSuchFont-0.ttf";
    assert_eq!(refusal_of(missing), Some(FontRefusal::Unreadable));
}

#[test]
fn a_refusal_is_one_fixed_line() {
    for (refusal, line) in [
        (FontRefusal::TooManyEntries, "font_error=TooManyEntries"),
        (FontRefusal::BadEntry, "font_error=BadEntry"),
        (FontRefusal::PrimaryCount, "font_error=PrimaryCount"),
        (FontRefusal::Unreadable, "font_error=Unreadable"),
        (FontRefusal::BadFont, "font_error=BadFont"),
    ] {
        assert_eq!(refusal.log_line(), line);
    }
}

#[test]
fn an_entry_debug_prints_no_text() {
    let path = b"/System/Library/Fonts/SecretPathMarker.ttf";
    let name = b".SecretNameMarker-Regular";
    let entries = read(&[named_entry(path, name, FONT_PRIMARY)]).expect("decodes");
    let printed = format!("{:?}", entries[0]);
    for text in ["SecretPathMarker", "SecretNameMarker", "System"] {
        assert!(!printed.contains(text), "{printed}");
    }
    assert!(
        printed.contains(&format!("path_len: {}", path.len())),
        "{printed}"
    );
    assert!(
        printed.contains(&format!("name_len: {}", name.len())),
        "{printed}"
    );
}

#[test]
fn a_locale_is_utf8_and_bounded() {
    // SAFETY: each pointer is null with a length of 0 or the start of a live buffer of that
    // length; a null pointer with a length is refused unread.
    let read = |ptr: *const u8, len: usize| unsafe { read_locale(ptr, len) };
    assert_eq!(read(std::ptr::null(), 0), Some(""));
    assert_eq!(read(b"ja-JP".as_ptr(), 5), Some("ja-JP"));
    assert_eq!(read(std::ptr::null(), 5), None, "null with a length");
    assert_eq!(read(b"\xff\xfe".as_ptr(), 2), None, "not utf-8");
    let long = [b'a'; MAX_LOCALE_BYTES + 1];
    assert_eq!(read(long.as_ptr(), long.len()), None, "too long");
    assert!(
        read(long.as_ptr(), MAX_LOCALE_BYTES).is_some(),
        "at the bound"
    );
}

/// A simulator runtime's root, as CoreSimulator names it for an iOS 26 runtime.
const SIM_ROOT: &str = "/Library/Developer/CoreSimulator/Volumes/iOS_23A343/Library/Developer/CoreSimulator/Profiles/Runtimes/iOS 26.0.simruntime/Contents/Resources/RuntimeRoot";

/// A temporary runtime root holding a copy of the system font at `System/Library/Fonts/CoreUI`.
/// `None` when the system font is absent.
fn runtime_root_with_font() -> Option<(TempDir, PathBuf, String)> {
    if !system_font_present() {
        return None;
    }
    let dir = TempDir::new();
    let root = dir.0.join("RuntimeRoot");
    let fonts = root.join("System/Library/Fonts/CoreUI");
    std::fs::create_dir_all(&fonts).expect("font folder");
    let font = fonts.join("SFUI.ttf");
    std::fs::copy(SYSTEM_FONT, &font).expect("copy the font");
    let font = font.to_str().expect("utf-8 temp path").to_owned();
    Some((dir, root, font))
}

/// What building a collection for a lone primary at `path` gives, with the folders of `root`.
fn collect_with(root: Option<&Path>, path: &str) -> Result<Collected, FontRefusal> {
    let entries = read(&[entry(path.as_bytes(), FONT_PRIMARY)]).expect("decodes");
    collection_in(&entries, &allowed_font_dirs(root), "")
}

#[test]
fn a_font_under_the_given_root_maps() {
    let Some((_dir, root, font)) = runtime_root_with_font() else {
        return;
    };
    let built = collect_with(Some(&root), &font).expect("the runtime's font maps");
    assert_eq!((built.faces, built.skipped), (1, 0));
}

#[test]
fn a_font_under_the_roots_framework_folder_maps() {
    let Some((_dir, root, _font)) = runtime_root_with_font() else {
        return;
    };
    // PingFang's place below a simulator runtime: the framework folder, not the fonts folder.
    let folder = root.join("System/Library/PrivateFrameworks/FontServices.framework/Resources");
    std::fs::create_dir_all(&folder).expect("framework folder");
    let font = folder.join("Reserved.ttf");
    std::fs::copy(SYSTEM_FONT, &font).expect("copy the font");
    let font = font.to_str().expect("utf-8 temp path");
    let built = collect_with(Some(&root), font).expect("the framework folder is allowed");
    assert_eq!((built.faces, built.skipped), (1, 0));
    assert_eq!(
        collect_with(None, font).err(),
        Some(FontRefusal::BadEntry),
        "and only below the root"
    );
}

#[test]
fn a_font_is_refused_without_a_simulator_root() {
    let Some((_dir, _root, font)) = runtime_root_with_font() else {
        return;
    };
    assert_eq!(collect_with(None, &font).err(), Some(FontRefusal::BadEntry));
}

#[test]
fn a_font_outside_the_font_folder_is_refused() {
    let Some((_dir, root, _font)) = runtime_root_with_font() else {
        return;
    };
    for (case, folder) in [
        ("other folder of the root", "Library/Fonts"),
        ("sibling of the font folder", "System/Library/Other"),
        ("the root itself", ""),
    ] {
        let dir = root.join(folder);
        std::fs::create_dir_all(&dir).expect("folder");
        let font = dir.join("x.ttf");
        std::fs::copy(SYSTEM_FONT, &font).expect("copy the font");
        let font = font.to_str().expect("utf-8 temp path");
        assert_eq!(
            collect_with(Some(&root), font).err(),
            Some(FontRefusal::BadEntry),
            "{case}"
        );
    }
}

#[test]
fn outward_links_and_dot_dot_are_refused() {
    let Some((_dir, root, font)) = runtime_root_with_font() else {
        return;
    };
    let fonts = root.join("System/Library/Fonts");
    let up = format!("{}/../../../SFUI.ttf", fonts.display());
    assert_eq!(
        collect_with(Some(&root), &up).err(),
        Some(FontRefusal::BadEntry),
        "dot dot"
    );
    let out = fonts.join("out.ttf");
    std::os::unix::fs::symlink("/etc/hosts", &out).expect("symlink");
    let out = out.to_str().expect("utf-8 temp path");
    assert_eq!(
        collect_with(Some(&root), out).err(),
        Some(FontRefusal::Unreadable),
        "link out"
    );
    let elsewhere = TempDir::new();
    let from_elsewhere = elsewhere.0.join("in.ttf");
    std::os::unix::fs::symlink(&font, &from_elsewhere).expect("symlink");
    let from_elsewhere = from_elsewhere.to_str().expect("utf-8 temp path");
    assert_eq!(
        collect_with(Some(&root), from_elsewhere).err(),
        Some(FontRefusal::BadEntry),
        "link in from elsewhere"
    );
}

#[test]
fn a_root_reached_through_a_link_is_accepted() {
    let Some((dir, root, _font)) = runtime_root_with_font() else {
        return;
    };
    let linked = dir.0.join("linked-root");
    std::os::unix::fs::symlink(&root, &linked).expect("symlink");
    let font = linked.join("System/Library/Fonts/CoreUI/SFUI.ttf");
    let font = font.to_str().expect("utf-8 temp path");
    assert!(collect_with(Some(&linked), font).is_ok());
}

#[test]
fn a_root_that_is_not_plain_adds_nothing() {
    let only_system: Vec<String> = ALLOWED_FONT_DIRS.iter().map(|d| (*d).to_owned()).collect();
    for root in ["", "/", "relative/root", "/a/../b", "."] {
        assert_eq!(
            allowed_font_dirs(Some(Path::new(root))),
            only_system,
            "{root:?}"
        );
    }
    assert_eq!(allowed_font_dirs(None), only_system);
    let with_slash = allowed_font_dirs(Some(Path::new("/nonexistent/RuntimeRoot/")));
    // The root as written, with each allowed folder below it, in the allowed list's order.
    let below: Vec<&str> = with_slash[ALLOWED_FONT_DIRS.len()..]
        .iter()
        .map(String::as_str)
        .collect();
    assert_eq!(
        below,
        [
            "/nonexistent/RuntimeRoot/System/Library/Fonts",
            "/nonexistent/RuntimeRoot/System/Library/PrivateFrameworks/FontServices.framework",
        ]
    );
}

#[test]
fn a_resolved_root_is_listed_once() {
    let Some((_dir, root, _font)) = runtime_root_with_font() else {
        return;
    };
    let resolved = std::fs::canonicalize(&root).expect("the root exists");
    assert_eq!(
        allowed_font_dirs(Some(&resolved)).len(),
        2 * ALLOWED_FONT_DIRS.len()
    );
}

#[test]
fn a_plain_root_is_utf8_absolute_and_normal() {
    for (root, plain) in [
        ("/", false),
        ("", false),
        ("relative", false),
        ("/a/../b", false),
        ("/a", true),
        ("/a b/RuntimeRoot", true),
    ] {
        assert_eq!(is_plain_root(Path::new(root)), plain, "{root:?}");
    }
    let not_utf8 = Path::new(OsStr::from_bytes(b"/\xff/RuntimeRoot"));
    assert!(!is_plain_root(not_utf8));
    assert_eq!(
        allowed_font_dirs(Some(not_utf8)),
        allowed_font_dirs(None),
        "a root that is not UTF-8 adds nothing"
    );
}

#[test]
fn the_first_plain_root_in_the_environment_wins() {
    let env = |first: Option<&'static str>, second: Option<&'static str>| {
        move |name: &str| match name {
            "SIMULATOR_ROOT" => first.map(OsString::from),
            "IPHONE_SIMULATOR_ROOT" => second.map(OsString::from),
            _ => None,
        }
    };
    let root = |lookup| root_from_environment(lookup);
    assert_eq!(root(env(Some("/a"), Some("/b"))), Some(PathBuf::from("/a")));
    assert_eq!(root(env(None, Some("/b"))), Some(PathBuf::from("/b")));
    assert_eq!(root(env(None, None)), None);
    // A first name whose value is not a plain root is passed over, not trusted and not final.
    assert_eq!(
        root(env(Some("/a/../x"), Some("/b"))),
        Some(PathBuf::from("/b"))
    );
    assert_eq!(root(env(Some("relative"), None)), None);
}

#[test]
fn a_real_simulator_entry_passes_every_entry_rule() {
    let path = format!("{SIM_ROOT}/System/Library/Fonts/CoreUI/SFUI.ttf");
    assert!(path.len() < MAX_FONT_PATH_BYTES);
    let name = b".SFUI-Regular";
    let mut primary = entry(path.as_bytes(), FONT_PRIMARY);
    primary.postscript_name = name.as_ptr();
    primary.postscript_name_len = name.len();
    let entries = read(&[primary]).expect("a spaced path and a dotted name decode");
    let with_root = allowed_font_dirs(Some(Path::new(SIM_ROOT)));
    // The file is not on this machine: the entry gets past every check and fails at the open.
    assert_eq!(
        collection_in(&entries, &with_root, "").err(),
        Some(FontRefusal::Unreadable)
    );
    assert_eq!(
        collection_in(&entries, &allowed_font_dirs(None), "").err(),
        Some(FontRefusal::BadEntry)
    );
}

#[cfg(not(target_env = "sim"))]
#[test]
fn a_device_build_ignores_the_simulator_root() {
    let lookup = |_: &str| Some(OsString::from(SIM_ROOT));
    assert_eq!(simulator_root(lookup), None);
}

/// Runs only for the simulator targets, so it has not run: no simulator runtime is installed, and
/// the host tests cannot compile it in. `the_first_plain_root_in_the_environment_wins` holds the
/// order and the filter on the Mac; this one holds that a simulator build calls them.
#[cfg(target_env = "sim")]
#[test]
fn a_simulator_build_reads_the_environment() {
    let both = |name: &str| Some(OsString::from(format!("/{name}")));
    assert_eq!(simulator_root(both), Some(PathBuf::from("/SIMULATOR_ROOT")));
    let second = |name: &str| (name == "IPHONE_SIMULATOR_ROOT").then(|| OsString::from(SIM_ROOT));
    assert_eq!(simulator_root(second), Some(PathBuf::from(SIM_ROOT)));
    assert_eq!(simulator_root(|_| None), None);
}

/// The system files of the chain tests, with the PostScript names CoreText gives their faces.
const HIRAGINO: &str = "/System/Library/Fonts/ヒラギノ角ゴシック W4.ttc";
const HIRAGINO_NAME: &str = ".HiraKakuInterface-W4";
const EMOJI: &str = "/System/Library/Fonts/Apple Color Emoji.ttc";
const EMOJI_NAME: &str = ".AppleColorEmojiUI";
const PINGFANG: &str =
    "/System/Library/PrivateFrameworks/FontServices.framework/Resources/Reserved/PingFangUI.ttc";

/// Whether `path` is on this Mac; a test that needs it prints a fixed line and returns when not.
fn file_present(path: &str) -> bool {
    let present = Path::new(path).exists();
    if !present {
        eprintln!("skipped: a system font file is absent");
    }
    present
}

fn named(path: &str, name: &str, kind: i32) -> FontEntry {
    named_entry(path.as_bytes(), name.as_bytes(), kind)
}

/// `dir` as the folder list of a mapping: as written and with its links resolved, since the
/// temporary folder is below `/var`, a link.
fn folders_of(dir: &TempDir) -> Vec<String> {
    let written = dir.0.to_str().expect("utf-8 temp path").to_owned();
    let resolved = std::fs::canonicalize(&dir.0).expect("the folder exists");
    vec![written, resolved.to_str().expect("utf-8").to_owned()]
}

#[test]
fn each_probe_code_has_its_tag() {
    for (code, tag) in [
        (FONT_PRIMARY, None),
        (FONT_FALLBACK, None),
        (FONT_PROBE_JAPANESE, Some("ja")),
        (FONT_PROBE_CHINESE_SIMPLIFIED, Some("zh-Hans")),
        (FONT_PROBE_CHINESE_TRADITIONAL, Some("zh-Hant")),
        (FONT_PROBE_CHINESE_HONG_KONG, Some("zh-Hant-HK")),
        (FONT_PROBE_KOREAN, Some("ko")),
        (FONT_PROBE_THAI, Some("th-Thai")),
        (FONT_PROBE_DEVANAGARI, Some("hi-Deva")),
        (FONT_PROBE_EMOJI, Some("und-Zsye")),
    ] {
        assert_eq!(probe_tag(code), tag, "code {code}");
    }
    for code in [10, -1, i32::MAX, i32::MIN] {
        assert_eq!(probe_tag(code), None, "code {code}");
    }
}

#[test]
fn an_unknown_kind_is_refused() {
    let ok = b"/System/Library/Fonts/SFNS.ttf";
    for kind in [10, -1, i32::MAX, i32::MIN] {
        let mut bad = entry(ok, FONT_FALLBACK);
        bad.kind = kind;
        let refused = read(&[entry(ok, FONT_PRIMARY), bad]).err();
        assert_eq!(refused, Some(FontRefusal::BadEntry), "kind {kind}");
    }
    // The closed set: every code up to the emoji probe decodes.
    for kind in FONT_FALLBACK..=FONT_PROBE_EMOJI {
        let mut fine = entry(ok, FONT_FALLBACK);
        fine.kind = kind;
        assert!(
            read(&[entry(ok, FONT_PRIMARY), fine]).is_ok(),
            "kind {kind}"
        );
    }
}

#[test]
fn fallbacks_join_the_chain() {
    if !system_font_present() || !file_present(HIRAGINO) || !file_present(EMOJI) {
        return;
    }
    let entries = read(&[
        entry(SYSTEM_FONT.as_bytes(), FONT_PRIMARY),
        named(HIRAGINO, HIRAGINO_NAME, FONT_FALLBACK),
        named(EMOJI, EMOJI_NAME, FONT_PROBE_EMOJI),
        named(HIRAGINO, HIRAGINO_NAME, FONT_PROBE_JAPANESE),
    ])
    .expect("decodes");
    let built = collection(&entries, "ja-JP").expect("the chain builds");
    assert_eq!((built.faces, built.skipped), (1, 0));
    // Two files, three fallback entries: the Japanese probe repeats the cascade's Hiragino.
    assert_eq!(built.chain, 2);
    assert!(built.worker, "the fallbacks are read on the worker");
    let alone = read(&[entry(SYSTEM_FONT.as_bytes(), FONT_PRIMARY)]).expect("decodes");
    assert_eq!(collection(&alone, "").expect("builds").chain, 0);
}

#[test]
fn a_fallback_outside_the_folders_is_skipped() {
    if !system_font_present() || !file_present(HIRAGINO) {
        return;
    }
    let primary = entry(SYSTEM_FONT.as_bytes(), FONT_PRIMARY);
    let outside = named("/Library/Fonts/x.ttf", HIRAGINO_NAME, FONT_PROBE_JAPANESE);
    let dotted = named(
        "/System/Library/Fonts/../Fonts/x.ttf",
        HIRAGINO_NAME,
        FONT_FALLBACK,
    );
    let inside = named(HIRAGINO, HIRAGINO_NAME, FONT_FALLBACK);
    let entries = read(&[primary, outside, dotted, inside]).expect("decodes");
    let built = collection(&entries, "").expect("a skipped fallback does not refuse");
    assert_eq!((built.skipped, built.chain), (2, 1));
}

/// A file of the `Supplemental` folder, which CoreText's cascade gives a native Mac process
/// (read on macOS 27, 2026-12-14).
const SUPPLEMENTAL: &str = "/System/Library/Fonts/Supplemental/Kokonor.ttf";

#[test]
fn a_supplemental_fallback_joins_the_chain() {
    if !system_font_present() || !file_present(SUPPLEMENTAL) {
        return;
    }
    let primary = entry(SYSTEM_FONT.as_bytes(), FONT_PRIMARY);
    let supplemental = named(SUPPLEMENTAL, "Kokonor", FONT_FALLBACK);
    let entries = read(&[primary, supplemental]).expect("decodes");
    let built = collection(&entries, "").expect("the collection builds");
    assert_eq!((built.skipped, built.chain), (0, 1));
    assert!(open_mapped_font(SUPPLEMENTAL, &allowed_font_dirs(None)).is_some());
}

#[test]
fn the_framework_folder_passes_both_checks() {
    if !file_present(PINGFANG) {
        return;
    }
    assert!(
        checked_path(PINGFANG, ALLOWED_FONT_DIRS).is_some(),
        "as given"
    );
    let resolved = std::fs::canonicalize(PINGFANG).expect("the file resolves");
    let resolved = resolved.to_str().expect("utf-8");
    assert_ne!(resolved, PINGFANG, "the framework's Resources is a link");
    assert!(
        checked_path(resolved, ALLOWED_FONT_DIRS).is_some(),
        "resolved"
    );
    let mapped = open_mapped_font(PINGFANG, &allowed_font_dirs(None)).expect("PingFang maps");
    assert!(mapped.as_ref().len() as u64 <= MAX_MAPPED_FONT_BYTES);
}

#[test]
fn a_link_out_of_a_folder_is_refused() {
    let dir = TempDir::new();
    let folders = folders_of(&dir);
    let link = dir.0.join("out.ttf");
    std::os::unix::fs::symlink("/etc/hosts", &link).expect("symlink");
    let link = link.to_str().expect("utf-8 temp path");
    assert!(
        checked_path(link, &[&folders[0]]).is_some(),
        "inside as given"
    );
    assert!(
        open_mapped_font(link, &folders).is_none(),
        "the resolved path is outside"
    );
}

#[test]
fn a_link_into_a_folder_is_refused() {
    let dir = TempDir::new();
    let folders = folders_of(&dir);
    let target = dir.0.join("in.ttf");
    std::fs::write(&target, [0_u8; 16]).expect("file");
    let elsewhere = TempDir::new();
    let link = elsewhere.0.join("link.ttf");
    std::os::unix::fs::symlink(&target, &link).expect("symlink");
    let link = link.to_str().expect("utf-8 temp path");
    assert!(
        checked_path(link, &[&folders[0]]).is_none(),
        "outside as given"
    );
    assert!(open_mapped_font(link, &folders).is_none());
    assert!(open_mapped_font(target.to_str().expect("utf-8"), &folders).is_some());
}

#[test]
fn the_emoji_file_maps_under_the_apple_cap() {
    if !file_present(EMOJI) {
        return;
    }
    let mapped = open_mapped_font(EMOJI, &allowed_font_dirs(None)).expect("the emoji file maps");
    assert!(mapped.as_ref().len() as u64 <= MAX_MAPPED_FONT_BYTES);
    assert!(
        mapped.as_ref().len() as u64 > framebind_host::mapped_file::MAX_FONT_BYTES,
        "Android's cap would refuse it"
    );
}

#[test]
fn a_file_over_the_cap_is_missing() {
    let dir = TempDir::new();
    let folders = folders_of(&dir);
    for (name, extra, maps) in [("at.ttf", 0, true), ("over.ttf", 1, false)] {
        let path = dir.0.join(name);
        let file = std::fs::File::create(&path).expect("file");
        file.set_len(MAX_MAPPED_FONT_BYTES + extra)
            .expect("a sparse file");
        let opened = open_mapped_font(path.to_str().expect("utf-8"), &folders);
        assert_eq!(opened.is_some(), maps, "{name}");
    }
}
