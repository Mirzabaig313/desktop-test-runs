//! The code lists and limits that Rust and Kotlin keep by hand on both sides of JNI, each
//! compared with its Kotlin twin as written in the Kotlin source. The Kotlin test
//! `JniTwinsTest` reads this side's sources the same way, so a value changed on one side only
//! fails a test on both. Where the twins' names differ, each test lists the pairs. The request
//! and back codes have one shared list instead (`request_codes.rs`).

use crate::host::Host;
use crate::host::autofill::{
    FIELD_FOCUSED, FIELD_HEIGHT, FIELD_HINT, FIELD_ID, FIELD_INPUT_TYPE, FIELD_INTS, FIELD_LEFT,
    FIELD_TOP, FIELD_WIDTH, MAX_AUTOFILL_FIELDS, MAX_FIELD_INTS, hint_number,
};
use crate::host::fling::{MAX_SAMPLE_FLOATS, SAMPLE_FLOATS};
use crate::ime;
use framebind_core::plugin::Outgoing;
use framebind_core::{AutofillHint, MAX_HOST_FLINGS};
use framebind_host::plugin_native::{
    MAX_QUEUED, MAX_QUEUED_BYTES, REPLY_BAD_MESSAGE, REPLY_BUSY, REPLY_HOST_GONE, REPLY_MISSING,
    REPLY_OK, REPLY_PLUGIN_ERROR, REPLY_TOO_LARGE, REPLY_UNKNOWN_METHOD, encode,
};

/// The Kotlin host's sources, by file name.
macro_rules! kotlin_source {
    ($file:literal) => {
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../android/host/src/main/java/dev/framebind/host/",
            $file
        ))
    };
}

const RUST_INPUT_CONNECTION: &str = kotlin_source!("RustInputConnection.kt");
const RUST_BRIDGE: &str = kotlin_source!("RustBridge.kt");
const PLUGIN_BRIDGE: &str = kotlin_source!("plugin/PluginBridge.kt");
const PLATFORM_FLINGS: &str = kotlin_source!("PlatformFlings.kt");
const CLIPBOARD: &str = kotlin_source!("Clipboard.kt");
const HOST_VIEW: &str = kotlin_source!("HostView.kt");
const HOST_ACTIVITY: &str = kotlin_source!("HostActivity.kt");
const HOST_AUTOFILL: &str = kotlin_source!("HostAutofill.kt");
const PLUGIN_EXECUTORS: &str = kotlin_source!("plugin/PluginExecutors.kt");

/// Two Rust twins this crate cannot name, being private to their modules: read from their
/// source, as the Kotlin side reads them.
const HOST_FLING_RS: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/host/fling.rs"));
const CORE_TEXT_INPUT_RS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../framebind-core/src/text_input/mod.rs"
));

/// A constant's value as a source writes it: a whole number, or a float literal.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Value {
    Int(i128),
    Float(f64),
}

impl Value {
    /// The value as a float, to compare an integer twin with a float one (each is exact).
    fn as_f64(self) -> f64 {
        match self {
            Value::Int(v) => v as f64,
            Value::Float(v) => v,
        }
    }
}

/// The value of `const val <name> = …` in a Kotlin source (`private` or `internal` allowed,
/// any indent). Exactly one such line must exist.
fn kotlin_const(source: &str, file: &str, name: &str) -> Value {
    let head = format!("const val {name} = ");
    let values: Vec<&str> = source
        .lines()
        .map(|line| {
            let line = line.trim_start();
            let line = line.strip_prefix("private ").unwrap_or(line);
            line.strip_prefix("internal ").unwrap_or(line)
        })
        .filter_map(|line| line.strip_prefix(head.as_str()))
        .collect();
    let [value] = values[..] else {
        panic!("{file} has {} lines for {name}, not one", values.len());
    };
    evaluate(value.trim(), &|other| kotlin_const(source, file, other))
}

