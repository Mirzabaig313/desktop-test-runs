//! The host actions of the two Swift shells, read as text: the shell's link rule is core's, every
//! link passes it before it is opened, nothing starts while the app is not active, each drain
//! hands the four kinds on, and nothing is logged.

use std::fs;
use std::path::{Path, PathBuf};

use framebind_core::{MAX_URL_BYTES, URL_SCHEMES};

mod shell_code;

use shell_code::{body_of, code_of, comes_before, squeezed};

const IOS: &str = "iOS/PlatformActions.swift";
const MAC: &str = "macOS/PlatformActions.swift";

/// The two shells' files of host actions.
const ACTIONS: [&str; 2] = [IOS, MAC];

const LINK_RULE: &str = "Common/LinkRule.swift";

/// The code of `file`'s arm of `kind` in `performAction`, up to the next `case`, squeezed.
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

/// Every Swift file under `folder` of the shell, by its path from the shell's sources.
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

/// The files of the whole shell whose code holds `call`, each with how often.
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
        // Foundation rewrites some links; what opens is what was checked.
        "url.absoluteString == text",
        // A web link names a host.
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

/// The only opens of the shell: the link of each platform and the iPhone's settings page. A `URL`
/// is made from a text only by the rule and for that page.
#[test]
fn nothing_else_opens_a_link() {
    assert_eq!(uses_of(".open("), uses(&[(IOS, 2), (MAC, 1)]));
    assert_eq!(uses_of("URL(string:"), uses(&[(LINK_RULE, 1), (IOS, 1)]));
    assert!(
        arm_of(IOS, "OPEN_APP_SETTINGS")
            .contains("URL(string: UIApplication.openSettingsURLString)")
    );
}

/// A link, a share and the settings page start only while the app is active, and the text is not
/// even fetched before that is known.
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

/// The Mac's share starts after the drain, so what it starts on is looked at again: core's drop on
/// hide no longer reaches it.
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

/// AppKit asks for the picker's own `show` on a mouse down, and a share never comes on one: the
/// Mac shows the picker's menu item in a menu. The menu tracks inside a run loop block, since one
/// tracked in a main-queue block holds up every wake and timed lock until it closes.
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
    // One share waits or tracks at a time, so a share asked for on a timer piles up no text.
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

/// The picker holds the text, so the menu lets go of it on every way it ends.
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
