//! `framebind_host.h` and the exports of `src/ffi/mod.rs` list the same functions, and the
//! header's version and codes are the crate's. Both files are read as text, so the test builds
//! and runs on any host.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use framebind_apple::{
    ABI_VERSION, MAX_DISPLAY_SCALE, MAX_FONT_ENTRIES, MAX_SURFACE_SIDE_PX, MIN_DISPLAY_SCALE, codes,
};
use framebind_host::utf16::MAX_TEXT_UNITS;

fn header_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apple/FramebindHost/Sources/FramebindHostFFI/include/framebind_host.h")
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|_| panic!("a repository file is readable"))
}

/// `source` without its `/* */` and `//` comments.
fn without_comments(source: &str) -> String {
    let mut out = String::new();
    let mut rest = source;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        let end = rest[start..]
            .find("*/")
            .map_or(rest.len(), |e| start + e + 2);
        rest = &rest[end..];
    }
    out.push_str(rest);
    out.lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_ffi_name(name: &str) -> bool {
    let tail = |prefix: &str| {
        name.strip_prefix(prefix)
            .is_some_and(|rest| !rest.is_empty())
    };
    tail("framebind_host_")
        || tail("framebind_plugin_")
        || (name.starts_with("framebind_") && name.ends_with("_free"))
}

/// The function names the header declares: an identifier of the ffi families followed by `(`.
fn declared_names(header: &str) -> BTreeSet<String> {
    let text = without_comments(header);
    let bytes = text.as_bytes();
    let mut names = BTreeSet::new();
    let mut at = 0;
    while at < bytes.len() {
        if !(bytes[at].is_ascii_alphabetic() || bytes[at] == b'_') {
            at += 1;
            continue;
        }
        let start = at;
        while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
            at += 1;
        }
        let name = &text[start..at];
        let next = text[at..].trim_start().chars().next();
        if is_ffi_name(name) && next == Some('(') {
            names.insert(name.to_owned());
        }
    }
    names
}

/// The names of `pub extern "C" fn` and `pub unsafe extern "C" fn` in `source`.
fn exported_names(source: &str) -> BTreeSet<String> {
    source
        .lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("pub ")?;
            let rest = rest.strip_prefix("unsafe ").unwrap_or(rest);
            let rest = rest.strip_prefix("extern \"C\" fn ")?;
            Some(rest.split('(').next()?.trim().to_owned())
        })
        .collect()
}

fn only_in<'a>(left: &'a BTreeSet<String>, right: &BTreeSet<String>) -> Vec<&'a String> {
    left.iter().filter(|name| !right.contains(*name)).collect()
}

#[test]
fn header_and_exports_list_the_same_names() {
    let declared = declared_names(&read(&header_path()));
    let ffi = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ffi/mod.rs");
    let exported = exported_names(&read(&ffi));
    assert!(!declared.is_empty(), "the header declares functions");
    assert!(
        declared.contains("framebind_host_create"),
        "the scan finds a function it must find"
    );
    let header_only = only_in(&declared, &exported);
    let rust_only = only_in(&exported, &declared);
    assert!(
        header_only.is_empty(),
        "declared, not exported: {header_only:?}"
    );
    assert!(
        rust_only.is_empty(),
        "exported, not declared: {rust_only:?}"
    );
}

/// The text after `#define <name>` in the header.
fn defined_text(header: &str, name: &str) -> String {
    let text = without_comments(header);
    let value = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix("#define "))
        .filter_map(|rest| rest.trim().strip_prefix(name))
        .find(|rest| rest.starts_with(char::is_whitespace))
        .unwrap_or_else(|| panic!("the header defines {name}"));
    value.trim().to_owned()
}

/// The value of `#define <name> <integer>` in the header.
fn defined(header: &str, name: &str) -> i64 {
    defined_text(header, name)
        .parse()
        .unwrap_or_else(|_| panic!("{name} is a number"))
}

/// One function as a list: its return type and each parameter as `(name, type)`, the types
/// written as Rust writes them, with no spaces.
type Signature = (String, Vec<(String, String)>);