/// The value of `const <name>: <type> = …;` in a Rust source (any visibility, any indent).
/// Exactly one such line must exist.
fn rust_const(source: &str, file: &str, name: &str) -> Value {
    let head = format!("const {name}: ");
    let values: Vec<&str> = source
        .lines()
        .map(|line| {
            let line = line.trim_start();
            let line = line.strip_prefix("pub(crate) ").unwrap_or(line);
            line.strip_prefix("pub ").unwrap_or(line)
        })
        .filter_map(|line| line.strip_prefix(head.as_str()))
        .filter_map(|rest| rest.split_once(" = "))
        .map(|(_, value)| value)
        .collect();
    let [value] = values[..] else {
        panic!("{file} has {} lines for {name}, not one", values.len());
    };
    let value = value
        .strip_suffix(';')
        .unwrap_or_else(|| panic!("{file}'s {name} does not end with `;`"));
    evaluate(value.trim(), &|other| rust_const(source, file, other))
}

/// A constant's value as the two sources write them: operands (a number: decimal with `_`,
/// hex, a float, a Kotlin `L` or `f` suffix, a leading `-`; or a constant of the same file)
/// joined by `*` and `/`, or by `<<` and Kotlin's `shl`, folded left to right in whole numbers
/// as both languages do (`/` truncates). Any other shape (another operator, the two groups
/// mixed, an operator on a float) fails the test, so a value this test cannot read never
/// passes unchecked.
fn evaluate(expr: &str, resolve: &dyn Fn(&str) -> Value) -> Value {
    let tokens: Vec<&str> = expr.split_whitespace().collect();
    let Some((first, rest)) = tokens.split_first() else {
        panic!("{expr:?} is empty");
    };
    let is_shift = |op: &str| matches!(op, "<<" | "shl");
    let ops = rest.iter().step_by(2);
    assert!(
        ops.clone().all(|op| is_shift(op)) || ops.clone().all(|op| matches!(*op, "*" | "/")),
        "{expr:?} has an operator this test does not read, or mixes shifts with `*` or `/`"
    );
    let mut value = operand(first, resolve);
    for pair in rest.chunks(2) {
        let [op, next] = pair else {
            panic!("{expr:?} ends with an operator");
        };
        let (Value::Int(a), Value::Int(b)) = (value, operand(next, resolve)) else {
            panic!("{expr:?} applies an operator to a float");
        };
        let result = match *op {
            "*" => a.checked_mul(b),
            "/" => a.checked_div(b),
            _ => u32::try_from(b).ok().and_then(|b| a.checked_shl(b)),
        };
        value = Value::Int(result.unwrap_or_else(|| panic!("{expr:?} overflows or divides by 0")));
    }
    value
}

/// One operand of [`evaluate`]: a constant's name, or a number literal.
fn operand(token: &str, resolve: &dyn Fn(&str) -> Value) -> Value {
    if token.starts_with(|c: char| c.is_ascii_uppercase()) {
        return resolve(token);
    }
    let (negative, digits) = match token.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, token),
    };
    let digits = digits.replace('_', "");
    let value = if let Some(hex) = digits.strip_prefix("0x") {
        i128::from_str_radix(hex, 16).ok().map(Value::Int)
    } else if digits.contains('.') || digits.ends_with('f') {
        digits
            .trim_end_matches('f')
            .parse::<f64>()
            .ok()
            .map(Value::Float)
    } else {
        digits
            .trim_end_matches('L')
            .parse::<i128>()
            .ok()
            .map(Value::Int)
    };
    match value {
        Some(Value::Int(v)) => Value::Int(if negative { -v } else { v }),
        Some(Value::Float(v)) => Value::Float(if negative { -v } else { v }),
        None => panic!("{token:?} is not a value this test reads"),
    }
}

/// A constant's literal value, for [`evaluate`]'s own test.
fn literal(expr: &str) -> Value {
    evaluate(expr, &|name| match name {
        "FOUR" => Value::Int(4),
        _ => panic!("{name} is not a test constant"),
    })
}

