//! A text the system puts in place of a range, read from the Swift shell as text, so it runs on any
//! host: one call into Rust (`framebind_host_ime_replace`), which stops when the app moves the
//! focus. Two edits of the shell's would put the text into the field the focus moved to.

mod shell_code;

use shell_code::{body_of, code_of, comes_before, squeezed};

const VIEWS: [&str; 2] = ["iOS/KeyInputView.swift", "macOS/TextInputView.swift"];

/// Whether `code` sends its texts through `imeReplace` alone, one call for each.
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
