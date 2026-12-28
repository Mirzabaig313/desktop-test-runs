//! The move to the background and the privacy cover in the iPhone's Swift shell, read as text.

mod shell_code;

use shell_code::{body_of, code_of, comes_before, squeezed};

const SCENE: &str = "iOS/HostSceneDelegate.swift";
const COVER: &str = "iOS/PrivacyCover.swift";
const VIEW: &str = "iOS/HostView.swift";
const METAL_VIEW: &str = "iOS/MetalView.swift";

fn body(file: &str, head: &str) -> String {
    squeezed(body_of(&code_of(file), head))
}

fn in_order(body: &str, steps: &[&str]) {
    for pair in steps.windows(2) {
        assert!(
            comes_before(body, pair[0], pair[1]),
            "{} then {}: {body}",
            pair[0],
            pair[1]
        );
    }
}

/// Both halves of the first `#if targetEnvironment(macCatalyst)` in `body`.
fn catalyst_and_iphone(body: &str) -> (&str, &str) {
    let (_, rest) = body
        .split_once("#if targetEnvironment(macCatalyst)")
        .expect("a Catalyst half");
    let (catalyst, rest) = rest.split_once("#else").expect("an iPhone half");
    (catalyst, rest.split_once("#endif").expect("its end").0)
}

#[test]
fn the_iphone_covers_then_detaches() {
    let enter = body(SCENE, "func sceneDidEnterBackground(");
    let (catalyst, iphone) = catalyst_and_iphone(&enter);
    assert!(catalyst.contains("session.setForeground(false)"));
    assert!(!catalyst.contains("enterBackground()"));
    assert!(!iphone.contains("setForeground"), "{iphone}");
    in_order(
        iphone,
        &[
            "tellCover(Int32(FRAMEBIND_COVER_EVENT_BACKGROUND))",
            "hostView?.dismissShareSheet()",
            "isAway = true",
            "layerAttached = false",
            "if !session.enterBackground() { privacyCover?.set(up: true) }",
        ],
    );
    assert!(enter.contains("driver.pause()"));
}

#[test]
fn an_inactive_scene_is_covered_first() {
    let resign = body(SCENE, "func sceneWillResignActive(");
    in_order(
        &resign,
        &[
            "tellCover(Int32(FRAMEBIND_COVER_EVENT_INACTIVE))",
            "cancelAllTouches(",
        ],
    );
}

#[test]
fn an_iphone_scene_starts_away() {
    let scene = code_of(SCENE);
    let (catalyst, iphone) = catalyst_and_iphone(&scene);
    assert!(
        catalyst.contains("private static let startsAway = false"),
        "{catalyst}"
    );
    assert!(iphone.contains("private static let startsAway = true"));
    assert!(scene.contains("private var isAway = HostSceneDelegate.startsAway"));
}

#[test]
fn an_ended_scene_leaves_nothing_behind() {
    let end = body(SCENE, "func sceneDidDisconnect(");
    for reset in [
        "layerAttached = false",
        "hasShown = false",
        "lastLayout = nil",
        "isAway = Self.startsAway",
    ] {
        assert!(end.contains(reset), "{reset}: {end}");
    }
    in_order(
        &end,
        &["session?.destroy()", "window = nil", "privacyCover = nil"],
    );
}

#[test]
fn no_layout_attaches_while_away() {
    // Kept for the return.
    in_order(
        &body(SCENE, "private func layout("),
        &[
            "lastLayout = (",
            "guard !isAway, widthPixels > 0, heightPixels > 0 else { return }",
            "session.attach(layer: hostView.metalView.layer",
        ],
    );
}

/// The old layer may hold a picture from before the trip, so it goes first. A window that was never
/// away keeps its layer.
#[test]
fn a_theme_change_on_the_screen_reaches_the_app() {
    let changed = body(SCENE, "view.onTraitChange =");
    in_order(&changed, &["session.setDensity(", "self.resendConfig()"]);
    in_order(
        &body(SCENE, "private func resendConfig("),
        &[
            "guard layerAttached,",
            "afterCall(sendConfig(session, hostView, scale: configuredScale))",
        ],
    );
}

#[test]
fn the_return_attaches_before_other_frames() {
    in_order(
        &body(SCENE, "func sceneWillEnterForeground("),
        &[
            "if isAway, hasShown { hostView?.replaceMetalView() }",
            "isAway = false",
            "session.setForeground(true)",
            "if !layerAttached { attachAgain() }",
            "session.accessibilityAppear(",
            "driver.scheduleFrame(true)",
        ],
    );
}

