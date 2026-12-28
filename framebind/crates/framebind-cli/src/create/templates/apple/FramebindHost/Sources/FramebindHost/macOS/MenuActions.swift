#if os(macOS)
import AppKit
import FramebindHostFFI

/// An item of the Edit menu: its enabled bit, its code for Rust and the letter of its Command key.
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

/// The menu bar items that the host view answers. Rust says which of them do something now, and a
/// secret field has neither Cut nor Copy.
extension HostView: NSMenuItemValidation {
    @objc func cut(_ sender: Any?) { perform(.cut) }

    @objc func copy(_ sender: Any?) { perform(.copy) }

    override func selectAll(_ sender: Any?) { perform(.selectAll) }

    /// Sent to the app as Control-Command-S.
    @objc func toggleSidebar(_ sender: Any?) {
        guard isEnabled(Int32(FRAMEBIND_MENU_ENABLED_SIDEBAR)) else { return NSSound.beep() }
        sendKey("s", modifiers: Int32(FRAMEBIND_MOD_CONTROL) | Int32(FRAMEBIND_MOD_COMMAND))
    }

    /// Sent to the app as Command-[.
    @objc func goBack(_ sender: Any?) {
        guard isEnabled(Int32(FRAMEBIND_MENU_ENABLED_BACK)) else { return NSSound.beep() }
        sendKey("[", modifiers: Int32(FRAMEBIND_MOD_COMMAND))
    }

    /// Runs an Edit item on the focused field, or without one as the app's own Command shortcut.
    func perform(_ item: EditItem) {
        guard isEnabled(item.bit), let session else { return NSSound.beep() }
        if session.editorInfo() != nil {
            afterCall?(session.imeEdit(op: Int32(FRAMEBIND_EDIT_MENU), units: [], a: Int64(item.code)))
        } else {
            sendKey(item.letter, modifiers: Int32(FRAMEBIND_MOD_COMMAND))
        }
    }

    /// An action of macOS 15.2, by name for older systems.
    private static let showWritingTools = NSSelectorFromString("showWritingTools:")

    /// AppKit looks for an action in the main window too. Without this check an item would act on a
    /// field behind the About panel.
    private var holdsTheKeys: Bool {
        window?.isKeyWindow == true && window?.firstResponder === self
    }

    func isEnabled(_ bit: Int32) -> Bool {
        guard holdsTheKeys, let session else { return false }
        return session.menuEnabled & UInt32(bit) != 0
    }

    /// Any item that is not the app's stays as AppKit has it.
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

    /// AppKit adds the Writing Tools items to the Edit menu by itself. They are enabled only for a
    /// focused field that allows them.
    private var takesWritingTools: Bool {
        guard holdsTheKeys, let info = session?.editorInfo() else { return false }
        return !info.has(Int32(FRAMEBIND_EDITOR_NO_WRITING_TOOLS))
    }

    /// AppKit runs an item again for each repeat of a held key.
    private var isHeldKey: Bool {
        guard let event = NSApplication.shared.currentEvent, event.type == .keyDown else { return false }
        return event.isARepeat
    }

    /// Sends a Command key as the keyboard would. A first press that nothing takes beeps.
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
