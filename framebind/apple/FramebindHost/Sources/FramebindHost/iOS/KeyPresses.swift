#if os(iOS)
import FramebindHostFFI
import UIKit

/// The one mapping from UIKit's key presses to the header's codes. A view calls it from
/// `pressesBegan` and decides nothing: Rust says whether the app took the press (design 5.15),
/// and a press it did not take goes on to `super`.
enum KeyPress {
    /// The presses of a `pressesBegan`, each given to Rust through `send` (true when the app took
    /// it) with the result in the order of the set. It reads and writes no state of the view: `send`
    /// may run the after-call step, which can move the first responder, so nothing is held open
    /// while it runs. `isRepeat` is always false: UIKit sends `pressesBegan` once for a held key
    /// (design 5.9), so no repeat reaches the app until the probe of to-verify 5 says otherwise.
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

    /// The code, the character and the modifier bits of `press`, or nil for a press with no key
    /// (a remote's button) and for a key that has neither a code nor one Unicode scalar (a
    /// modifier key on its own, a dead key). A key with a code of its own sends 0 as its
    /// character, as the header says.
    static func map(_ press: UIPress) -> (key: Int32, character: UInt32, modifiers: Int32)? {
        guard let key = press.key else { return nil }
        let modifiers = modifierBits(key.modifierFlags)
        if let code = code(of: key.keyCode) { return (code, 0, modifiers) }
        // `charactersIgnoringModifiers` is documented to keep Shift and drop every other
        // modifier, so an Option key still names its base letter. That is not read for `UIKey` on
        // Catalyst (to-verify: Shift-a gives "A"; Command-c with Caps Lock on still gives "c").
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

/// What became of one press of a `pressesBegan`: its key's usage number (nil for a press with no
/// key) and whether the app took it.
struct KeyBegin {
    let press: UIPress
    let usage: Int?
    let taken: Bool
}

/// Which keys went on to UIKit at their begin, so their end goes to UIKit too and to no other
/// responder. A press with no key, and a key not recorded, always goes on. One object is shared by
/// the host view and the text input view: a key that begins in one view and ends in the other
/// (the first responder moved while it was down) still finds its record.
final class HeldKeys {
    /// The usage numbers of the keys down, each with whether UIKit got its begin.
    private var held: [Int: Bool] = [:]

    /// Records the results of `KeyPress.begin` and returns the presses to pass to `super`: the
    /// ones the app did not take. It calls nothing of the view.
    func record(_ begins: [KeyBegin]) -> Set<UIPress> {
        var passOn = Set<UIPress>()
        for begin in begins {
            if let usage = begin.usage {
                // True once UIKit has been given this key's begin.
                held[usage] = (held[usage] ?? false) || !begin.taken
            }
            if !begin.taken { passOn.insert(begin.press) }
        }
        return passOn
    }

    /// The presses of a `pressesEnded` or `pressesCancelled` that UIKit saw begin: pass these on.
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

    /// Forgets every key: the view lost the focus or the scene went inactive, and no end comes
    /// for the keys that are down.
    func releaseAll() {
        held.removeAll()
    }
}
#endif