/// The Rust type a C type of the header stands for.
fn rust_type_of(c_type: &str) -> String {
    let squeezed: String = c_type.split_whitespace().collect();
    match squeezed.as_str() {
        "framebind_host_t" | "int64_t" => "i64",
        "int32_t" => "i32",
        "uint32_t" => "u32",
        "uint64_t" => "u64",
        "float" => "f32",
        "double" => "f64",
        "bool" => "bool",
        "size_t" => "usize",
        "void*" => "*mutc_void",
        "constuint8_t*" => "*constu8",
        "uint16_t*" => "*mutu16",
        "constuint16_t*" => "*constu16",
        "FramebindRequest*" => "*mutWireRequest",
        "FramebindEditorInfo*" => "*mutWireEditorInfo",
        "FramebindRect*" => "*mutWireRect",
        "constFramebindFontEntry*" => "*constFontEntry",
        "framebind_log_fn" => "Option<LogFn>",
        "framebind_wake_fn" => "Option<WakeFn>",
        "framebind_accessibility_hook_fn" => "Option<AccessibilityHookFn>",
        "void" => "",
        other => panic!("the header uses a type this test does not know: {other}"),
    }
    .to_owned()
}

/// The text between the parenthesis that starts at `open` and its closing one.
fn inside_parentheses(text: &str, open: usize) -> &str {
    let mut depth = 0;
    for (at, c) in text[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return &text[open + 1..open + at];
                }
            }
            _ => {}
        }
    }
    panic!("the parenthesis closes");
}

/// The signature the header declares for `name`: the return type is what stands before the name
/// on its line, and each parameter is `type name`.
fn header_signature(header: &str, name: &str) -> Signature {
    let text = without_comments(header);
    let call = format!("{name}(");
    let at = text
        .find(&call)
        .unwrap_or_else(|| panic!("the header declares {name}"));
    let line_start = text[..at].rfind('\n').map_or(0, |n| n + 1);
    let ret = rust_type_of(text[line_start..at].trim());
    let params = inside_parentheses(&text, at + name.len());
    if params.trim() == "void" {
        return (ret, Vec::new());
    }
    let params = params
        .split(',')
        .map(|param| {
            let param = param.trim();
            let split = param
                .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .map_or(0, |n| n + 1);
            let (c_type, param_name) = param.split_at(split);
            (param_name.to_owned(), rust_type_of(c_type))
        })
        .collect();
    (ret, params)
}

/// The signature the Rust export `name` has in `source`.
fn exported_signature(source: &str, name: &str) -> Signature {
    let call = format!("fn {name}(");
    let at = source
        .find(&call)
        .unwrap_or_else(|| panic!("the crate exports {name}"));
    let open = at + call.len() - 1;
    let params = inside_parentheses(source, open);
    let after = &source[open + params.len() + 2..];
    let ret = after
        .trim_start()
        .strip_prefix("->")
        .map(|rest| {
            rest.split('{')
                .next()
                .unwrap_or("")
                .split_whitespace()
                .collect::<String>()
        })
        .unwrap_or_default();
    let params = params
        .split(',')
        .filter(|param| !param.trim().is_empty())
        .map(|param| {
            let (param_name, ty) = param
                .split_once(':')
                .unwrap_or_else(|| panic!("a typed parameter"));
            (
                param_name.trim().to_owned(),
                ty.split_whitespace().collect::<String>(),
            )
        })
        .collect();
    (ret, params)
}

#[test]
fn header_and_exports_have_the_same_parameters() {
    let header = read(&header_path());
    let ffi = read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ffi/mod.rs"));
    let names = declared_names(&header);
    for name in &names {
        assert_eq!(
            header_signature(&header, name),
            exported_signature(&ffi, name),
            "{name}: parameter names and types, in order"
        );
    }
    // The new exports are in the list the loop walked.
    for name in [
        "framebind_host_touch",
        "framebind_host_next_deadline_ns",
        "framebind_host_set_wake",
        "framebind_host_ime_replace",
        "framebind_host_deliver",
        "framebind_host_accessibility_attach",
        "framebind_host_accessibility_appear",
        "framebind_host_accessibility_elements",
        "framebind_host_accessibility_hit_test",
        "framebind_host_accessibility_focused",
        "framebind_host_accessibility_flush",
        "framebind_host_accessibility_report",
        "framebind_host_secondary_click",
        "framebind_host_menu_enabled",
        "framebind_host_create_lab",
        "framebind_host_lab_tick",
        "framebind_host_set_captured",
    ] {
        assert!(names.contains(name), "{name} is declared");
    }
}

