//! A text in place of a range, in the Swift shell read as text. The shell makes one call into Rust,
//! which stops when the app moves the focus. Two edits could put the text into another field. The
//! same holds for one key on the Mac that brings several texts.

mod shell_code;

use shell_code::{body_of, code_of, comes_before, squeezed};

const VIEWS: [&str; 2] = ["iOS/KeyInputView.swift", "macOS/TextInputView.swift"];

/// Whether `code` sends its texts through `imeReplace` alone, one call each.
fn sends_in_one_call(code: &str) -> bool {
    let send = body_of(code, "private func sendText(");
    let texts = ["func insertText(", "func setMarkedText("];
    send.matches("imeReplace(").count() == 1
        && comes_before(send, "imeReplace(", "memset_s(")
        && !send.contains("imeEdit(")
        && texts.iter().all(|head| {
            let body = body_of(code, head);
            body.matches("sendText(").count() == 1
                && !body.contains("sendRange(")
                && !body.contains("imeEdit(")
        })
        && !code.contains("FRAMEBIND_EDIT_BEGIN_BATCH")
}

#[test]
fn a_text_and_its_range_are_one_call() {
    for view in VIEWS {
        assert!(sends_in_one_call(&code_of(view)), "{view}");
    }
    let replace = code_of(VIEWS[0]);
    let replace = squeezed(body_of(&replace, "func replace("));
    assert_eq!(replace.matches("sendText(").count(), 1);
    assert!(replace.contains("start: range.startOffset, end: range.endOffset)"));
    assert!(!replace.contains("sendRange("));
}

#[test]
fn a_text_sent_after_its_range_is_found() {
    let code = code_of(VIEWS[0]);
    let head = "func setMarkedText(";
    let at = code.find(head).expect("the function");
    let open = at + code[at..].find('{').expect("its body") + 1;
    let two = format!(
        "{} sendRange(start: 0, end: 1) {}",
        &code[..open],
        &code[open..]
    );
    assert!(!sends_in_one_call(&two));
}

/// What the Mac's shell lacks to keep all that one key brings in one field.
fn one_key_gaps(view: &str, drain: &str) -> Vec<&'static str> {
    const GUARD: &str = "guard !keyLeftItsField";
    let mut gaps = Vec::new();
    let key = body_of(view, "func passToTextInput(");
    let (before, after) = key.split_once("interpretKeyEvents(").unwrap_or((key, ""));
    if !before.contains("keyLeftItsField = false") {
        gaps.push("the key starts in its field");
    }
    if !before.trim_end().ends_with("isInterpretingKey = true") {
        gaps.push("the key is marked as running");
    }
    if !comes_before(
        after,
        "isInterpretingKey = false",
        "discardInputMethodText()",
    ) {
        gaps.push("the mark ends with the key");
    }
    if !comes_before(
        after,
        "if keyLeftItsField { discardInputMethodText() }",
        "keyLeftItsField = false",
    ) {
        gaps.push("the input method drops it too");
    }
    for (head, send) in [
        ("func insertText(", "sendText("),
        ("func setMarkedText(", "sendText("),
        ("func doCommand(", ".key(sample)"),
    ] {
        if !comes_before(body_of(view, head), GUARD, send) {
            gaps.push(head);
        }
    }
    let requests = body_of(drain, "private func apply(");
    let start = requests
        .split_once("FRAMEBIND_REQUEST_START_INPUT")
        .and_then(|(_, rest)| rest.split_once("case "))
        .map_or("", |(start, _)| start);
    let says = "if isInterpretingKey { keyLeftItsField = true }";
    if !comes_before(start, says, "connectTextInput(") {
        gaps.push("the drain says so, for a key alone");
    }
    gaps
}

#[test]
fn what_one_key_brings_stays_in_its_field() {
    let (view, drain) = (code_of(VIEWS[1]), code_of("macOS/RequestDrain.swift"));
    assert_eq!(one_key_gaps(&view, &drain), Vec::<&str>::new());
}

#[test]
fn a_lost_guard_of_one_key_is_found() {
    let (view, drain) = (code_of(VIEWS[1]), code_of("macOS/RequestDrain.swift"));
    let open = view.replace("guard !keyLeftItsField else { return }", "");
    assert_eq!(
        one_key_gaps(&open, &drain),
        ["func setMarkedText(", "func doCommand("]
    );
    // After a focus move without a key, dictation and the emoji viewer must still work.
    let always = drain.replace(
        "if isInterpretingKey { keyLeftItsField = true }",
        "keyLeftItsField = true",
    );
    assert_ne!(always, drain);
    assert_eq!(
        one_key_gaps(&view, &always),
        ["the drain says so, for a key alone"]
    );
    let stays = view.replace("isInterpretingKey = false", "");
    assert_eq!(one_key_gaps(&stays, &drain), ["the mark ends with the key"]);
}
