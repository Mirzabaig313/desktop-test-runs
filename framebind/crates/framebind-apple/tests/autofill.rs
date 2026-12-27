//! AutoFill on the iPhone, read from the
//! Swift shell as text, so it runs on any host: the hint of the focused field becomes its content
//! type, a field with no hint says nothing, and a window that only becomes inactive keeps its
//! page, since Face ID makes it inactive in the middle of a fill.

mod shell_code;

use shell_code::{body_of, code_of, comes_before, squeezed};

const INPUT_VIEW: &str = "iOS/KeyInputView.swift";
const SCENE: &str = "iOS/HostSceneDelegate.swift";

/// The header's names after `FRAMEBIND_CONTENT_`, each with Apple's `UITextContentType`.
const TYPES: [(&str, &str); 13] = [
    ("USERNAME", "username"),
    ("PASSWORD", "password"),
    ("NEW_PASSWORD", "newPassword"),
    ("ONE_TIME_CODE", "oneTimeCode"),
    ("EMAIL", "emailAddress"),
    ("NAME", "name"),
    ("GIVEN_NAME", "givenName"),
    ("FAMILY_NAME", "familyName"),
    ("PHONE", "telephoneNumber"),
    ("STREET_ADDRESS", "fullStreetAddress"),
    ("CITY", "addressCity"),
    ("POSTAL_CODE", "postalCode"),
    ("COUNTRY", "countryName"),
];

#[test]
fn each_code_sets_its_content_type() {
    let code = code_of(INPUT_VIEW);
    let table = squeezed(body_of(&code, "func contentType(_ code: Int32)"));
    for (name, apple) in TYPES {
        let arm = format!("case Int32(FRAMEBIND_CONTENT_{name}): return .{apple} ");
        assert!(table.contains(&arm), "the shell has {arm}");
    }
    assert_eq!(table.matches("case ").count(), TYPES.len());
    assert!(
        table.contains("default: return nil"),
        "a field with no hint says nothing"
    );
}

#[test]
fn the_traits_carry_the_content_type() {
    let code = code_of(INPUT_VIEW);
    let traits = body_of(&code, "func applyTraits()");
    assert_eq!(traits.matches("textContentType =").count(), 1);
    assert!(traits.contains("textContentType = Self.contentType(session?.contentType()"));
    let restart = body_of(&code, "func restartInput(reloadKeyboard: Bool)");
    assert!(
        comes_before(restart, "applyTraits()", "reloadInputViews()"),
        "UIKit reads the new type"
    );
}

#[test]
fn an_inactive_window_keeps_its_page() {
    let code = code_of(SCENE);
    // Everything becoming inactive does: it covers the app, ends touches and held keys. A line added
    // here is looked at with a fill in mind: the cover is never the key window and tells the app
    // nothing, so the field keeps its focus under it. `syncCapture` does nothing unless a capture
    // started or ended meanwhile, and then masks a shown secret and moves no focus.
    assert_eq!(
        squeezed(body_of(&code, "func sceneWillResignActive(")),
        "{ _ = tellCover(Int32(FRAMEBIND_COVER_EVENT_INACTIVE)) \
         hostView?.cancelAllTouches(at: ProcessInfo.processInfo.systemUptime) \
         hostView?.releaseHeldKeys() }"
    );
    assert_eq!(
        squeezed(body_of(&code, "func sceneDidBecomeActive(")),
        "{ hostView?.takeKeyboardIfFree() syncCapture() \
         if tellCover(Int32(FRAMEBIND_COVER_EVENT_ACTIVE)) { driver?.scheduleFrame(true) } }"
    );
    let background = body_of(&code, "func sceneDidEnterBackground(");
    assert!(background.contains("session.setForeground(false)"));
    assert_eq!(
        code.matches("setForeground(false)").count(),
        1,
        "the background alone hides the page and wipes"
    );
}
