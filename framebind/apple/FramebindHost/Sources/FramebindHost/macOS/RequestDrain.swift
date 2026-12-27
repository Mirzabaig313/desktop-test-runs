#if os(macOS)
import AppKit
import FramebindHostFFI

/// The platform requests the app queued, carried out on a native Mac. The app delegate runs the
/// drain at the front of the after-call step: after every call into the host and every frame. A
/// request is never taken by two drains at once; an edit the drain sends (the reset of a new
/// connection, a paste, a copy's confirmation) does not start a second drain, and the loop takes
/// whatever it queued. Copy and paste go to the pasteboard (`Clipboard.swift`), the host actions to
/// `PlatformActions.swift`.
///
/// The text input is the host view's own (`TextInputView.swift`): a field that gets the focus
/// makes it held (`textInputHeld`, told to Rust through `framebind_host_text_view`), so a key Rust
/// passes on reaches the input method; a focus that leaves the text inputs ends it. Each new
/// connection tells Rust (`FRAMEBIND_EDIT_RESET`, which finishes its composition) and the input
/// method (`discardMarkedText`, when it composes), so neither keeps a composition of the last
/// field.
extension HostView {
    /// Takes every waiting request and carries it out. True when an edit it sent wants a frame.
    func drainRequests(_ session: HostSession) -> Bool {
        guard !isDraining else { return false }
        isDraining = true
        defer { isDraining = false }
        var wanted = false
        while let request = session.takeRequest() {
            wanted = apply(request, session) || wanted
        }
        followInputSources()
        return wanted
    }

    private func apply(_ request: HostRequest, _ session: HostSession) -> Bool {
        switch request.kind {
        case Int32(FRAMEBIND_REQUEST_START_INPUT):
            if isInterpretingKey { keyLeftItsField = true }
            return connectTextInput(session)
        case Int32(FRAMEBIND_REQUEST_RESTART_INPUT):
            return textInputHeld ? connectTextInput(session) : false
        case Int32(FRAMEBIND_REQUEST_SHOW_KEYBOARD):
            return textInputHeld ? false : connectTextInput(session)
        case Int32(FRAMEBIND_REQUEST_HIDE_KEYBOARD):
            endTextInput()
            return false
        case Int32(FRAMEBIND_REQUEST_SELECTION_CHANGED):
            if textInputHeld, !isInSystemCall { selectionChangedInApp(session) }
            return false
        case Int32(FRAMEBIND_REQUEST_COPY):
            // Its text is fetched now: the next take wipes Rust's copy.
            return clipboard.copy(request, session: session)
        case Int32(FRAMEBIND_REQUEST_PASTE):
            // A paste the app asks for from a timer, a frame or a delivery is refused.
            guard isInUserAction else {
                NSSound.beep()
                return false
            }
            return clipboard.paste(session: session)
        default:
            // A link, a share, a haptic or the settings page (`PlatformActions.swift`); none
            // wants a frame.
            if performAction(request, session) { return false }
            // CLEAR_CLIPBOARD follows only a sensitive copy, which Rust never hands this host
            // (D-SEC-21); Android's flings are never queued here.
            return false
        }
    }

    /// A field has the focus, a field that had it changed its config or its text, or it was clicked
    /// again with no connection: the input method drops what it composes, Rust is told of a new
    /// connection, and the text input is held. The input sources follow the field at the drain's
    /// end. True when the reset wants a frame.
    private func connectTextInput(_ session: HostSession) -> Bool {
        discardInputMethodText()
        asciiInputWanted = session.editorInfo()?.keyboard == Int32(FRAMEBIND_KEYBOARD_ASCII)
        let wanted = session.imeEdit(op: Int32(FRAMEBIND_EDIT_RESET), units: [])
        holdTextInput(true)
        return wanted
    }

    /// The focus left the text inputs: the input method drops what it composes, the input sources
    /// are the user's again, and the key route is the app's.
    private func endTextInput() {
        guard textInputHeld else { return }
        discardInputMethodText()
        asciiInputWanted = false
        holdTextInput(false)
    }

