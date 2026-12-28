//! The host actions of both Swift shells, read as text.

use std::fs;
use std::path::{Path, PathBuf};

use framebind_core::{MAX_URL_BYTES, URL_SCHEMES};

mod shell_code;

use shell_code::{body_of, code_of, comes_before, squeezed};

const IOS: &str = "iOS/PlatformActions.swift";
const MAC: &str = "macOS/PlatformActions.swift";

const ACTIONS: [&str; 2] = [IOS, MAC];

const LINK_RULE: &str = "Common/LinkRule.swift";

/// The arm of `kind` in `performAction`, squeezed.
fn arm_of(file: &str, kind: &str) -> String {
    let code = code_of(file);
    let body = squeezed(body_of(&code, "func performAction("));
    let head = format!("case Int32(FRAMEBIND_REQUEST_{kind}):");
    let rest = body
        .split_once(&head)
        .unwrap_or_else(|| panic!("{file} has {head}"))
        .1;
    let end = rest.find(" case ").or_else(|| rest.find(" default:"));
    rest[..end.expect("another arm follows")].trim().to_owned()
}

/// By path from the shell's sources.
fn swift_files(folder: &str) -> Vec<String> {
    let path: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apple/FramebindHost/Sources/FramebindHost")
        .join(folder);
    let mut files: Vec<String> = fs::read_dir(path)
        .expect("the shell's folder is readable")
        .map(|entry| entry.expect("a folder entry").file_name())
        .filter_map(|name| name.into_string().ok())
        .filter(|name| name.ends_with(".swift"))
        .map(|name| format!("{folder}/{name}"))
        .collect();
    files.sort();
    files
}

fn uses_of(call: &str) -> Vec<(String, usize)> {
    ["Common", "iOS", "macOS"]
        .into_iter()
        .flat_map(swift_files)
        .map(|file| {
            let count = code_of(&file).matches(call).count();
            (file, count)
        })
        .filter(|(_, count)| *count > 0)
        .collect()
}

fn uses(list: &[(&str, usize)]) -> Vec<(String, usize)> {
    list.iter().map(|(f, n)| ((*f).to_owned(), *n)).collect()
}

