#if os(iOS)
import FramebindHostFFI
import UIKit

/// Maps UIKit's key presses to the header's codes.
enum KeyPress {
    /// Gives each press to `send`, which is true when the app took it. `send` can move the first
    /// responder, so this keeps no state of the view open meanwhile. UIKit is documented to send a
    /// held key once, so `isRepeat` is always false. Not checked on a device.
    static func begin(_ presses: Set<UIPress>, send: (KeySample) -> Bool) -> [KeyBegin] {
        presses.map { press in
            guard let mapped = map(press), let usage = press.key?.keyCode.rawValue else {
                return KeyBegin(press: press, usage: nil, taken: false)
            }
            let sample = KeySample(
                key: mapped.key, character: mapped.character, modifiers: mapped.modifiers,
                isRepeat: false, soft: false)
            return KeyBegin(press: press, usage: usage, taken: send(sample))
        }
    }

    /// Nil for a press without a key, and for a key without a code or a character of its own, such
    /// as Shift.
    static func map(_ press: UIPress) -> (key: Int32, character: UInt32, modifiers: Int32)? {
        guard let key = press.key else { return nil }
        let modifiers = modifierBits(key.modifierFlags)
        if let code = code(of: key.keyCode) { return (code, 0, modifiers) }
        // The character with Shift and no other modifier. Not checked on Mac Catalyst.
        let scalars = key.charactersIgnoringModifiers.unicodeScalars
        guard scalars.count == 1, let scalar = scalars.first else { return nil }
        return (Int32(FRAMEBIND_KEY_CHARACTER), scalar.value, modifiers)
    }

    private static func code(of usage: UIKeyboardHIDUsage) -> Int32? {
        switch usage {
        case .keyboardDeleteOrBackspace: return Int32(FRAMEBIND_KEY_BACKSPACE)
        case .keyboardDeleteForward: return Int32(FRAMEBIND_KEY_DELETE)
        case .keyboardReturnOrEnter, .keypadEnter: return Int32(FRAMEBIND_KEY_ENTER)
        case .keyboardTab: return Int32(FRAMEBIND_KEY_TAB)
        case .keyboardEscape: return Int32(FRAMEBIND_KEY_ESCAPE)
        case .keyboardLeftArrow: return Int32(FRAMEBIND_KEY_LEFT)
        case .keyboardRightArrow: return Int32(FRAMEBIND_KEY_RIGHT)
        case .keyboardUpArrow: return Int32(FRAMEBIND_KEY_UP)
        case .keyboardDownArrow: return Int32(FRAMEBIND_KEY_DOWN)
        case .keyboardHome: return Int32(FRAMEBIND_KEY_HOME)
        case .keyboardEnd: return Int32(FRAMEBIND_KEY_END)
        case .keyboardApplication: return Int32(FRAMEBIND_KEY_CONTEXT_MENU)
        case .keyboardPageUp: return Int32(FRAMEBIND_KEY_PAGE_UP)
        case .keyboardPageDown: return Int32(FRAMEBIND_KEY_PAGE_DOWN)
        default: return nil
        }
    }

    private static func modifierBits(_ flags: UIKeyModifierFlags) -> Int32 {
        var bits: Int32 = 0
        if flags.contains(.shift) { bits |= Int32(FRAMEBIND_MOD_SHIFT) }
        if flags.contains(.control) { bits |= Int32(FRAMEBIND_MOD_CONTROL) }
        if flags.contains(.alternate) { bits |= Int32(FRAMEBIND_MOD_OPTION) }
        if flags.contains(.command) { bits |= Int32(FRAMEBIND_MOD_COMMAND) }
        return bits
    }
}

/// A press, its key's usage number and whether the app took it.
struct KeyBegin {
    let press: UIPress
    let usage: Int?
    let taken: Bool
}

/// Remembers which key presses went on to UIKit, so that their ends go there too. The host view and
/// the text input view share one, since the first responder can move while a key is down.
final class HeldKeys {
    /// Whether UIKit got the press, by usage number.
    private var held: [Int: Bool] = [:]

    /// Returns the presses the app did not take, which go on to `super`.
    func record(_ begins: [KeyBegin]) -> Set<UIPress> {
        var passOn = Set<UIPress>()
        for begin in begins {
            if let usage = begin.usage {
                held[usage] = (held[usage] ?? false) || !begin.taken
            }
            if !begin.taken { passOn.insert(begin.press) }
        }
        return passOn
    }

    /// Returns the presses whose begin UIKit got, which go on to `super`.
    func end(_ presses: Set<UIPress>) -> Set<UIPress> {
        var passOn = Set<UIPress>()
        for press in presses {
            guard let usage = press.key?.keyCode.rawValue else {
                passOn.insert(press)
                continue
            }
            if held.removeValue(forKey: usage) ?? true { passOn.insert(press) }
        }
        return passOn
    }

    /// No end comes for the keys that are down: the view lost the focus or the scene is inactive.
    func releaseAll() {
        held.removeAll()
    }
}
#endif
