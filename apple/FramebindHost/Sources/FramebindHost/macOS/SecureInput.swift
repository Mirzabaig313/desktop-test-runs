#if os(macOS)
import Carbon.HIToolbox

/// macOS's Secure Event Input for a secret field: while it is on, the window server sends the
/// keys to this app alone, and no other process's event tap sees them (D-SEC-22).
///
/// The calls are Carbon's `EnableSecureEventInput()` and `DisableSecureEventInput()`
/// (HIToolbox's `CarbonEventsCore.h`). They keep one count per process: Secure Event Input stays
/// on until Disable was called as many times as Enable. So this one owner keeps whether it turned
/// it on and makes each call only on a change: Enable only while off, Disable only while on, and
/// the record changes only when the call answered `noErr`. A repeated `set(true)` or `turnOff()`
/// calls nothing.
///
/// The app delegate decides when (`HostApp.syncSecureInput`): on while a field that holds a secret
/// (masked or revealed) has the focus, the text input is the host view's, the window is key and
/// the app is active; off on every other path, and `turnOff()` at terminate before the host ends.
/// The header asks the app to turn it off when it becomes inactive; the system turns it off for a
/// process that ends.
@MainActor
final class SecureInput {
    /// Whether this owner's Enable is counted and its Disable is owed.
    private(set) var isOn = false

    /// Turns Secure Event Input on or off; nothing when it is already so.
    func set(_ on: Bool) {
        if on { turnOn() } else { turnOff() }
    }

    private func turnOn() {
        guard !isOn else { return }
        if EnableSecureEventInput() == noErr { isOn = true }
    }

    /// Turns it off when this owner turned it on. A refused Disable keeps the record, so the next
    /// call tries again and the count is never left one too high.
    func turnOff() {
        guard isOn else { return }
        if DisableSecureEventInput() == noErr { isOn = false }
    }
}
#endif
