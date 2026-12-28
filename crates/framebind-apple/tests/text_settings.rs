//! The Swift shell, read as text, sends the user's text size, Bold Text and Reduce Motion.

mod shell_code;
use shell_code::{body_of, code_of, comes_before, squeezed};

const SCENE: &str = "iOS/HostSceneDelegate.swift";
const IOS_DISPLAY: &str = "iOS/DisplaySettings.swift";
const MAC_DISPLAY: &str = "macOS/DisplaySettings.swift";

#[test]
fn the_iphone_sends_no_constant_text_setting() {
    let scene = squeezed(&code_of(SCENE));
    let sends = body_of(&scene, "func sendConfig(");
    assert!(sends.contains("fontScale: Self.fontScale(hostView.traitCollection)"));
    assert!(sends.contains("weightAdjustment: UIAccessibility.isBoldTextEnabled ? 300 : 0"));
    assert_eq!(scene.matches("session.config(").count(), 1, "one place");

    let scale = body_of(&scene, "static func fontScale(");
    assert!(scale.contains("UIFontMetrics(forTextStyle: .body)"));
    assert!(scale.contains(".scaledValue(for: 17, compatibleWith: traits) / 17"));
}

#[test]
fn the_text_settings_are_sent_before_the_first_frame() {
    let scene = code_of(SCENE);
    let layout = body_of(&scene, "private func layout(");
    let attach = "layerAttached = session.attach(";
    let first = &layout[layout.find("guard !isAway").expect("the first layout")..];
    assert!(comes_before(first, "sendConfig(", attach));
    assert!(comes_before(first, attach, "driver.drawNow()"));
}

#[test]
fn a_change_of_a_text_setting_is_sent() {
    let scene = code_of(SCENE);
    for head in ["view.onTraitChange =", "settings.start"] {
        assert!(
            body_of(&scene, head).contains("self.resendConfig()"),
            "{head}"
        );
    }
    let resend = body_of(&scene, "private func resendConfig(");
    assert!(comes_before(resend, "layerAttached", "sendConfig("));
    let view = code_of("iOS/HostView.swift");
    assert!(body_of(&view, "func traitCollectionDidChange(").contains("onTraitChange?()"));
}

#[test]
fn each_display_setting_has_its_notification() {
    let ios = code_of(IOS_DISPLAY);
    let start = body_of(&ios, "func start(");
    for name in [
        "UIAccessibility.reduceTransparencyStatusDidChangeNotification",
        "UIAccessibility.darkerSystemColorsStatusDidChangeNotification",
        "UIAccessibility.reduceMotionStatusDidChangeNotification",
        "UIAccessibility.boldTextStatusDidChangeNotification",
        ".NSProcessInfoPowerStateDidChange",
    ] {
        assert!(start.contains(name), "{name}");
    }
    let mac = code_of(MAC_DISPLAY);
    let start = body_of(&mac, "func start(");
    assert!(start.contains("NSWorkspace.accessibilityDisplayOptionsDidChangeNotification"));
}

#[test]
fn both_shells_send_reduce_motion() {
    for (file, setting) in [
        (IOS_DISPLAY, "UIAccessibility.isReduceMotionEnabled"),
        (
            MAC_DISPLAY,
            "workspace.accessibilityDisplayShouldReduceMotion",
        ),
    ] {
        let code = squeezed(&code_of(file));
        let sets = format!("if {setting} {{ flags |= UInt32(FRAMEBIND_DISPLAY_REDUCE_MOTION) }}");
        assert!(body_of(&code, "static var flags").contains(&sets), "{file}");
    }
}
