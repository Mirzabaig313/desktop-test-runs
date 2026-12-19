#if os(macOS)
import AppKit
import FramebindHostFFI

/// The one mapping from AppKit's key events to the header's codes. The view calls it from
/// `keyDown` and decides nothing: Rust says whether the app took the key, and a key it did not
/// take goes on to `super`.
///
/// A modifier key on its own (`flagsChanged`) has no code in the header and is never sent; the
/// modifiers held travel as bits with each key. The header has no key up either: `keyUp` only
/// follows where the key's down went (`HeldKeys`).
enum KeyPress {
    /// AppKit's private-use range for function keys (`NSUpArrowFunctionKey` is U+F700): the
    /// character of a key such as F1 or Help, which is no text.
    private static let functionKeyCharacters: ClosedRange<UInt32> = 0xF700...0xF8FF

    /// The virtual key codes this mapping names, from HIToolbox's `Events.h` (`kVK_*`). A virtual
    /// key code names a key's place, whatever the keyboard layout.
    private enum VirtualKey {
        static let delete: UInt16 = 0x33  // kVK_Delete, the Backspace key
        static let forwardDelete: UInt16 = 0x75  // kVK_ForwardDelete
        static let returnKey: UInt16 = 0x24  // kVK_Return
        static let keypadEnter: UInt16 = 0x4C  // kVK_ANSI_KeypadEnter
        static let tab: UInt16 = 0x30  // kVK_Tab
        static let escape: UInt16 = 0x35  // kVK_Escape
        static let leftArrow: UInt16 = 0x7B  // kVK_LeftArrow
        static let rightArrow: UInt16 = 0x7C  // kVK_RightArrow
        static let downArrow: UInt16 = 0x7D  // kVK_DownArrow
        static let upArrow: UInt16 = 0x7E  // kVK_UpArrow
        static let home: UInt16 = 0x73  // kVK_Home
        static let end: UInt16 = 0x77  // kVK_End
        static let pageUp: UInt16 = 0x74  // kVK_PageUp
        static let pageDown: UInt16 = 0x79  // kVK_PageDown
        static let contextualMenu: UInt16 = 0x6E  // kVK_ContextualMenu, on PC keyboards
    }

    /// The key down as `framebind_host_key` takes it, or nil for a key that has neither a code
    /// nor exactly one character outside the function-key range (F1, Help). A key with a code of
    /// its own sends 0 as its character, as the header says. `isARepeat` is the repeat flag:
    /// AppKit sends a `keyDown` for each of the system's repeats of a held key.
    ///
    /// The character is `character(of:)`'s.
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

    /// The one character a key down stands for, nil when there is none, when there are several and
    /// for a function key. It is read for a key down only.
    ///
    /// It is `charactersIgnoringModifiers`, which AppKit documents as the key's characters with
    /// Shift applied and no other modifier: Option-e, a dead key on a US layout, gives "e", so it
    /// is sent as `e` with the Option bit. With Command held it is what the layout gives for the
    /// key with Command (and Shift): a layout that is not Latin gives its Latin letter there, so
    /// Command-C is `c` on a Russian keyboard too, and every Latin layout gives its own letter.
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

    /// Shift, Control, Option and Command as the header's bits; Caps Lock and Fn are not sent.
    private static func modifierBits(_ flags: NSEvent.ModifierFlags) -> Int32 {
        var bits: Int32 = 0
        if flags.contains(.shift) { bits |= Int32(FRAMEBIND_MOD_SHIFT) }
        if flags.contains(.control) { bits |= Int32(FRAMEBIND_MOD_CONTROL) }
        if flags.contains(.option) { bits |= Int32(FRAMEBIND_MOD_OPTION) }
        if flags.contains(.command) { bits |= Int32(FRAMEBIND_MOD_COMMAND) }
        return bits
    }
}

/// Which keys went on to AppKit at their down, so their repeats and their up go the same way. A
/// key not recorded always goes on. AppKit sends no key up for a key let go while Command is held,
/// so a record can stay behind; the key's next down (not a repeat) writes it again, so a stale
/// record misroutes nothing but that one up.
final class HeldKeys {
    /// The virtual key codes of the keys down, each with whether AppKit got its down.
    private var held: [UInt16: Bool] = [:]

    /// Whether a key down goes on to AppKit, given whether the app took it, and records where a
    /// first down went. A repeat of a down the app took never goes on, even when the app does not
    /// take the repeat (a held Escape went back once, and its repeats are passed by the key rule):
    /// AppKit would beep for each. A repeat of a down that went on goes on unless the app takes it.
    /// A repeat keeps the record. A repeat with no record (the keys were forgotten while it was
    /// held) counts as a first down.
    func passesOn(keyCode: UInt16, taken: Bool, isRepeat: Bool) -> Bool {
        if isRepeat, let downWentOn = held[keyCode] {
            return downWentOn && !taken
        }
        held[keyCode] = !taken
        return !taken
    }

    /// Whether the up of `keyCode` goes on to AppKit: its down did, or it was not recorded.
    func end(keyCode: UInt16) -> Bool {
        held.removeValue(forKey: keyCode) ?? true
    }

    /// Forgets every key: the window stopped being key, and no up comes for the keys down.
    func releaseAll() {
        held.removeAll()
    }
}
#endif