#[test]
fn constant_values_fold_left_to_right_in_whole_numbers() {
    assert_eq!(
        literal("8 / 4 / 2"),
        Value::Int(1),
        "(8 / 4) / 2, not 8 / (4 / 2)"
    );
    assert_eq!(
        literal("7 / 2"),
        Value::Int(3),
        "integer division truncates"
    );
    assert_eq!(literal("2 * 3 / 4"), Value::Int(1));
    assert_eq!(literal("512 * 1024"), Value::Int(524_288));
    assert_eq!(literal("16L shl 20"), Value::Int(16 << 20));
    assert_eq!(literal("1 << 20"), Value::Int(1 << 20));
    assert_eq!(literal("FOUR * 8"), Value::Int(32));
    assert_eq!(literal("-1"), Value::Int(-1));
    assert_eq!(literal("0x2_0000"), Value::Int(0x2_0000));
    assert_eq!(literal("60_000L"), Value::Int(60_000));
    assert_eq!(literal("60_000.0"), Value::Float(60_000.0));
    assert_eq!(literal("1f"), Value::Float(1.0));
}

#[test]
fn a_constant_value_this_test_cannot_read_fails() {
    for expr in [
        "1 + 2",
        "2 * 1 << 3",
        "1.5 * 2",
        "4 /",
        "4 / 0",
        "x",
        "",
        "FIVE",
    ] {
        let read = std::panic::catch_unwind(|| literal(expr));
        assert!(read.is_err(), "{expr:?} was read as {read:?}");
    }
}

/// Asserts each Kotlin constant of `file` equals its Rust twin's value.
fn assert_twins(source: &str, file: &str, pairs: &[(&str, f64)]) {
    for &(kotlin, rust) in pairs {
        assert_eq!(
            kotlin_const(source, file, kotlin).as_f64(),
            rust,
            "{file}'s {kotlin} differs from its Rust twin"
        );
    }
}

#[test]
fn ime_op_codes_equal_their_kotlin_twins() {
    let file = "RustInputConnection.kt";
    assert_twins(
        RUST_INPUT_CONNECTION,
        file,
        &[
            ("OP_COMMIT", ime::OP_COMMIT.into()),
            ("OP_COMPOSE", ime::OP_COMPOSE.into()),
            ("OP_COMPOSE_REGION", ime::OP_COMPOSE_REGION.into()),
            ("OP_FINISH_COMPOSING", ime::OP_FINISH_COMPOSING.into()),
            ("OP_DELETE_SURROUNDING", ime::OP_DELETE_SURROUNDING.into()),
            (
                "OP_DELETE_SURROUNDING_CODE_POINTS",
                ime::OP_DELETE_SURROUNDING_CODE_POINTS.into(),
            ),
            ("OP_SET_SELECTION", ime::OP_SET_SELECTION.into()),
            ("OP_BEGIN_BATCH", ime::OP_BEGIN_BATCH.into()),
            ("OP_END_BATCH", ime::OP_END_BATCH.into()),
            ("OP_ACTION", ime::OP_ACTION.into()),
            ("OP_MENU", ime::OP_MENU.into()),
            ("OP_RESET", ime::OP_RESET.into()),
        ],
    );
}

#[test]
fn menu_actions_equal_their_kotlin_twins() {
    assert_twins(
        RUST_INPUT_CONNECTION,
        "RustInputConnection.kt",
        &[
            ("MENU_CUT", ime::MENU_CUT.into()),
            ("MENU_COPY", ime::MENU_COPY.into()),
            ("MENU_PASTE", ime::MENU_PASTE.into()),
            ("MENU_SELECT_ALL", ime::MENU_SELECT_ALL.into()),
        ],
    );
}

#[test]
fn text_queries_equal_their_kotlin_twins() {
    assert_twins(
        RUST_INPUT_CONNECTION,
        "RustInputConnection.kt",
        &[
            ("TEXT_BEFORE", ime::TEXT_BEFORE.into()),
            ("TEXT_AFTER", ime::TEXT_AFTER.into()),
            ("TEXT_SELECTED", ime::TEXT_SELECTED.into()),
        ],
    );
}

#[test]
fn key_answer_bits_equal_their_kotlin_twins() {
    assert_twins(
        RUST_BRIDGE,
        "RustBridge.kt",
        &[
            ("KEY_HANDLED", ime::KEY_HANDLED.into()),
            ("KEY_FRAME", ime::KEY_FRAME.into()),
        ],
    );
}

