#if os(macOS)
import AppKit
import FramebindHostFFI

/// An item of the Edit menu: its bit of `framebind_host_menu_enabled`, its code for
/// `FRAMEBIND_EDIT_MENU`, and the letter of its Command key.
enum EditItem {
    case cut, copy, paste, selectAll

    var bit: Int32 {
        switch self {
        case .cut: return Int32(FRAMEBIND_MENU_ENABLED_CUT)
        case .copy: return Int32(FRAMEBIND_MENU_ENABLED_COPY)
        case .paste: return Int32(FRAMEBIND_MENU_ENABLED_PASTE)
        case .selectAll: return Int32(FRAMEBIND_MENU_ENABLED_SELECT_ALL)
        }
    }

    var code: Int32 {
        switch self {
        case .cut: return Int32(FRAMEBIND_MENU_CUT)
        case .copy: return Int32(FRAMEBIND_MENU_COPY)
        case .paste: return Int32(FRAMEBIND_MENU_PASTE)
        case .selectAll: return Int32(FRAMEBIND_MENU_SELECT_ALL)
        }
    }

    var letter: Unicode.Scalar {
        switch self {
        case .cut: return "x"
        case .copy: return "c"
        case .paste: return "v"
        case .selectAll: return "a"
        }
    }
}

/// The menu bar's items that the host view answers (`MainMenu.swift`). Rust says which do something
/// now, and an item does nothing without its word, whoever sends the action. A password's Cut and
/// Copy are never among them (D-SEC-21).
extension HostView: NSMenuItemValidation {
    @objc func cut(_ sender: Any?) { perform(.cut) }

    @objc func copy(_ sender: Any?) { perform(.copy) }

    override func selectAll(_ sender: Any?) { perform(.selectAll) }

    /// Hides or shows the app's sidebar: the key Control-Command-S, sent as the keyboard sends it.
    @objc func toggleSidebar(_ sender: Any?) {
        guard isEnabled(Int32(FRAMEBIND_MENU_ENABLED_SIDEBAR)) else { return NSSound.beep() }
        sendKey("s", modifiers: Int32(FRAMEBIND_MOD_CONTROL) | Int32(FRAMEBIND_MOD_COMMAND))
    }

    /// Goes back as Command-[ does, while the app has a page to go back from.
    @objc func goBack(_ sender: Any?) {
        guard isEnabled(Int32(FRAMEBIND_MENU_ENABLED_BACK)) else { return NSSound.beep() }
        sendKey("[", modifiers: Int32(FRAMEBIND_MOD_COMMAND))
    }

    /// Carries out an Edit item: on the focused field, or, with no field focused, as the app's own
    /// shortcut. One call to Rust, never both.
    func perform(_ item: EditItem) {
        guard isEnabled(item.bit), let session else { return NSSound.beep() }
        if session.editorInfo() != nil {
            afterCall?(session.imeEdit(op: Int32(FRAMEBIND_EDIT_MENU), units: [], a: Int64(item.code)))
        } else {
            sendKey(item.letter, modifiers: Int32(FRAMEBIND_MOD_COMMAND))
        }
    }

    /// `NSResponder`'s action of macOS 15.2, named so that an older system has no such item.
    private static let showWritingTools = NSSelectorFromString("showWritingTools:")

    /// Whether this view has the keys: the first responder of the key window. AppKit looks for an
    /// action in the main window too, so without this an item would act on a field behind the
    /// About panel.
    private var holdsTheKeys: Bool {
        window?.isKeyWindow == true && window?.firstResponder === self
    }

    /// Whether the item with `bit` does something now.
    func isEnabled(_ bit: Int32) -> Bool {
        guard holdsTheKeys, let session else { return false }
        return session.menuEnabled & UInt32(bit) != 0
    }

    /// The items of the menu bar this view answers; any other item it is asked about stays as
    /// AppKit has it.
    func validateMenuItem(_ menuItem: NSMenuItem) -> Bool {
        let bit: Int32
        switch menuItem.action {
        case #selector(cut(_:)): bit = EditItem.cut.bit
        case #selector(copy(_:)): bit = EditItem.copy.bit
        case #selector(paste(_:)): bit = EditItem.paste.bit
        case #selector(selectAll(_:)): bit = EditItem.selectAll.bit
        case #selector(toggleSidebar(_:)): bit = Int32(FRAMEBIND_MENU_ENABLED_SIDEBAR)
        case #selector(goBack(_:)): bit = Int32(FRAMEBIND_MENU_ENABLED_BACK)
        case Self.showWritingTools: return takesWritingTools
        default: return true
        }
        return isEnabled(bit)
    }

    /// Whether Writing Tools may be offered: AppKit adds their items to a menu titled Edit, with an
    /// action every responder has. Only for a focused field that does not refuse them (a secret and
    /// a field that allows no copy do, D-SEC-22).
    private var takesWritingTools: Bool {
        guard holdsTheKeys, let info = session?.editorInfo() else { return false }
        return !info.has(Int32(FRAMEBIND_EDITOR_NO_WRITING_TOOLS))
    }

    /// Whether the item was chosen by a key that is held down: AppKit sends the item again for each
    /// of the system's repeats, and only the event says so.
    private var isHeldKey: Bool {
        guard let event = NSApplication.shared.currentEvent, event.type == .keyDown else { return false }
        return event.isARepeat
    }

    /// Sends a Command key as the keyboard would, a repeat as a repeat: the app's shortcuts run once
    /// for a held key. A first press nothing takes beeps.
    private func sendKey(_ letter: Unicode.Scalar, modifiers: Int32) {
        let held = isHeldKey
        let taken = onKey?(
            KeySample(
                key: Int32(FRAMEBIND_KEY_CHARACTER), character: letter.value, modifiers: modifiers,
                isRepeat: held, soft: false))
        if taken != true, !held { NSSound.beep() }
    }
}
#endif
