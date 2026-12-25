#if os(iOS)
import FramebindHostFFI
import UIKit

/// The platform requests the app queued, carried out. The scene delegate runs the drain at the
/// front of the after-call step: after every call into the host and every frame. A request is
/// never taken by two drains at once; an edit the drain sends (the reset of a new connection, a
/// paste, a copy's confirmation) does not start a second drain, and the loop takes whatever it
/// queued. Copy, clear and paste go to the pasteboard (`Clipboard.swift`), the host actions to
/// `PlatformActions.swift`.
extension HostView {
    /// Takes every waiting request and carries it out. The frames the edits it sends want are
    /// asked for through the text input view's `afterCall`.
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
            // Its text is fetched now: the next take wipes Rust's copy.
            keyInputView.afterCall?(clipboard.copy(request, session: session))
        case Int32(FRAMEBIND_REQUEST_CLEAR_CLIPBOARD):
            clipboard.clear(serial: request.serial)
        case Int32(FRAMEBIND_REQUEST_PASTE):
            // A paste from Command-V or the Edit menu comes through `KeyInputView.paste(_:)`, so
            // the pasteboard is read within the system's paste action (to-verify 10 not read).
            keyInputView.afterCall?(clipboard.paste(session: session))
        default:
            // A link, a share, a haptic or the settings page (`PlatformActions.swift`); Rust
            // queues no other kind for this host (Android's flings never come).
            _ = performAction(request, session)
        }
    }

    /// A field has the focus. When the text input view is not first responder it becomes it (an
    /// iPhone shows its keyboard); when it is, the focus moved from one field to another and the
    /// traits of the last one would stay, so the keyboard is reloaded for every move: a password
    /// is never typed with the previous field's suggestions on.
    private func startInput() {
        keyInputView.applyTraits()
        if keyInputView.isFirstResponder {
            keyInputView.restartInput(reloadKeyboard: true)
        } else {
            _ = keyInputView.becomeFirstResponder()
        }
    }

    /// The field that had the focus changed its config or its text. The traits are read again;
    /// the keyboard is reloaded only when Rust says they changed, so a reveal reloads nothing.
    private func restartInput(reloadKeyboard: Bool) {
        keyInputView.applyTraits()
        if keyInputView.isFirstResponder { keyInputView.restartInput(reloadKeyboard: reloadKeyboard) }
    }

    /// The focus left the text inputs: the text input view gives the keyboard up and this view
    /// takes it, so keys reach the app.
    private func resignTextInput() {
        guard keyInputView.isFirstResponder else { return }
        keyInputView.resigningForHost = true
        _ = keyInputView.resignFirstResponder()
        keyInputView.resigningForHost = false
        takeKeyboardIfFree()
    }
}
#endif
