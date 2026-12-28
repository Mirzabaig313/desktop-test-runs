//! The iPhone's edit menu, read as text, shows only what Rust says does something.

mod shell_code;
use shell_code::{body_of, code_of, comes_before, squeezed};

#[test]
fn the_edit_menu_asks_rust() {
    let view = squeezed(&code_of("iOS/KeyInputView.swift"));
    let body = body_of(&view, "func canPerformAction(");
    // Without a focused field Rust's answer is about the app's shortcuts.
    let focused = "let info = session.editorInfo() else { return false }";
    let asks = "session.menuEnabled & UInt32(bit) != 0";
    assert!(comes_before(body, focused, asks));
    for (action, answer) in [
        ("cut", "isEnabled(Int32(FRAMEBIND_MENU_ENABLED_CUT)) case"),
        ("copy", "isEnabled(Int32(FRAMEBIND_MENU_ENABLED_COPY)) case"),
        (
            "paste",
            "isEnabled(Int32(FRAMEBIND_MENU_ENABLED_PASTE)) && UIPasteboard.general.hasStrings",
        ),
        (
            "selectAll",
            "isEnabled(Int32(FRAMEBIND_MENU_ENABLED_SELECT_ALL)) && !isAllSelected",
        ),
    ] {
        let case = format!("case #selector(UIResponderStandardEditActions.{action}(_:)):");
        let after = body.split(&case).nth(1).expect("the action has a case");
        let result = after.split("return ").nth(1).expect("the case returns");
        assert!(result.starts_with(answer), "{action}");
    }
}
