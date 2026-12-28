//! The menu bar and the right click of the Mac's Swift shell, read as text.

mod shell_code;

use shell_code::{body_of, comes_before, squeezed};

fn code_of(file: &str) -> String {
    shell_code::code_of(&format!("macOS/{file}"))
}

/// What the action of an Edit item lacks. It asks Rust, then takes the field's route or the key's.
fn action_gaps(code: &str) -> Vec<&'static str> {
    let body = body_of(code, "func perform(");
    let mut gaps = Vec::new();
    if !comes_before(body, "guard", "isEnabled(") {
        gaps.push("the guard");
    }
    for call in ["FRAMEBIND_EDIT_MENU", "sendKey("] {
        if body.matches(call).count() != 1 || !comes_before(body, "isEnabled(", call) {
            gaps.push(call);
        }
    }
    let (field, key) = body.split_once("} else {").unwrap_or((body, ""));
    if !field.contains("FRAMEBIND_EDIT_MENU") || !key.contains("sendKey(") {
        gaps.push("one route");
    }
    gaps
}

#[test]
fn an_edit_item_asks_rust_and_acts_once() {
    let code = code_of("MenuActions.swift");
    assert_eq!(action_gaps(&code), Vec::<&str>::new());
    for (head, item) in [
        ("func cut(", "perform(.cut)"),
        ("func copy(", "perform(.copy)"),
        ("override func selectAll(", "perform(.selectAll)"),
    ] {
        assert!(body_of(&code, head).contains(item), "{head}");
    }
    let paste = code_of("TextInputView.swift");
    let paste = body_of(&paste, "func paste(");
    assert!(comes_before(
        paste,
        "pasteActionRuns = true",
        "perform(.paste)"
    ));
}

#[test]
fn a_lost_gate_of_an_item_is_found() {
    let code = code_of("MenuActions.swift");
    let open = code.replacen(
        "guard isEnabled(item.bit), let session",
        "if let session",
        1,
    );
    assert!(action_gaps(&open).contains(&"the guard"));
    let both = code.replacen("} else {", "}\n do {", 1);
    assert!(action_gaps(&both).contains(&"one route"));
}

#[test]
fn a_wrapped_call_reads_as_one_line() {
    let wrapped = "menu.addItem(\n    withTitle: \"A\", action: nil,\n    keyEquivalent: \"a\"\n)";
    let one_line = r#"menu.addItem(withTitle: "A", action: nil, keyEquivalent: "a")"#;
    assert_eq!(squeezed(wrapped), one_line);
    assert_eq!(squeezed("[\n    .shift, .command\n]"), "[.shift, .command]");
}

fn each_between<'a>(code: &'a str, start: &str, close: &str) -> Vec<&'a str> {
    code.split(start)
        .skip(1)
        .map(|rest| rest.split(close).next().unwrap_or(""))
        .collect()
}

#[test]
fn each_edit_item_has_its_bit_code_and_letter() {
    let code = code_of("MenuActions.swift");
    for (head, rows) in [
        (
            "var bit:",
            [
                "cut: return Int32(FRAMEBIND_MENU_ENABLED_CUT)",
                "copy: return Int32(FRAMEBIND_MENU_ENABLED_COPY)",
                "paste: return Int32(FRAMEBIND_MENU_ENABLED_PASTE)",
                "selectAll: return Int32(FRAMEBIND_MENU_ENABLED_SELECT_ALL)",
            ],
        ),
        (
            "var code:",
            [
                "cut: return Int32(FRAMEBIND_MENU_CUT)",
                "copy: return Int32(FRAMEBIND_MENU_COPY)",
                "paste: return Int32(FRAMEBIND_MENU_PASTE)",
                "selectAll: return Int32(FRAMEBIND_MENU_SELECT_ALL)",
            ],
        ),
        (
            "var letter:",
            [
                r#"cut: return "x""#,
                r#"copy: return "c""#,
                r#"paste: return "v""#,
                r#"selectAll: return "a""#,
            ],
        ),
    ] {
        let body = body_of(&code, head);
        let found: Vec<&str> = each_between(body, "case .", "\n")
            .into_iter()
            .map(str::trim)
            .collect();
        assert_eq!(found, rows, "{head}");
    }
}

