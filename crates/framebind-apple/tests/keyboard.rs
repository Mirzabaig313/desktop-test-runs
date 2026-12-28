//! The Swift shell, read as text, tells Rust where the soft keyboard is.

mod shell_code;
use shell_code::{body_of, code_of, comes_before, squeezed};

const SCENE: &str = "iOS/HostSceneDelegate.swift";
const VIEW: &str = "iOS/HostView.swift";
const WATCH: &str = "iOS/KeyboardWatch.swift";

#[test]
fn the_watch_observes_the_frame_and_the_hiding() {
    let watch = code_of(WATCH);
    let start = body_of(&watch, "init(onChange:");
    for name in [
        "UIResponder.keyboardWillChangeFrameNotification",
        "UIResponder.keyboardWillHideNotification",
        "UIResponder.keyboardFrameEndUserInfoKey",
    ] {
        assert!(start.contains(name), "{name}");
    }
    assert!(body_of(&watch, "func stop(").contains("removeObserver($0)"));
}

#[test]
fn the_watch_ends_before_the_session() {
    let scene = code_of(SCENE);
    let end = body_of(&scene, "func sceneDidDisconnect(");
    assert!(comes_before(
        end,
        "keyboardWatch?.stop()",
        "session?.destroy()"
    ));
    assert!(end.contains("hostView?.onKeyboard = nil"));
}

#[test]
fn a_mac_has_no_watch() {
    let scene = code_of(SCENE);
    let made = "keyboardWatch = KeyboardWatch";
    assert_eq!(scene.matches(made).count(), 1);
    let before = &scene[..scene.find(made).expect("the watch is made")];
    let guard = before.rfind("#if").expect("a condition");
    assert!(before[guard..].starts_with("#if !targetEnvironment(macCatalyst)"));
    assert!(!before[guard..].contains("#endif"));
    assert!(before[guard..].contains("if !ProcessInfo.processInfo.isiOSAppOnMac {"));
}

#[test]
fn a_new_frame_and_a_layout_send_the_keyboard() {
    let view = squeezed(&code_of(VIEW));
    assert!(view.contains("var keyboard: KeyboardFrame? { didSet { reportKeyboard() } }"));
    assert!(body_of(&view, "func layoutSubviews(").contains("reportKeyboard()"));
    let report = body_of(&view, "func reportKeyboard(");
    assert!(report.contains("keyboard.screen == nil || keyboard.screen === screen"));
    assert!(report.contains("onKeyboard?(0, 0, 0, 0)"));
    assert!(report.contains("convert(keyboard.end, from: space)"));

    let scene = squeezed(&code_of(SCENE));
    let sends = body_of(&scene, "view.onKeyboard =");
    assert!(sends.contains("self?.afterCall(session.keyboard("));
}
