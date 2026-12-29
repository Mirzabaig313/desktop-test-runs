#if os(macOS)
import AppKit
import FramebindHostFFI

/// Carries out the platform requests of the app: the text input, the pasteboard (`Clipboard.swift`)
/// and the host actions (`PlatformActions.swift`).
extension HostView {
    /// Runs after every call into the host and every frame, and takes requests until none waits.
    /// True when a frame is wanted.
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
            // The next `takeRequest` wipes the text in Rust.
            return clipboard.copy(request, session: session)
        case Int32(FRAMEBIND_REQUEST_PASTE):
            // The app may read the pasteboard only while it handles the user's key or click.
            guard isInUserAction else {
                NSSound.beep()
                return false
            }
            return clipboard.paste(session: session)
        default:
            if performAction(request, session) { return false }
            return false
        }
    }

    /// Starts a new connection for the focused field, so that neither Rust nor the input method
    /// keeps the composition of the last one.
    private func connectTextInput(_ session: HostSession) -> Bool {
        discardInputMethodText()
        asciiInputWanted = session.editorInfo()?.keyboard == Int32(FRAMEBIND_KEYBOARD_ASCII)
        let wanted = session.imeEdit(op: Int32(FRAMEBIND_EDIT_RESET), units: [])
        holdTextInput(true)
        return wanted
    }

    /// No field has the focus: the keys go to the app again.
    private func endTextInput() {
        guard textInputHeld else { return }
        discardInputMethodText()
        asciiInputWanted = false
        holdTextInput(false)
    }

    /// The app moved the selection, so the candidate window follows. A composition that the app
    /// ended ends in the input method too.
    private func selectionChangedInApp(_ session: HostSession) {
        inputContext?.invalidateCharacterCoordinates()
        if session.editorInfo()?.composing == nil { discardInputMethodText() }
    }

    func discardInputMethodText() {
        guard inputMethodComposing else { return }
        inputMethodComposing = false
        inputContext?.discardMarkedText()
    }

    /// Allows only Roman input sources while a field asks for the ASCII keyboard, as
    /// `NSSecureTextField` does, so that no input method sees a secret. The selected source can be
    /// shared by the whole Mac, so it changes only while the app is active and this view's input
    /// context is the current one. Otherwise the change waits for a later call.
    func followInputSources() {
        let wanted = asciiInputWanted && !inputSourcesSuspended
        guard wanted != romanInputOnly, let context = inputContext,
            NSTextInputContext.current === context, NSApplication.shared.isActive
        else { return }
        romanInputOnly = wanted
        if wanted { restrictInputSources(context) } else { restoreInputSources(context) }
        // AppKit applies the allowed sources when the context becomes active.
        context.deactivate()
        context.activate()
        if !textInputHeld { context.deactivate() }
    }

    /// Gives the user's input source back to the other apps, until `resumeInputSources()`.
    func suspendInputSources() {
        inputSourcesSuspended = true
        followInputSources()
    }

    func resumeInputSources() {
        inputSourcesSuspended = false
        followInputSources()
    }

    /// Replaces a source that is not Roman by the first one that is still allowed.
    private func restrictInputSources(_ context: NSTextInputContext) {
        let selected = context.selectedKeyboardInputSource
        context.allowedInputSourceLocales = [NSAllRomanInputSourcesLocaleIdentifier]
        guard let selected, let offered = context.keyboardInputSources, let roman = offered.first,
            !offered.contains(selected)
        else { return }
        context.selectedKeyboardInputSource = roman
        replacedInputSource = (user: selected, roman: roman)
    }

    /// Selects the user's source again, unless the user chose another one meanwhile.
    private func restoreInputSources(_ context: NSTextInputContext) {
        let selected = context.selectedKeyboardInputSource
        context.allowedInputSourceLocales = nil
        guard let replaced = replacedInputSource else { return }
        replacedInputSource = nil
        guard selected == replaced.roman, context.keyboardInputSources?.contains(replaced.user) == true
        else { return }
        context.selectedKeyboardInputSource = replaced.user
    }

    /// Runs `body` as the handling of one key down or primary click of the user.
    func userAction(_ body: () -> Void) {
        userActions += 1
        defer { userActions -= 1 }
        body()
    }

    /// Whether the app may read the pasteboard now: the paste action runs, or this view handles a
    /// key down or a primary click.
    private var isInUserAction: Bool {
        if pasteActionRuns { return true }
        guard userActions > 0, let type = NSApplication.shared.currentEvent?.type else { return false }
        return type == .keyDown || type == .leftMouseDown || type == .leftMouseUp
    }

    /// Tells Rust when the text input starts or stops holding the keyboard.
    private func holdTextInput(_ held: Bool) {
        guard held != textInputHeld else { return }
        let last = inputContext
        textInputHeld = held
        // The view stays the first responder, so AppKit does not ask for its context again.
        if held {
            if window?.isKeyWindow == true, window?.firstResponder === self { inputContext?.activate() }
        } else if inputContext == nil, let last, NSTextInputContext.current === last {
            last.deactivate()
        }
        onTextInputHeld?(held)
    }
}
#endif