#[test]
fn a_fresh_layer_takes_the_old_ones_place() {
    let replace = body(VIEW, "func replaceMetalView(");
    in_order(
        &replace,
        &[
            "let old = metalView",
            "let fresh = MetalView(frame: bounds)",
            "fresh.metalLayer.contentsScale = old.metalLayer.contentsScale",
            "fresh.metalLayer.drawableSize = old.metalLayer.drawableSize",
            "fresh.metalLayer.backgroundColor = old.metalLayer.backgroundColor",
            "insertSubview(fresh, at: 0)",
            "old.removeFromSuperview()",
            "metalView = fresh",
            "CATransaction.flush()",
        ],
    );
    let view = squeezed(&code_of(VIEW));
    assert!(view.contains("private(set) var metalView = MetalView(frame: .zero)"));
    in_order(
        &body(VIEW, "override init(frame: CGRect)"),
        &[
            "insertSubview(metalView, at: 0)",
            "addSubview(keyInputView)",
        ],
    );
    let layout = body(VIEW, "override func layoutSubviews(");
    in_order(&layout, &["metalView.frame = bounds", "onLayout?("]);
}

#[test]
fn the_metal_view_only_shows() {
    let view = squeezed(&code_of(METAL_VIEW));
    for part in [
        "override class var layerClass: AnyClass { CAMetalLayer.self }",
        "isUserInteractionEnabled = false",
        "isOpaque = true",
        "metalLayer.isOpaque = true",
        "metalLayer.colorspace = CGColorSpace(name: CGColorSpace.sRGB)",
    ] {
        assert!(view.contains(part), "{part}: {view}");
    }
}

/// UIKit chooses the scale of the host view's own layer. The right one is the Metal layer's.
#[test]
fn no_input_reads_a_plain_layers_scale() {
    let view = squeezed(&code_of(VIEW));
    let scale = "var pixelsPerPoint: CGFloat { metalView.metalLayer.contentsScale }";
    assert!(view.contains(scale), "{view}");
    assert!(!view.contains("layerClass"));
    for (file, reads) in [
        ("BackGesture", 2),
        ("KeyInputView", 1),
        ("PointerInput", 1),
        ("ScrollInput", 1),
        ("TouchInput", 1),
    ] {
        let code = code_of(&format!("iOS/{file}.swift"));
        assert!(!code.contains("contentsScale"), "{file}");
        assert_eq!(code.matches("pixelsPerPoint").count(), reads, "{file}");
    }
}

#[test]
fn the_cover_follows_the_answer() {
    let scene = squeezed(&code_of(SCENE));
    assert_eq!(scene.matches("privacyCover?.set(up:").count(), 2);
    assert!(!scene.contains("set(up: false)"));
    let tell = body(SCENE, "private func tellCover(");
    in_order(
        &tell,
        &[
            "session.cover(event: event, always: coversWhenInactive)",
            "privacyCover?.set(up: answer.isUp)",
            "return answer.attachAgain && attachAgain()",
        ],
    );
    let active = body(SCENE, "func sceneDidBecomeActive(");
    let asked = "if tellCover(Int32(FRAMEBIND_COVER_EVENT_ACTIVE)) { driver?.scheduleFrame(true) }";
    assert!(active.contains(asked), "{active}");
    let frame = body(SCENE, "private func afterFrame(");
    let asked = "return tellCover(Int32(FRAMEBIND_COVER_EVENT_FRAME)) || frameOwed";
    assert!(frame.contains(asked), "{frame}");
}

#[test]
fn the_cover_is_on_by_default() {
    let scene = squeezed(&code_of(SCENE));
    assert!(scene.contains("var coversWhenInactive: Bool { true }"));
    // Not for an iPhone app on a Mac.
    let made = "#if !targetEnvironment(macCatalyst) \
                if !ProcessInfo.processInfo.isiOSAppOnMac { \
                privacyCover = PrivacyCover(scene: windowScene)";
    assert!(scene.contains(made));
    assert_eq!(scene.matches("PrivacyCover(scene:").count(), 1);
}

#[test]
fn the_cover_is_an_opaque_window_on_top() {
    let cover = squeezed(&code_of(COVER));
    assert!(
        cover.contains("UIWindow.Level.alert.rawValue + 1"),
        "{cover}"
    );
    assert!(cover.contains("traits.userInterfaceStyle == .dark) | 0xFF"));
    assert!(!cover.contains("makeKey"), "{cover}");
    in_order(
        &body(COVER, "func set("),
        &[
            "view.backgroundColor = color",
            "window.isHidden = !up",
            "if up { CATransaction.flush() }",
        ],
    );
}

#[test]
fn a_share_sheet_goes_with_the_app() {
    let actions = "iOS/PlatformActions.swift";
    let share = body(actions, "private func share(");
    in_order(&share, &["top.present(sheet", "shareSheet = sheet"]);
    let dismiss = body(actions, "func dismissShareSheet(");
    assert!(dismiss.contains("presentingViewController?.dismiss(animated: false)"));
}
