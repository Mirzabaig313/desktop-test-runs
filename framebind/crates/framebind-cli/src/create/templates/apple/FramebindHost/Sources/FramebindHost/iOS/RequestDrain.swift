#if os(iOS)
import FramebindHostFFI
import UIKit

/// Carries out the platform requests of the app: the keyboard, the pasteboard (`Clipboard.swift`)
/// and the host actions (`PlatformActions.swift`).
extension HostView {
    /// Runs after every call into the host and every frame, and takes requests until none waits.
    func drainRequests(_ session: HostSession) {
        guard !isDraining else { return }
        isDraining = true
        defer { isDraining = false }
        while let request = session.takeRequest() {
            apply(request, session)
        }
    }

    private func apply(_ request: HostRequest, _ session: HostSession) {
        switch request.kind {
        case Int32(FRAMEBIND_REQUEST_START_INPUT):
            startInput()
        case Int32(FRAMEBIND_REQUEST_RESTART_INPUT):
            restartInput(reloadKeyboard: request.traitsChanged)
        case Int32(FRAMEBIND_REQUEST_SHOW_KEYBOARD):
            _ = keyInputView.becomeFirstResponder()
        case Int32(FRAMEBIND_REQUEST_HIDE_KEYBOARD):
            resignTextInput()
        case Int32(FRAMEBIND_REQUEST_SELECTION_CHANGED):
            if !keyInputView.isInSystemCall { keyInputView.selectionChangedInApp() }
        case Int32(FRAMEBIND_REQUEST_COPY):
            // The next `takeRequest` wipes the text in Rust.
            keyInputView.afterCall?(clipboard.copy(request, session: session))
        case Int32(FRAMEBIND_REQUEST_CLEAR_CLIPBOARD):
            clipboard.clear(serial: request.serial)
        case Int32(FRAMEBIND_REQUEST_PASTE):
            // Command-V and the Edit menu get here from `KeyInputView.paste(_:)`, within the
            // system's paste action.
            keyInputView.afterCall?(clipboard.paste(session: session))
        default:
            _ = performAction(request, session)
        }
    }

    /// A field has the focus. When it moved from another field, the keyboard is reloaded, or the
    /// new field would be typed with the last one's traits: a password with suggestions on, for
    /// example.
    private func startInput() {
        keyInputView.applyTraits()
        if keyInputView.isFirstResponder {
            keyInputView.restartInput(reloadKeyboard: true)
        } else {
            _ = keyInputView.becomeFirstResponder()
        }
    }

    /// The focused field changed its settings or its text. The keyboard is reloaded only when its
    /// traits changed.
    private func restartInput(reloadKeyboard: Bool) {
        keyInputView.applyTraits()
        if keyInputView.isFirstResponder { keyInputView.restartInput(reloadKeyboard: reloadKeyboard) }
    }

    /// No field has the focus: the keyboard goes, and hardware keys reach the app again.
    private func resignTextInput() {
        guard keyInputView.isFirstResponder else { return }
        keyInputView.resigningForHost = true
        _ = keyInputView.resignFirstResponder()
        keyInputView.resigningForHost = false
        takeKeyboardIfFree()
    }
}
#endif