#[test]
fn reply_statuses_equal_their_kotlin_twins() {
    assert_twins(
        PLUGIN_BRIDGE,
        "PluginBridge.kt",
        &[
            ("REPLY_OK", REPLY_OK.into()),
            ("REPLY_UNKNOWN_METHOD", REPLY_UNKNOWN_METHOD.into()),
            ("REPLY_BAD_MESSAGE", REPLY_BAD_MESSAGE.into()),
            ("REPLY_PLUGIN_ERROR", REPLY_PLUGIN_ERROR.into()),
            ("REPLY_MISSING", REPLY_MISSING.into()),
            ("REPLY_HOST_GONE", REPLY_HOST_GONE.into()),
            ("REPLY_TOO_LARGE", REPLY_TOO_LARGE.into()),
            ("REPLY_BUSY", REPLY_BUSY.into()),
        ],
    );
}

/// Rust's kinds are private to `plugin_native`; the first byte the encoder writes is the kind
/// Kotlin's pump reads.
#[test]
fn message_kinds_equal_their_kotlin_twins() {
    let channel = "a.b";
    let kind = |message: Outgoing| f64::from(encode(&message)[0]);
    let call = Outgoing::Call {
        id: 1,
        channel,
        method: 0,
        sensitive: false,
        payload: Vec::new(),
    };
    assert_twins(
        PLUGIN_BRIDGE,
        "PluginBridge.kt",
        &[
            ("KIND_CALL", kind(call)),
            ("KIND_CANCEL", kind(Outgoing::Cancel { id: 1, channel })),
            ("KIND_LISTEN", kind(Outgoing::Listen { channel })),
            ("KIND_UNLISTEN", kind(Outgoing::Unlisten { channel })),
        ],
    );
}

#[test]
fn fling_axes_equal_their_kotlin_twins() {
    assert_twins(
        PLATFORM_FLINGS,
        "PlatformFlings.kt",
        &[
            ("AXIS_VERTICAL", ime::FLING_AXIS_VERTICAL as f64),
            ("AXIS_HORIZONTAL", ime::FLING_AXIS_HORIZONTAL as f64),
        ],
    );
}

#[test]
fn fling_states_equal_their_kotlin_twins() {
    let state = |name| rust_const(HOST_FLING_RS, "host/fling.rs", name).as_f64();
    assert_twins(
        PLATFORM_FLINGS,
        "PlatformFlings.kt",
        &[
            ("STATE_MOVING", state("STATE_MOVING")),
            ("STATE_FINISHED", state("STATE_FINISHED")),
        ],
    );
}

#[test]
fn fling_sample_sizes_equal_their_kotlin_twins() {
    assert_twins(
        PLATFORM_FLINGS,
        "PlatformFlings.kt",
        &[
            ("SAMPLE_FLOATS", SAMPLE_FLOATS as f64),
            ("MAX_SAMPLE_FLOATS", MAX_SAMPLE_FLOATS as f64),
        ],
    );
}

#[test]
fn the_fling_count_equals_its_kotlin_twin() {
    assert_twins(
        PLATFORM_FLINGS,
        "PlatformFlings.kt",
        &[("MAX_FLINGS", MAX_HOST_FLINGS as f64)],
    );
}

#[test]
fn the_paste_limit_equals_its_kotlin_twin() {
    assert_twins(
        CLIPBOARD,
        "Clipboard.kt",
        &[(
            "MAX_PASTE_UNITS",
            framebind_host::utf16::MAX_TEXT_UNITS as f64,
        )],
    );
}

#[test]
fn the_sensitive_clipboard_time_equals_its_kotlin_twin() {
    let rust = rust_const(
        CORE_TEXT_INPUT_RS,
        "framebind-core/src/text_input/mod.rs",
        "SENSITIVE_CLIP_MS",
    )
    .as_f64();
    assert_twins(CLIPBOARD, "Clipboard.kt", &[("SENSITIVE_CLEAR_MS", rust)]);
}

/// The length `Host::editor_info` answers, from its type.
fn editor_info_len<const N: usize>(_: fn(&Host) -> Option<[i32; N]>) -> usize {
    N
}

/// How many lines of `source`, trimmed, are `line`.
fn count_lines(source: &str, line: &str) -> usize {
    source.lines().filter(|l| l.trim() == line).count()
}