#[test]
fn each_selector_validates_its_own_item() {
    let code = code_of("MenuActions.swift");
    let validate = squeezed(body_of(&code, "func validateMenuItem("));
    let rows: Vec<&str> = each_between(&validate, "case ", " case ")
        .into_iter()
        .map(|row| row.split(" default:").next().unwrap_or("").trim())
        .collect();
    assert_eq!(
        rows,
        [
            "#selector(cut(_:)): bit = EditItem.cut.bit",
            "#selector(copy(_:)): bit = EditItem.copy.bit",
            "#selector(paste(_:)): bit = EditItem.paste.bit",
            "#selector(selectAll(_:)): bit = EditItem.selectAll.bit",
            "#selector(toggleSidebar(_:)): bit = Int32(FRAMEBIND_MENU_ENABLED_SIDEBAR)",
            "#selector(goBack(_:)): bit = Int32(FRAMEBIND_MENU_ENABLED_BACK)",
            "Self.showWritingTools: return takesWritingTools",
        ]
    );
    // The rest is AppKit's.
    assert!(validate.contains("default: return true }"));
    assert!(validate.ends_with("return isEnabled(bit) }"));
}

#[test]
fn an_item_acts_only_in_the_key_window() {
    // The About panel can be in front.
    let code = code_of("MenuActions.swift");
    let key = squeezed(body_of(&code, "var holdsTheKeys"));
    assert_eq!(
        key,
        "{ window?.isKeyWindow == true && window?.firstResponder === self }"
    );
    let enabled = squeezed(body_of(&code, "func isEnabled("));
    assert_eq!(
        enabled,
        "{ guard holdsTheKeys, let session else { return false } \
         return session.menuEnabled & UInt32(bit) != 0 }"
    );
    assert!(body_of(&code, "var takesWritingTools").contains("guard holdsTheKeys,"));
}

#[test]
fn the_sidebar_and_back_ask_before_they_send() {
    let code = code_of("MenuActions.swift");
    for (head, body) in [
        (
            "func toggleSidebar(",
            r#"{ guard isEnabled(Int32(FRAMEBIND_MENU_ENABLED_SIDEBAR)) else { return NSSound.beep() } sendKey("s", modifiers: Int32(FRAMEBIND_MOD_CONTROL) | Int32(FRAMEBIND_MOD_COMMAND)) }"#,
        ),
        (
            "func goBack(",
            r#"{ guard isEnabled(Int32(FRAMEBIND_MENU_ENABLED_BACK)) else { return NSSound.beep() } sendKey("[", modifiers: Int32(FRAMEBIND_MOD_COMMAND)) }"#,
        ),
    ] {
        assert_eq!(squeezed(body_of(&code, head)), body, "{head}");
    }
}

#[test]
fn a_held_key_is_sent_as_a_repeat() {
    let code = code_of("MenuActions.swift");
    let held = squeezed(body_of(&code, "var isHeldKey"));
    assert_eq!(
        held,
        "{ guard let event = NSApplication.shared.currentEvent, event.type == .keyDown \
         else { return false } return event.isARepeat }"
    );
    let send = squeezed(body_of(&code, "func sendKey("));
    assert!(send.contains("let held = isHeldKey"));
    assert!(send.contains("isRepeat: held,"));
    assert!(send.contains("if taken != true, !held { NSSound.beep() }"));
}

