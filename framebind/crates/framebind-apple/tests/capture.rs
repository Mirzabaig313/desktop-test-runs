//! The capture of the screen in the iPhone's shell, read as text: Rust hears of it before the first frame,
//! on each change and on each return, a change draws at once, and the shell decides nothing. What Rust does
//! is tested in `src/cover/tests.rs`, `src/ffi/tests/capture.rs` and `framebind-core`'s `capture` tests.

mod shell_code;

use shell_code::{body_of, code_of, comes_before, squeezed};

const SCENE: &str = "iOS/HostSceneDelegate.swift";
const COVER: &str = "iOS/PrivacyCover.swift";
const WATCH: &str = "iOS/CaptureWatch.swift";

/// The body of `head` in `file`, with its white space squeezed.
fn body(file: &str, head: &str) -> String {
    squeezed(body_of(&code_of(file), head))
}

#[test]
fn rust_hears_before_the_first_frame() {
    let connect = body(SCENE, "func scene(");
    let watch = "captureWatch = CaptureWatch(scene: windowScene) { [weak self] in self?.syncCapture() } \
                 syncCapture()";
    assert!(connect.contains(watch), "{connect}");
    assert!(comes_before(
        &connect,
        "privacyCover = PrivacyCover(",
        watch
    ));
    assert!(comes_before(&connect, watch, "window.makeKeyAndVisible()"));
}

/// The system is reported to miss changes: a return and an active scene read the value again, the
/// return before it draws.
#[test]
fn a_return_reads_the_value_again() {
    let back = body(SCENE, "func sceneWillEnterForeground(");
    assert!(comes_before(
        &back,
        "session.setForeground(true)",
        "syncCapture()"
    ));
    assert!(comes_before(&back, "syncCapture()", "attachAgain()"));
    assert!(body(SCENE, "func sceneDidBecomeActive(").contains("syncCapture()"));
}

#[test]
fn a_change_covers_then_draws_at_once() {
    let sync = body(SCENE, "private func syncCapture(");
    for pair in [
        "session.setCaptured(captureWatch.isCaptured) else { return }",
        "tellCover(Int32(FRAMEBIND_COVER_EVENT_FRAME))",
        "if layerAttached { driver?.drawNow() }",
    ]
    .windows(2)
    {
        assert!(comes_before(&sync, pair[0], pair[1]), "{pair:?}: {sync}");
    }
}

/// The cover says the app's words for a capture alone, and the framework has none.
#[test]
fn the_cover_says_the_apps_words_only() {
    let scene = squeezed(&code_of(SCENE));
    assert!(scene.contains("var captureCoverText: String? { nil }"));
    let tell = body(SCENE, "private func tellCover(");
    let text = "privacyCover?.text = answer.isCaptured ? captureCoverText : nil";
    assert!(comes_before(
        &tell,
        text,
        "privacyCover?.set(up: answer.isUp)"
    ));
    assert!(!code_of(COVER).contains('"'), "no text of its own");
}

/// The cover of a capture is spoken and ends editing, since the keyboard and a hardware key would still
/// reach the app under it. The cover of a scene that is not active does neither: AutoFill fills a field
/// under it.
#[test]
fn a_capture_cover_ends_editing_and_speaks() {
    let tell = body(SCENE, "private func tellCover(");
    let up = "privacyCover?.set(up: answer.isUp)";
    assert!(comes_before(&tell, up, "coverCapture(answer.isCaptured)"));
    assert_eq!(
        body(SCENE, "private func coverCapture("),
        "{ guard privacyCover != nil, let hostView else { return } \
         hostView.isCovered = isCaptured \
         let speaks = isCaptured && hostView.window?.windowScene?.activationState == .foregroundActive \
         if speaks, !hasSpoken, let captureCoverText { \
         UIAccessibility.post(notification: .announcement, argument: captureCoverText) } \
         hasSpoken = speaks }"
    );
    let scene = squeezed(&code_of(SCENE));
    assert_eq!(scene.matches("isCovered").count(), 1, "for a capture alone");
    let view = squeezed(&code_of("iOS/HostView.swift"));
    assert!(view.contains("override var canBecomeFirstResponder: Bool { !isCovered }"));
    let covered = body("iOS/HostView.swift", "var isCovered = false");
    for part in [
        "keyInputView.isCovered = isCovered guard isCovered else { return takeKeyboardIfFree() }",
        "if keyInputView.isFirstResponder { _ = keyInputView.resignFirstResponder() }",
        "if isFirstResponder { _ = resignFirstResponder() }",
    ] {
        assert!(covered.contains(part), "{part}: {covered}");
    }
    let keys = squeezed(&code_of("iOS/KeyInputView.swift"));
    let may = "canBecomeFirstResponder: Bool { !isCovered && session?.editorInfo() != nil }";
    assert!(keys.contains(may));
}

/// The public trait and, on iOS 16, the public property; no lab switch in the shell.
#[test]
fn the_watch_reads_the_systems_value() {
    let watch = squeezed(&code_of(WATCH));
    for part in [
        "scene.registerForTraitChanges([UITraitSceneCaptureState.self])",
        "forName: UIScreen.capturedDidChangeNotification, object: nil, queue: .main",
        "return scene.traitCollection.sceneCaptureState == .active",
        "return scene.screen.isCaptured",
    ] {
        assert!(watch.contains(part), "{part}: {watch}");
    }
    for file in [WATCH, SCENE] {
        let code = code_of(file);
        let lab = code.split("#if FRAMEBIND_LAB").skip(1);
        let blocks = lab.filter_map(|rest| rest.split("#endif").next());
        assert!(blocks.into_iter().all(|b| !b.contains("apture")), "{file}");
    }
}