/// `nativeEditorInfo`'s array: Kotlin's three arrays have the length Rust writes (it refuses a
/// shorter one), and Kotlin reads each slot where `Host::editor_info` puts it (`[inputType,
/// imeOptions, selStart, selEnd]`, the order `host_ime_round_trip` pins).
#[test]
fn the_editor_info_slots_equal_their_kotlin_reads() {
    let len = editor_info_len(Host::editor_info);
    for (source, file, array) in [
        (HOST_VIEW, "HostView.kt", "info"),
        (HOST_VIEW, "HostView.kt", "probe"),
        (HOST_ACTIVITY, "HostActivity.kt", "editorInfo"),
    ] {
        let line = format!("private val {array} = IntArray({len})");
        assert_eq!(
            count_lines(source, &line),
            1,
            "{file}'s `{array}` is not an IntArray({len})"
        );
    }
    let slots = [
        "inputType",
        "imeOptions",
        "initialSelStart",
        "initialSelEnd",
    ];
    assert_eq!(slots.len(), len);
    for (index, field) in slots.iter().enumerate() {
        let line = format!("outAttrs.{field} = info[{index}]");
        assert_eq!(
            count_lines(HOST_VIEW, &line),
            1,
            "HostView.kt does not read {field} from slot {index}"
        );
    }
}

/// The slots of `nativeAutofillFields`' array and its bound.
#[test]
fn autofill_slots_equal_their_kotlin_twins() {
    let slot = |n: usize| n as f64;
    assert_twins(
        HOST_AUTOFILL,
        "HostAutofill.kt",
        &[
            ("FIELD_ID", slot(FIELD_ID)),
            ("FIELD_HINT", slot(FIELD_HINT)),
            ("FIELD_INPUT_TYPE", slot(FIELD_INPUT_TYPE)),
            ("FIELD_LEFT", slot(FIELD_LEFT)),
            ("FIELD_TOP", slot(FIELD_TOP)),
            ("FIELD_WIDTH", slot(FIELD_WIDTH)),
            ("FIELD_HEIGHT", slot(FIELD_HEIGHT)),
            ("FIELD_FOCUSED", slot(FIELD_FOCUSED)),
            ("FIELD_INTS", slot(FIELD_INTS)),
            ("MAX_FIELDS", slot(MAX_AUTOFILL_FIELDS)),
            ("MAX_FIELD_INTS", slot(MAX_FIELD_INTS)),
        ],
    );
}

/// Each hint's word in Android's list, by the number Rust sends for it. The words are the values
/// of AndroidX's `HintConstants`.
#[test]
fn autofill_hints_equal_their_kotlin_words() {
    let words = [
        (AutofillHint::Username, "username"),
        (AutofillHint::Password, "password"),
        (AutofillHint::NewPassword, "newPassword"),
        (AutofillHint::OneTimeCode, "smsOTPCode"),
        (AutofillHint::Email, "emailAddress"),
        (AutofillHint::Name, "personName"),
        (AutofillHint::GivenName, "personGivenName"),
        (AutofillHint::FamilyName, "personFamilyName"),
        (AutofillHint::Phone, "phoneNumber"),
        (AutofillHint::StreetAddress, "streetAddress"),
        (AutofillHint::City, "addressLocality"),
        (AutofillHint::PostalCode, "postalCode"),
        (AutofillHint::Country, "addressCountry"),
    ];
    let (_, list) = HOST_AUTOFILL
        .split_once("val HINTS = arrayOf(")
        .expect("HostAutofill.kt has HINTS");
    let (list, _) = list.split_once(')').expect("the list ends");
    let kotlin: Vec<&str> = list.split('"').skip(1).step_by(2).collect();
    assert_eq!(kotlin.len(), words.len());
    for (hint, word) in words {
        let at = usize::try_from(hint_number(hint)).expect("not negative");
        assert_eq!(kotlin[at], word, "{hint:?}");
    }
}

/// The plugin queue's two bounds and their Kotlin twins in `PluginExecutors.kt`.
#[test]
fn the_plugin_queue_bounds_equal_their_kotlin_twins() {
    assert_twins(
        PLUGIN_EXECUTORS,
        "PluginExecutors.kt",
        &[
            ("MAX_QUEUED_CALLS", MAX_QUEUED as f64),
            ("MAX_QUEUED_BYTES", MAX_QUEUED_BYTES as f64),
        ],
    );
}