/// The rows that `head` adds, as title, action, key and modifiers. A separator is "---".
fn menu_rows(code: &str, head: &str) -> Vec<String> {
    let body = squeezed(body_of(code, head));
    let mut rows = Vec::new();
    for part in body.split("menu.addItem(").skip(1) {
        if part.starts_with(".separator()") {
            rows.push("---".to_owned());
            continue;
        }
        let item = part.strip_prefix("withTitle: ").expect("a titled item");
        let (title, rest) = item.split_once(", action: ").expect("an action");
        let (action, rest) = rest.split_once(", keyEquivalent: ").expect("a key");
        let (key, rest) = rest.split_once(')').expect("the call ends");
        let mask = rest
            .split_once("keyEquivalentModifierMask = [")
            .map_or("", |(_, mask)| mask.split(']').next().unwrap_or(""));
        rows.push(format!("{title} {action} {key} [{mask}]"));
    }
    rows
}

#[test]
fn each_menu_has_its_rows() {
    let code = code_of("MainMenu.swift");
    for (head, rows) in [
        (
            "func appMenu(",
            vec![
                r#""About \(name)" #selector(NSApplication.orderFrontStandardAboutPanel(_:)) "" []"#,
                "---",
                r#""Hide \(name)" #selector(NSApplication.hide(_:)) "h" []"#,
                r#""Hide Others" #selector(NSApplication.hideOtherApplications(_:)) "h" [.option, .command]"#,
                r#""Show All" #selector(NSApplication.unhideAllApplications(_:)) "" []"#,
                "---",
                r#""Quit \(name)" #selector(NSApplication.terminate(_:)) "q" []"#,
            ],
        ),
        (
            "func fileMenu(",
            vec![r#""Close" #selector(NSWindow.performClose(_:)) "w" []"#],
        ),
        (
            "func editMenu(",
            vec![
                r#""Undo" nil "z" []"#,
                r#""Redo" nil "z" [.shift, .command]"#,
                "---",
                r#""Cut" #selector(HostView.cut(_:)) "x" []"#,
                r#""Copy" #selector(HostView.copy(_:)) "c" []"#,
                r#""Paste" #selector(HostView.paste(_:)) "v" []"#,
                r#""Select All" #selector(HostView.selectAll(_:)) "a" []"#,
            ],
        ),
        (
            "func viewMenu(",
            vec![
                r#""Back" #selector(HostView.goBack(_:)) "[" []"#,
                "---",
                r#""Show/Hide Sidebar" #selector(HostView.toggleSidebar(_:)) "s" [.control, .command]"#,
                r#""Enter Full Screen" #selector(NSWindow.toggleFullScreen(_:)) "f" [.control, .command]"#,
            ],
        ),
        (
            "func windowMenu(",
            vec![
                r#""Minimize" #selector(NSWindow.performMiniaturize(_:)) "m" []"#,
                r#""Zoom" #selector(NSWindow.performZoom(_:)) "" []"#,
                "---",
                r#""Bring All to Front" #selector(NSApplication.arrangeInFront(_:)) "" []"#,
            ],
        ),
    ] {
        assert_eq!(menu_rows(&code, head), rows, "{head}");
    }
    assert!(!code.contains(".target"), "the responder chain finds each");
    let order: Vec<&str> = each_between(body_of(&code, "static func install("), "add(", ", to:");
    assert_eq!(
        order,
        [
            "appMenu(appName)",
            "fileMenu()",
            "editMenu()",
            "viewMenu()",
            "window",
            "help"
        ]
    );
}

#[test]
fn the_app_installs_its_menu_and_hears_the_click() {
    let app = code_of("HostApp.swift");
    let run = body_of(&app, "static func run(");
    assert!(comes_before(
        run,
        "application.delegate = delegate",
        "MainMenu.install(in: application, appName: appName)"
    ));
    assert!(comes_before(run, "MainMenu.install(", "application.run()"));
    let click = squeezed(body_of(&app, "view.onSecondaryClick ="));
    assert!(click.contains(
        "self?.afterCall(session.secondaryClick(xPixels: x, yPixels: y, timeNanoseconds: time))"
    ));
}

#[test]
fn closing_the_window_ends_the_app() {
    let app = code_of("HostApp.swift");
    let ends = squeezed(body_of(
        &app,
        "func applicationShouldTerminateAfterLastWindowClosed(",
    ));
    assert_eq!(ends, "{ true }");
}

#[test]
fn the_context_menu_key_goes_to_rust_first() {
    let code = code_of("HostView.swift");
    let body = squeezed(body_of(&code, "func contextMenuKeyDown("));
    assert!(comes_before(
        &body,
        "FRAMEBIND_KEY_CONTEXT_MENU",
        "super.contextMenuKeyDown("
    ));
    assert!(body.contains("isRepeat: event.isARepeat"));
}

#[test]
fn a_secret_is_offered_no_writing_tools() {
    // AppKit adds Writing Tools to the Edit menu.
    let code = code_of("MenuActions.swift");
    let validate = body_of(&code, "func validateMenuItem(");
    assert!(comes_before(
        validate,
        "Self.showWritingTools",
        "return takesWritingTools"
    ));
    let rule = body_of(&code, "var takesWritingTools");
    assert!(comes_before(
        rule,
        "session?.editorInfo()",
        "!info.has(Int32(FRAMEBIND_EDITOR_NO_WRITING_TOOLS))"
    ));
}

#[test]
fn the_menu_code_reads_no_pasteboard_and_logs_nothing() {
    for file in ["MenuActions.swift", "MainMenu.swift"] {
        let code = code_of(file);
        for call in ["NSPasteboard", "NSLog", "print(", "os_log", "Logger"] {
            assert!(!code.contains(call), "{file} has {call}");
        }
    }
}

#[test]
fn a_right_click_is_one_call() {
    let code = code_of("PointerInput.swift");
    for head in ["override func rightMouseDown(", "override func mouseDown("] {
        assert_eq!(
            body_of(&code, head).matches("secondaryClick(").count(),
            1,
            "{head}"
        );
    }
    let click = squeezed(body_of(&code, "func secondaryClick("));
    assert!(
        click.starts_with(
            "{ if let window, !window.isKeyWindow { NSApplication.shared.activate() \
             window.makeKeyAndOrderFront(nil) }"
        ),
        "a menu that opens needs the keys"
    );
    assert!(comes_before(
        &click,
        "window.makeFirstResponder(self)",
        "onSecondaryClick?("
    ));
    let control = body_of(&code, "override func mouseDown(");
    assert!(comes_before(control, "secondaryClick(", "return"));
    assert!(comes_before(control, "return", "sendTouch("));
    assert_eq!(code.matches("onSecondaryClick?(").count(), 1);
    assert!(!code.contains("rightMouseUp"), "the way up sends nothing");
}

#[test]
fn resting_fingers_are_told_before_momentum_is_dropped() {
    let code = code_of("ScrollInput.swift");
    let body = body_of(&code, "override func scrollWheel(");
    assert!(comes_before(body, ".mayBegin", "momentumPhase"));
    assert!(
        comes_before(
            body_of(&code, "func fingersRested("),
            "cancelScroll()",
            "ScrollInputPhase.touchDown"
        ),
        "a scroll whose end was lost ends first"
    );
}

#[test]
fn a_command_key_is_read_as_the_layout_gives_it() {
    // With Command, a layout that is not Latin gives the Latin letter.
    let code = code_of("KeyPresses.swift");
    let body = body_of(&code, "static func character(");
    assert!(comes_before(
        body,
        ".command",
        "characters(byApplyingModifiers:"
    ));
    let input = code_of("TextInputView.swift");
    let route = body_of(&input, "func passToTextInput(");
    assert!(route.contains("KeyPress.character("));
    assert!(!route.contains("charactersIgnoringModifiers"));
}
