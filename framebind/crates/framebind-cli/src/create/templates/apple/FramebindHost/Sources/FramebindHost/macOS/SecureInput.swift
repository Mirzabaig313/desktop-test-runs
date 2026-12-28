#if os(macOS)
import Carbon.HIToolbox

/// macOS's Secure Event Input: while it is on, no other process's event tap sees the keys.
/// `HostApp` turns it on while a secret field has the keyboard.
///
/// The system counts the calls of `EnableSecureEventInput()` for each process, so this object makes
/// each call only on a change.
@MainActor
final class SecureInput {
    private(set) var isOn = false

    func set(_ on: Bool) {
        if on { turnOn() } else { turnOff() }
    }

    private func turnOn() {
        guard !isOn else { return }
        if EnableSecureEventInput() == noErr { isOn = true }
    }

    /// A refused call keeps `isOn`, so the next one tries again.
    func turnOff() {
        guard isOn else { return }
        if DisableSecureEventInput() == noErr { isOn = false }
    }
}
#endif