#[test]
fn a_swapped_or_retyped_parameter_is_seen() {
    let header = "bool framebind_host_touch(framebind_host_t host, int32_t phase, int32_t id);\n";
    let wanted = header_signature(header, "framebind_host_touch");
    assert_eq!(wanted.0, "bool");
    let swapped =
        "pub extern \"C\" fn framebind_host_touch(host: i64, id: i32, phase: i32) -> bool {}";
    assert_ne!(wanted, exported_signature(swapped, "framebind_host_touch"));
    let retyped =
        "pub extern \"C\" fn framebind_host_touch(host: i64, phase: i32, id: u32) -> bool {}";
    assert_ne!(wanted, exported_signature(retyped, "framebind_host_touch"));
    let same =
        "pub extern \"C\" fn framebind_host_touch(host: i64, phase: i32, id: i32) -> bool {}";
    assert_eq!(wanted, exported_signature(same, "framebind_host_touch"));
}

#[test]
fn header_version_matches_abi_version() {
    let header = read(&header_path());
    assert_eq!(
        defined(&header, "FRAMEBIND_HOST_ABI_VERSION"),
        i64::from(ABI_VERSION)
    );
}

#[test]
fn header_codes_match_the_rust_codes() {
    let header = read(&header_path());
    for (name, value) in [
        (
            "FRAMEBIND_COVER_EVENT_INACTIVE",
            codes::COVER_EVENT_INACTIVE,
        ),
        (
            "FRAMEBIND_COVER_EVENT_BACKGROUND",
            codes::COVER_EVENT_BACKGROUND,
        ),
        ("FRAMEBIND_COVER_EVENT_ACTIVE", codes::COVER_EVENT_ACTIVE),
        ("FRAMEBIND_COVER_EVENT_FRAME", codes::COVER_EVENT_FRAME),
        ("FRAMEBIND_COVER_UP", codes::COVER_UP),
        ("FRAMEBIND_COVER_ATTACH", codes::COVER_ATTACH),
        ("FRAMEBIND_COVER_CAPTURED", codes::COVER_CAPTURED),
        ("FRAMEBIND_FONT_PRIMARY", codes::FONT_PRIMARY),
        ("FRAMEBIND_FONT_FALLBACK", codes::FONT_FALLBACK),
        ("FRAMEBIND_FONT_PROBE_JAPANESE", codes::FONT_PROBE_JAPANESE),
        (
            "FRAMEBIND_FONT_PROBE_CHINESE_SIMPLIFIED",
            codes::FONT_PROBE_CHINESE_SIMPLIFIED,
        ),
        (
            "FRAMEBIND_FONT_PROBE_CHINESE_TRADITIONAL",
            codes::FONT_PROBE_CHINESE_TRADITIONAL,
        ),
        (
            "FRAMEBIND_FONT_PROBE_CHINESE_HONG_KONG",
            codes::FONT_PROBE_CHINESE_HONG_KONG,
        ),
        ("FRAMEBIND_FONT_PROBE_KOREAN", codes::FONT_PROBE_KOREAN),
        ("FRAMEBIND_FONT_PROBE_THAI", codes::FONT_PROBE_THAI),
        (
            "FRAMEBIND_FONT_PROBE_DEVANAGARI",
            codes::FONT_PROBE_DEVANAGARI,
        ),
        ("FRAMEBIND_FONT_PROBE_EMOJI", codes::FONT_PROBE_EMOJI),
        ("FRAMEBIND_LOG_INFO", codes::LOG_INFO),
        ("FRAMEBIND_LOG_ERROR", codes::LOG_ERROR),
        ("FRAMEBIND_TOUCH_BEGAN", codes::TOUCH_BEGAN),
        ("FRAMEBIND_TOUCH_MOVED", codes::TOUCH_MOVED),
        ("FRAMEBIND_TOUCH_ENDED", codes::TOUCH_ENDED),
        ("FRAMEBIND_POINTER_TOUCH", codes::POINTER_TOUCH),
        ("FRAMEBIND_POINTER_PEN", codes::POINTER_PEN),
        ("FRAMEBIND_POINTER_MOUSE", codes::POINTER_MOUSE),
        ("FRAMEBIND_SCROLL_STEP", codes::SCROLL_STEP),
        ("FRAMEBIND_SCROLL_BEGIN", codes::SCROLL_BEGIN),
        ("FRAMEBIND_SCROLL_UPDATE", codes::SCROLL_UPDATE),
        ("FRAMEBIND_SCROLL_END", codes::SCROLL_END),
        ("FRAMEBIND_SCROLL_CANCEL", codes::SCROLL_CANCEL),
        ("FRAMEBIND_SCROLL_TOUCH_DOWN", codes::SCROLL_TOUCH_DOWN),
        ("FRAMEBIND_BACK_STARTED", codes::BACK_STARTED),
        ("FRAMEBIND_BACK_PROGRESS", codes::BACK_PROGRESS),
        ("FRAMEBIND_BACK_CANCELLED", codes::BACK_CANCELLED),
        ("FRAMEBIND_BACK_INVOKED", codes::BACK_INVOKED),
        ("FRAMEBIND_EDGE_LEFT", codes::EDGE_LEFT),
        ("FRAMEBIND_EDGE_RIGHT", codes::EDGE_RIGHT),
        ("FRAMEBIND_EDGE_NONE", codes::EDGE_NONE),
        ("FRAMEBIND_SWIPE_BEGIN", codes::SWIPE_BEGIN),
        ("FRAMEBIND_SWIPE_MOVE", codes::SWIPE_MOVE),
        ("FRAMEBIND_SWIPE_END", codes::SWIPE_END),
        ("FRAMEBIND_SWIPE_CANCEL", codes::SWIPE_CANCEL),
        ("FRAMEBIND_KEY_CHARACTER", codes::KEY_CHARACTER),
        ("FRAMEBIND_KEY_BACKSPACE", codes::KEY_BACKSPACE),
        ("FRAMEBIND_KEY_DELETE", codes::KEY_DELETE),
        ("FRAMEBIND_KEY_ENTER", codes::KEY_ENTER),
        ("FRAMEBIND_KEY_TAB", codes::KEY_TAB),
        ("FRAMEBIND_KEY_ESCAPE", codes::KEY_ESCAPE),
        ("FRAMEBIND_KEY_LEFT", codes::KEY_LEFT),
        ("FRAMEBIND_KEY_RIGHT", codes::KEY_RIGHT),
        ("FRAMEBIND_KEY_UP", codes::KEY_UP),
        ("FRAMEBIND_KEY_DOWN", codes::KEY_DOWN),
        ("FRAMEBIND_KEY_HOME", codes::KEY_HOME),
        ("FRAMEBIND_KEY_END", codes::KEY_END),
        ("FRAMEBIND_KEY_CONTEXT_MENU", codes::KEY_CONTEXT_MENU),
        ("FRAMEBIND_KEY_PAGE_UP", codes::KEY_PAGE_UP),
        ("FRAMEBIND_KEY_PAGE_DOWN", codes::KEY_PAGE_DOWN),
        ("FRAMEBIND_MOD_SHIFT", codes::MOD_SHIFT),
        ("FRAMEBIND_MOD_CONTROL", codes::MOD_CONTROL),
        ("FRAMEBIND_MOD_OPTION", codes::MOD_OPTION),
        ("FRAMEBIND_MOD_COMMAND", codes::MOD_COMMAND),
        ("FRAMEBIND_KEY_HANDLED", codes::KEY_HANDLED),
        ("FRAMEBIND_KEY_FRAME", codes::KEY_FRAME),
        ("FRAMEBIND_REQUEST_START_INPUT", codes::REQUEST_START_INPUT),
        (
            "FRAMEBIND_REQUEST_HIDE_KEYBOARD",
            codes::REQUEST_HIDE_KEYBOARD,
        ),
        (
            "FRAMEBIND_REQUEST_SELECTION_CHANGED",
            codes::REQUEST_SELECTION_CHANGED,
        ),
        ("FRAMEBIND_REQUEST_COPY", codes::REQUEST_COPY),
        (
            "FRAMEBIND_REQUEST_CLEAR_CLIPBOARD",
            codes::REQUEST_CLEAR_CLIPBOARD,
        ),
        ("FRAMEBIND_REQUEST_PASTE", codes::REQUEST_PASTE),
        (
            "FRAMEBIND_REQUEST_SHOW_KEYBOARD",
            codes::REQUEST_SHOW_KEYBOARD,
        ),
        (
            "FRAMEBIND_REQUEST_RESTART_INPUT",
            codes::REQUEST_RESTART_INPUT,
        ),
        ("FRAMEBIND_REQUEST_OPEN_URL", codes::REQUEST_OPEN_URL),
        ("FRAMEBIND_REQUEST_SHARE_TEXT", codes::REQUEST_SHARE_TEXT),
        ("FRAMEBIND_REQUEST_HAPTIC", codes::REQUEST_HAPTIC),
        (
            "FRAMEBIND_REQUEST_OPEN_APP_SETTINGS",
            codes::REQUEST_OPEN_APP_SETTINGS,
        ),
        ("FRAMEBIND_KEYBOARD_DEFAULT", codes::KEYBOARD_DEFAULT),
        ("FRAMEBIND_KEYBOARD_EMAIL", codes::KEYBOARD_EMAIL),
        ("FRAMEBIND_KEYBOARD_URL", codes::KEYBOARD_URL),
        ("FRAMEBIND_KEYBOARD_NUMBERS", codes::KEYBOARD_NUMBERS),
        ("FRAMEBIND_KEYBOARD_ASCII", codes::KEYBOARD_ASCII),
        ("FRAMEBIND_RETURN_DEFAULT", codes::RETURN_DEFAULT),
        ("FRAMEBIND_RETURN_DONE", codes::RETURN_DONE),
        ("FRAMEBIND_RETURN_NEXT", codes::RETURN_NEXT),
        ("FRAMEBIND_RETURN_GO", codes::RETURN_GO),
        ("FRAMEBIND_RETURN_SEARCH", codes::RETURN_SEARCH),
        ("FRAMEBIND_RETURN_SEND", codes::RETURN_SEND),
        ("FRAMEBIND_CAPITALIZE_NONE", codes::CAPITALIZE_NONE),
        (
            "FRAMEBIND_CAPITALIZE_SENTENCES",
            codes::CAPITALIZE_SENTENCES,
        ),
        ("FRAMEBIND_CAPITALIZE_WORDS", codes::CAPITALIZE_WORDS),
        ("FRAMEBIND_EDIT_COMMIT", codes::EDIT_COMMIT),
        ("FRAMEBIND_EDIT_COMPOSE", codes::EDIT_COMPOSE),
        (
            "FRAMEBIND_EDIT_FINISH_COMPOSING",
            codes::EDIT_FINISH_COMPOSING,
        ),
        ("FRAMEBIND_EDIT_SET_SELECTION", codes::EDIT_SET_SELECTION),
        ("FRAMEBIND_EDIT_BEGIN_BATCH", codes::EDIT_BEGIN_BATCH),
        ("FRAMEBIND_EDIT_END_BATCH", codes::EDIT_END_BATCH),
        ("FRAMEBIND_EDIT_ACTION", codes::EDIT_ACTION),
        ("FRAMEBIND_EDIT_MENU", codes::EDIT_MENU),
        ("FRAMEBIND_EDIT_RESET", codes::EDIT_RESET),
        ("FRAMEBIND_MENU_CUT", codes::MENU_CUT),
        ("FRAMEBIND_MENU_COPY", codes::MENU_COPY),
        ("FRAMEBIND_MENU_PASTE", codes::MENU_PASTE),
        ("FRAMEBIND_MENU_SELECT_ALL", codes::MENU_SELECT_ALL),
        ("FRAMEBIND_DEVICE_OTHER", codes::DEVICE_OTHER),
        ("FRAMEBIND_DEVICE_IPHONE", codes::DEVICE_IPHONE),
        ("FRAMEBIND_LAB_OFF", codes::LAB_OFF),
        ("FRAMEBIND_LAB_REST", codes::LAB_REST),
        ("FRAMEBIND_LAB_FRAME", codes::LAB_FRAME),
        ("FRAMEBIND_DENSITY_TOUCH", codes::DENSITY_TOUCH),
        ("FRAMEBIND_DENSITY_COMPACT", codes::DENSITY_COMPACT),
        ("FRAMEBIND_CURSOR_DEFAULT", codes::CURSOR_DEFAULT),
        ("FRAMEBIND_CURSOR_TEXT", codes::CURSOR_TEXT),
        ("FRAMEBIND_CURSOR_POINTER", codes::CURSOR_POINTER),
        (
            "FRAMEBIND_CURSOR_RESIZE_HORIZONTAL",
            codes::CURSOR_RESIZE_HORIZONTAL,
        ),
        (
            "FRAMEBIND_CURSOR_RESIZE_VERTICAL",
            codes::CURSOR_RESIZE_VERTICAL,
        ),
        ("FRAMEBIND_CURSOR_NOT_ALLOWED", codes::CURSOR_NOT_ALLOWED),
    ] {
        assert_eq!(defined(&header, name), i64::from(value), "{name}");
    }
    for (name, value) in [
        ("FRAMEBIND_CONTENT_NONE", codes::CONTENT_NONE),
        ("FRAMEBIND_CONTENT_USERNAME", codes::CONTENT_USERNAME),
        ("FRAMEBIND_CONTENT_PASSWORD", codes::CONTENT_PASSWORD),
        (
            "FRAMEBIND_CONTENT_NEW_PASSWORD",
            codes::CONTENT_NEW_PASSWORD,
        ),
        (
            "FRAMEBIND_CONTENT_ONE_TIME_CODE",
            codes::CONTENT_ONE_TIME_CODE,
        ),
        ("FRAMEBIND_CONTENT_EMAIL", codes::CONTENT_EMAIL),
        ("FRAMEBIND_CONTENT_NAME", codes::CONTENT_NAME),
        ("FRAMEBIND_CONTENT_GIVEN_NAME", codes::CONTENT_GIVEN_NAME),
        ("FRAMEBIND_CONTENT_FAMILY_NAME", codes::CONTENT_FAMILY_NAME),
        ("FRAMEBIND_CONTENT_PHONE", codes::CONTENT_PHONE),
        (
            "FRAMEBIND_CONTENT_STREET_ADDRESS",
            codes::CONTENT_STREET_ADDRESS,
        ),
        ("FRAMEBIND_CONTENT_CITY", codes::CONTENT_CITY),
        ("FRAMEBIND_CONTENT_POSTAL_CODE", codes::CONTENT_POSTAL_CODE),
        ("FRAMEBIND_CONTENT_COUNTRY", codes::CONTENT_COUNTRY),
    ] {
        assert_eq!(defined(&header, name), i64::from(value), "{name}");
    }
    // A haptic's kind travels in the request's first number, an `int64_t`.
    for (name, value) in [
        ("FRAMEBIND_HAPTIC_TAP", codes::HAPTIC_TAP),
        ("FRAMEBIND_HAPTIC_LONG_PRESS", codes::HAPTIC_LONG_PRESS),
        ("FRAMEBIND_HAPTIC_SELECTION", codes::HAPTIC_SELECTION),
        ("FRAMEBIND_HAPTIC_TOGGLE_ON", codes::HAPTIC_TOGGLE_ON),
        ("FRAMEBIND_HAPTIC_TOGGLE_OFF", codes::HAPTIC_TOGGLE_OFF),
        ("FRAMEBIND_HAPTIC_CONFIRM", codes::HAPTIC_CONFIRM),
        ("FRAMEBIND_HAPTIC_REJECT", codes::HAPTIC_REJECT),
        ("FRAMEBIND_HAPTIC_THRESHOLD", codes::HAPTIC_THRESHOLD),
    ] {
        assert_eq!(defined(&header, name), value, "{name}");
    }
    // The flag bits are `uint32_t` values.
    for (name, value) in [
        (
            "FRAMEBIND_REQUEST_TRAITS_CHANGED",
            codes::REQUEST_TRAITS_CHANGED,
        ),
        ("FRAMEBIND_EDITOR_SECURE", codes::EDITOR_SECURE),
        (
            "FRAMEBIND_EDITOR_NO_SUGGESTIONS",
            codes::EDITOR_NO_SUGGESTIONS,
        ),
        ("FRAMEBIND_EDITOR_MULTILINE", codes::EDITOR_MULTILINE),
        (
            "FRAMEBIND_EDITOR_NO_WRITING_TOOLS",
            codes::EDITOR_NO_WRITING_TOOLS,
        ),
        ("FRAMEBIND_MENU_ENABLED_CUT", codes::MENU_ENABLED_CUT),
        ("FRAMEBIND_MENU_ENABLED_COPY", codes::MENU_ENABLED_COPY),
        ("FRAMEBIND_MENU_ENABLED_PASTE", codes::MENU_ENABLED_PASTE),
        (
            "FRAMEBIND_MENU_ENABLED_SELECT_ALL",
            codes::MENU_ENABLED_SELECT_ALL,
        ),
        (
            "FRAMEBIND_MENU_ENABLED_SIDEBAR",
            codes::MENU_ENABLED_SIDEBAR,
        ),
        ("FRAMEBIND_MENU_ENABLED_BACK", codes::MENU_ENABLED_BACK),
        (
            "FRAMEBIND_DISPLAY_REDUCE_TRANSPARENCY",
            codes::DISPLAY_REDUCE_TRANSPARENCY,
        ),
        (
            "FRAMEBIND_DISPLAY_INCREASE_CONTRAST",
            codes::DISPLAY_INCREASE_CONTRAST,
        ),
        (
            "FRAMEBIND_DISPLAY_POWER_SAVING",
            codes::DISPLAY_POWER_SAVING,
        ),
    ] {
        assert_eq!(defined(&header, name), i64::from(value), "{name}");
    }
    // The ten kinds are the whole closed set, and the entry struct and the version are as they
    // were: the probe codes are new values of the existing `kind` field.
    assert_eq!(codes::FONT_PROBE_EMOJI, 9);
    assert!(
        header.contains("FRAMEBIND_STATIC_ASSERT(sizeof(FramebindFontEntry) == 40"),
        "the entry stays 40 bytes"
    );
    assert!(
        header.contains("offsetof(FramebindFontEntry, kind) == 32"),
        "kind stays at byte 32"
    );
    assert_eq!(defined(&header, "FRAMEBIND_HOST_ABI_VERSION"), 1);
    assert_eq!(
        defined(&header, "FRAMEBIND_MAX_FONT_ENTRIES"),
        i64::try_from(MAX_FONT_ENTRIES).expect("a small number")
    );
}