    /// The selection moved in the app, not by the input method: the candidate window moves with
    /// the caret, and a composition the app ended (a click in the field) is dropped by the input
    /// method too.
    private func selectionChangedInApp(_ session: HostSession) {
        inputContext?.invalidateCharacterCoordinates()
        if session.editorInfo()?.composing == nil { discardInputMethodText() }
    }

    func discardInputMethodText() {
        guard inputMethodComposing else { return }
        inputMethodComposing = false
        inputContext?.discardMarkedText()
    }

    /// Allows the Roman input sources only while the focused field asks for the ASCII keyboard (a
    /// secret always does), as `NSSecureTextField` does, so that no input method sees what is
    /// typed there; gives every source back otherwise. The selected source can be the whole Mac's,
    /// so it changes only while this view's input context is the current one and the app is
    /// active. Otherwise the change waits: this runs at the end of every drain, so before a key
    /// down's text goes to the input method, and when the window becomes key.
    func followInputSources() {
        let wanted = asciiInputWanted && !inputSourcesSuspended
        guard wanted != romanInputOnly, let context = inputContext,
            NSTextInputContext.current === context, NSApplication.shared.isActive
        else { return }
        romanInputOnly = wanted
        if wanted { restrictInputSources(context) } else { restoreInputSources(context) }
        // AppKit applies the allowed locales "when this input context is active".
        context.deactivate()
        context.activate()
    }

    /// The app stops being active, or ends: the user's input source comes back for the other apps,
    /// and nothing is restricted until `resumeInputSources()`.
    func suspendInputSources() {
        inputSourcesSuspended = true
        followInputSources()
    }

    /// The app is active again: a field that still has the focus restricts the sources again.
    func resumeInputSources() {
        inputSourcesSuspended = false
        followInputSources()
    }

    /// A selected source that is not Roman is replaced by the first one the context still offers;
    /// both are kept for `restoreInputSources`.
    private func restrictInputSources(_ context: NSTextInputContext) {
        let selected = context.selectedKeyboardInputSource
        context.allowedInputSourceLocales = [NSAllRomanInputSourcesLocaleIdentifier]
        guard let selected, let offered = context.keyboardInputSources, let roman = offered.first,
            !offered.contains(selected)
        else { return }
        context.selectedKeyboardInputSource = roman
        replacedInputSource = (user: selected, roman: roman)
    }

    /// Selects the user's source again when the Roman one that replaced it is still selected; a
    /// source the user chose meanwhile stays.
    private func restoreInputSources(_ context: NSTextInputContext) {
        let selected = context.selectedKeyboardInputSource
        context.allowedInputSourceLocales = nil
        guard let replaced = replacedInputSource else { return }
        replacedInputSource = nil
        guard selected == replaced.roman, context.keyboardInputSources?.contains(replaced.user) == true
        else { return }
        context.selectedKeyboardInputSource = replaced.user
    }

    /// Runs `body` as the handling of one of the user's key downs or primary clicks.
    func userAction(_ body: () -> Void) {
        userActions += 1
        defer { userActions -= 1 }
        body()
    }

    /// Whether the drain may read the pasteboard: the paste action runs (`paste(_:)`, which AppKit
    /// calls and Rust cannot), or one of this view's handlers is on the stack and AppKit's current
    /// event is a key down or the primary button's down or up.
    private var isInUserAction: Bool {
        if pasteActionRuns { return true }
        guard userActions > 0, let type = NSApplication.shared.currentEvent?.type else { return false }
        return type == .keyDown || type == .leftMouseDown || type == .leftMouseUp
    }

    /// Records whether the text input is held and tells Rust when it changed.
    private func holdTextInput(_ held: Bool) {
        guard held != textInputHeld else { return }
        textInputHeld = held
        onTextInputHeld?(held)
    }
}
#endif