#[test]
fn the_shells_link_rule_is_cores() {
    let rule = code_of(LINK_RULE);
    let list = URL_SCHEMES.map(|s| format!("\"{s}\"")).join(", ");
    assert!(rule.contains(&format!("schemes: Set<String> = [{list}]")));
    let limit = rule
        .split("maxBytes = ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .expect("the limit");
    assert_eq!(limit.replace('_', ""), MAX_URL_BYTES.to_string());
    let body = squeezed(body_of(&rule, "func url("));
    for part in [
        "bytes.count <= maxBytes",
        "(0x21...0x7e).contains",
        "schemes.contains(String(text[..<colon]))",
        "schemes.contains(scheme)",
        // Foundation rewrites some links.
        "url.absoluteString == text",
        "if scheme == \"https\" || scheme == \"http\" { guard let host = url.host, !host.isEmpty else { return nil } }",
    ] {
        assert!(body.contains(part), "{part}");
    }
}

#[test]
fn a_link_passes_the_rule_first() {
    for (file, refusal) in [(IOS, "refuse()"), (MAC, "NSSound.beep()")] {
        let code = code_of(file);
        let body = squeezed(body_of(&code, "func openLink("));
        let rule = format!("guard let url = LinkRule.url(text) else {{ return {refusal} }}");
        assert!(
            comes_before(&body, &rule, ".open(url)"),
            "{file}: a refused link is told to the user"
        );
    }
}

#[test]
fn nothing_else_opens_a_link() {
    assert_eq!(uses_of(".open("), uses(&[(IOS, 2), (MAC, 1)]));
    assert_eq!(uses_of("URL(string:"), uses(&[(LINK_RULE, 1), (IOS, 1)]));
    assert!(
        arm_of(IOS, "OPEN_APP_SETTINGS")
            .contains("URL(string: UIApplication.openSettingsURLString)")
    );
}

/// The text is not fetched either.
#[test]
fn nothing_starts_while_the_app_is_not_active() {
    for file in ACTIONS {
        for kind in ["OPEN_URL", "SHARE_TEXT"] {
            let arm = arm_of(file, kind);
            assert!(
                arm.starts_with("guard isActive else { return true }"),
                "{file}: {kind}: {arm}"
            );
            assert!(
                comes_before(&arm, "guard isActive", "withCopyText"),
                "{file}: {kind}"
            );
        }
    }
    let settings = arm_of(IOS, "OPEN_APP_SETTINGS");
    assert!(settings.starts_with("guard isActive,"), "{settings}");
    assert!(comes_before(&settings, "guard isActive", ".open("));
    for (file, answer) in [
        (
            IOS,
            "{ window?.windowScene?.activationState == .foregroundActive }",
        ),
        (MAC, "{ NSApplication.shared.isActive }"),
    ] {
        let code = code_of(file);
        assert_eq!(squeezed(body_of(&code, "var isActive: Bool")), answer);
    }
}

/// The share starts after the drain, so the app may have been hidden meanwhile.
#[test]
fn the_macs_share_needs_a_seen_window() {
    let code = code_of(MAC);
    let share = squeezed(body_of(&code, "func startShareMenu("));
    assert!(
        comes_before(
            &share,
            "guard isActive, let window, window.isVisible, !window.isMiniaturized, \
             window.occlusionState.contains(.visible) else { return }",
            "shareMenu.show(text, in: self)"
        ),
        "{share}"
    );
    assert_eq!(uses_of("shareMenu.show("), uses(&[(MAC, 1)]));
    // On every way out, or the Mac would never share again.
    assert!(share.starts_with("{ defer { shareMenu.isOpening = false }"));
}

/// AppKit wants the picker's own `show` on a mouse down, which a share never comes on. So the Mac
/// shows its menu item in a menu, inside a run loop block: in a main-queue block it would hold up
/// every wake and timed lock.
#[test]
fn the_macs_share_menu_holds_nothing_up() {
    let code = code_of(MAC);
    let share = squeezed(body_of(&code, "func share("));
    assert!(
        comes_before(
            &share,
            "RunLoop.main.perform {",
            "self?.startShareMenu(text)"
        ),
        "{share}"
    );
    // A share asked for on a timer must not pile up texts.
    assert!(share.starts_with(
        "{ guard !text.isEmpty, !shareMenu.isOpening else { return } shareMenu.isOpening = true \
         RunLoop.main.perform {"
    ));
    assert!(!code.contains("DispatchQueue"), "no main-queue block");
    assert!(!code.contains("relativeTo:"), "no show off a mouse down");
    let menu = code_of("macOS/ShareMenu.swift");
    let show = squeezed(body_of(&menu, "func show("));
    assert!(
        comes_before(
            &show,
            "menu.addItem(picker.standardShareMenuItem)",
            "menu.popUp(positioning: nil, at: middle, in: view)"
        ),
        "{show}"
    );
    assert_eq!(
        uses_of("NSSharingServicePicker("),
        uses(&[("macOS/ShareMenu.swift", 1)])
    );
}

#[test]
fn the_macs_share_menu_drops_its_text() {
    let menu = code_of("macOS/ShareMenu.swift");
    let show = squeezed(body_of(&menu, "func show("));
    assert!(
        show.contains("if !menu.popUp(positioning: nil, at: middle, in: view) { release() }"),
        "a menu closed with no choice: {show}"
    );
    assert!(show.starts_with("{ close() shown += 1"), "the share before");
    for told in [
        "picker.delegate = self",
        "name: NSWindow.didChangeOcclusionStateNotification, object: view.window)",
    ] {
        assert!(comes_before(&show, told, "menu.popUp("), "{told}");
    }
    let chosen = squeezed(body_of(&menu, "didChoose service:"));
    assert!(
        chosen.starts_with("{ guard picker === open?.picker else { return }"),
        "a picker let go of ends nothing newer"
    );
    assert!(
        chosen.contains("release(ended)"),
        "a service chosen, or none"
    );
    let hidden = squeezed(body_of(&menu, "func occlusionChanged("));
    assert!(
        hidden.contains("close()"),
        "the window is not seen: {hidden}"
    );
    let close = squeezed(body_of(&menu, "func close("));
    assert!(
        comes_before(&close, "release()", "picker.close()"),
        "{close}"
    );
    let release = squeezed(body_of(&menu, "func release()"));
    assert!(release.contains("open = nil"), "{release}");
}

#[test]
fn each_shell_names_every_host_action() {
    for file in ACTIONS {
        let code = code_of(file);
        let body = body_of(&code, "func performAction(");
        for kind in ["OPEN_URL", "SHARE_TEXT", "HAPTIC", "OPEN_APP_SETTINGS"] {
            assert!(
                body.contains(&format!("FRAMEBIND_REQUEST_{kind})")),
                "{file}: {kind}"
            );
        }
        let drain = code_of(&file.replace("PlatformActions", "RequestDrain"));
        let apply = body_of(&drain, "func apply(");
        assert!(
            comes_before(apply, "default:", "performAction(request, session)"),
            "{file}"
        );
    }
}

#[test]
fn the_host_actions_log_nothing() {
    for file in [LINK_RULE, IOS, MAC, "macOS/ShareMenu.swift"] {
        let code = code_of(file);
        for call in [
            "print(",
            "debugPrint(",
            "dump(",
            "fputs",
            "FileHandle",
            "NSLog",
            "os_log",
            "Logger",
            "HostLog",
            "assertionFailure(",
            "preconditionFailure(",
            "fatalError(",
        ] {
            assert!(!code.contains(call), "{file}: {call}");
        }
    }
}