/// The three structs the text input exports fill: their sizes and the offsets of every field are
/// asserted by the header, so a compiler that lays them out otherwise stops. `src/ime/tests.rs`
/// compares the same numbers with the Rust structs.
#[test]
fn header_asserts_the_text_input_structs() {
    let header = read(&header_path());
    let squeezed: String = header.split_whitespace().collect();
    for line in [
        "sizeof(FramebindRequest)==48",
        "offsetof(FramebindRequest,flags)==4",
        "offsetof(FramebindRequest,numbers)==8",
        "offsetof(FramebindRequest,text_units)==40",
        "sizeof(FramebindEditorInfo)==56",
        "offsetof(FramebindEditorInfo,flags)==12",
        "offsetof(FramebindEditorInfo,selection_start)==16",
        "offsetof(FramebindEditorInfo,composing_start)==32",
        "offsetof(FramebindEditorInfo,len_utf16)==48",
        "sizeof(FramebindRect)==16",
        "FRAMEBIND_ALIGNOF(FramebindRect)==4",
        "offsetof(FramebindRect,y)==4",
        "offsetof(FramebindRect,w)==8",
        "offsetof(FramebindRect,h)==12",
    ] {
        assert!(squeezed.contains(line), "the header asserts {line}");
    }
}

/// The back codes are `framebind_host`'s own (`framebind_host_back` hands them on unchanged), so
/// a number that moves there moves the header with it.
#[test]
fn back_codes_are_the_hosts_codes() {
    use framebind_host::host;
    for (ours, hosts) in [
        (codes::BACK_STARTED, host::BACK_STARTED),
        (codes::BACK_PROGRESS, host::BACK_PROGRESS),
        (codes::BACK_CANCELLED, host::BACK_CANCELLED),
        (codes::BACK_INVOKED, host::BACK_INVOKED),
        (codes::EDGE_LEFT, host::EDGE_LEFT),
        (codes::EDGE_RIGHT, host::EDGE_RIGHT),
        (codes::EDGE_NONE, host::EDGE_NONE),
    ] {
        assert_eq!(ours, hosts);
    }
}

