#if os(macOS)
import AppKit
import FramebindHostFFI

/// Maps AppKit's key events to the header's codes. Modifier keys on their own are not sent.
enum KeyPress {
    /// AppKit's characters for keys such as F1, which are no text.
    private static let functionKeyCharacters: ClosedRange<UInt32> = 0xF700...0xF8FF

    /// The `kVK_*` codes of HIToolbox's `Events.h`. They name a key's place, not its letter.
    private enum VirtualKey {
        static let delete: UInt16 = 0x33  // Backspace
        static let forwardDelete: UInt16 = 0x75
        static let returnKey: UInt16 = 0x24
        static let keypadEnter: UInt16 = 0x4C
        static let tab: UInt16 = 0x30
        static let escape: UInt16 = 0x35
        static let leftArrow: UInt16 = 0x7B
        static let rightArrow: UInt16 = 0x7C
        static let downArrow: UInt16 = 0x7D
        static let upArrow: UInt16 = 0x7E
        static let home: UInt16 = 0x73
        static let end: UInt16 = 0x77
        static let pageUp: UInt16 = 0x74
        static let pageDown: UInt16 = 0x79
        static let contextualMenu: UInt16 = 0x6E  // on PC keyboards
    }

    /// Nil for a key without a code or a character of its own, such as F1.
    static func sample(of event: NSEvent) -> KeySample? {
        let modifiers = modifierBits(event.modifierFlags)
        if let code = code(ofVirtualKey: event.keyCode) {
            return KeySample(key: code, character: 0, modifiers: modifiers, isRepeat: event.isARepeat, soft: false)
        }
        guard let scalar = character(of: event) else { return nil }
        return KeySample(
            key: Int32(FRAMEBIND_KEY_CHARACTER), character: scalar.value, modifiers: modifiers,
            isRepeat: event.isARepeat, soft: false)
    }

    /// The one character of a key down, with Shift applied and no other modifier. With Command held
    /// it is the letter the layout uses for shortcuts, so Command-C is `c` on a Russian keyboard
    /// too.
    static func character(of event: NSEvent) -> Unicode.Scalar? {
        let flags = event.modifierFlags
        let withCommand =
            flags.contains(.command)
            ? event.characters(byApplyingModifiers: flags.intersection([.command, .shift])) : nil
        guard let scalars = (withCommand ?? event.charactersIgnoringModifiers)?.unicodeScalars,
            scalars.count == 1, let scalar = scalars.first, !functionKeyCharacters.contains(scalar.value)
        else { return nil }
        return scalar
    }

    private static func code(ofVirtualKey key: UInt16) -> Int32? {
        switch key {
        case VirtualKey.delete: return Int32(FRAMEBIND_KEY_BACKSPACE)
        case VirtualKey.forwardDelete: return Int32(FRAMEBIND_KEY_DELETE)
        case VirtualKey.returnKey, VirtualKey.keypadEnter: return Int32(FRAMEBIND_KEY_ENTER)
        case VirtualKey.tab: return Int32(FRAMEBIND_KEY_TAB)
        case VirtualKey.escape: return Int32(FRAMEBIND_KEY_ESCAPE)
        case VirtualKey.leftArrow: return Int32(FRAMEBIND_KEY_LEFT)
        case VirtualKey.rightArrow: return Int32(FRAMEBIND_KEY_RIGHT)
        case VirtualKey.upArrow: return Int32(FRAMEBIND_KEY_UP)
        case VirtualKey.downArrow: return Int32(FRAMEBIND_KEY_DOWN)
        case VirtualKey.home: return Int32(FRAMEBIND_KEY_HOME)
        case VirtualKey.end: return Int32(FRAMEBIND_KEY_END)
        case VirtualKey.contextualMenu: return Int32(FRAMEBIND_KEY_CONTEXT_MENU)
        case VirtualKey.pageUp: return Int32(FRAMEBIND_KEY_PAGE_UP)
        case VirtualKey.pageDown: return Int32(FRAMEBIND_KEY_PAGE_DOWN)
        default: return nil
        }
    }

    private static func modifierBits(_ flags: NSEvent.ModifierFlags) -> Int32 {
        var bits: Int32 = 0
        if flags.contains(.shift) { bits |= Int32(FRAMEBIND_MOD_SHIFT) }
        if flags.contains(.control) { bits |= Int32(FRAMEBIND_MOD_CONTROL) }
        if flags.contains(.option) { bits |= Int32(FRAMEBIND_MOD_OPTION) }
        if flags.contains(.command) { bits |= Int32(FRAMEBIND_MOD_COMMAND) }
        return bits
    }
}

/// Remembers which key downs went on to AppKit, so that their repeats and ups go the same way.
/// AppKit sends no up for a key released while Command is held. The key's next down replaces that
/// record.
final class HeldKeys {
    private var held: [UInt16: Bool] = [:]

    /// Records a first down and says whether it goes on to AppKit. A repeat of a down the app took
    /// never does, since AppKit would beep for each one.
    func passesOn(keyCode: UInt16, taken: Bool, isRepeat: Bool) -> Bool {
        if isRepeat, let downWentOn = held[keyCode] {
            return downWentOn && !taken
        }
        held[keyCode] = !taken
        return !taken
    }

    /// Whether the up goes on to AppKit.
    func end(keyCode: UInt16) -> Bool {
        held.removeValue(forKey: keyCode) ?? true
    }

    /// The window lost the keys, and no up comes for the keys that are down.
    func releaseAll() {
        held.removeAll()
    }
}
#endif