#[test]
fn header_limits_match_the_rust_limits() {
    let header = read(&header_path());
    assert_eq!(
        defined(&header, "FRAMEBIND_MAX_SURFACE_SIDE_PX"),
        i64::from(MAX_SURFACE_SIDE_PX)
    );
    assert_eq!(
        defined(&header, "FRAMEBIND_MAX_IME_QUERY_UNITS"),
        i64::try_from(codes::MAX_IME_QUERY_UNITS).expect("a small number")
    );
    assert_eq!(
        defined(&header, "FRAMEBIND_MAX_TEXT_UNITS"),
        i64::try_from(MAX_TEXT_UNITS).expect("a small number")
    );
    for (name, value) in [
        ("FRAMEBIND_MIN_DISPLAY_SCALE", MIN_DISPLAY_SCALE),
        ("FRAMEBIND_MAX_DISPLAY_SCALE", MAX_DISPLAY_SCALE),
    ] {
        let text = defined_text(&header, name);
        let read: f32 = text
            .parse()
            .unwrap_or_else(|_| panic!("{name} is a number"));
        assert!((read - value).abs() < f32::EPSILON, "{name}");
    }
}

#[test]
fn every_export_carries_no_mangle() {
    let ffi = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ffi/mod.rs");
    let source = read(&ffi);
    let lines: Vec<&str> = source.lines().collect();
    let mut seen = 0;
    for (at, line) in lines.iter().enumerate() {
        if exported_names(line).is_empty() {
            continue;
        }
        seen += 1;
        assert!(
            at > 0 && lines[at - 1].trim() == "#[unsafe(no_mangle)]",
            "export on line {} has no #[unsafe(no_mangle)] above it",
            at + 1
        );
    }
    assert!(seen > 0, "the scan finds the exports");
}

#[test]
fn the_module_map_names_the_header() {
    let map = read(
        &header_path()
            .parent()
            .expect("the header has a folder")
            .join("module.modulemap"),
    );
    assert!(map.contains("module FramebindHostFFI"));
    assert!(map.contains("header \"framebind_host.h\""));
}

#[test]
fn the_scan_sees_a_name_on_one_side_only() {
    let header = "uint32_t framebind_host_abi_version(void);\n\
                  /* framebind_host_in_a_comment(void) */\n\
                  void framebind_text_free(void *p);\n\
                  typedef void (*framebind_log_fn)(int);\n\
                  typedef int64_t framebind_host_t;\n";
    let names = declared_names(header);
    let expected: BTreeSet<String> = ["framebind_host_abi_version", "framebind_text_free"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    assert_eq!(names, expected);
    let source = "pub extern \"C\" fn a(x: u8) {}\n\
                  pub unsafe extern \"C\" fn framebind_host_b(x: u8) {}\n\
                  /// pub extern \"C\" fn framebind_host_c()\n\
                  extern \"C\" fn framebind_host_d() {}\n";
    let exported: BTreeSet<String> = ["a", "framebind_host_b"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    assert_eq!(exported_names(source), exported);
}
