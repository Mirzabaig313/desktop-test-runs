#if os(macOS)
import AppKit
import FramebindHostFFI

/// The host actions the request drain (`RequestDrain.swift`) hands here, as Android's
/// `PlatformActions` carries them out: open a link, share a text, play a haptic. Main thread
/// only; it logs nothing. A link is handed to AppKit in the call that got it; a shared text is held
/// until its menu starts, then by the sharing picker until that ends (`ShareMenu.swift`). A
/// `String` cannot be wiped. A link the shell refuses or no app opened ends with the system beep.
///
/// Not carried out on the Mac: OPEN_APP_SETTINGS (macOS has no settings page of an app's own; the
/// panes that grant permissions are reached only through undocumented URLs), and the haptics a
/// Mac app does not play (see `playHaptic`).
extension HostView {
    /// Carries out a host action just taken. False for any other kind.
    func performAction(_ request: HostRequest, _ session: HostSession) -> Bool {
        switch request.kind {
        case Int32(FRAMEBIND_REQUEST_OPEN_URL):
            guard isActive else { return true }
            _ = session.withCopyText(units: request.textUnits) { openLink($0) }
        case Int32(FRAMEBIND_REQUEST_SHARE_TEXT):
            guard isActive else { return true }
            _ = session.withCopyText(units: request.textUnits) { share($0) }
        case Int32(FRAMEBIND_REQUEST_HAPTIC):
            playHaptic(request.numbers.0)
        case Int32(FRAMEBIND_REQUEST_OPEN_APP_SETTINGS):
            // Not applicable on the Mac (see above): dropped.
            break
        default:
            return false
        }
        return true
    }

    /// Whether the app is the one in use. Core drops the pending actions when the window is hidden;
    /// one drained while the window is seen behind another app is dropped here, and the app is not
    /// told.
    private var isActive: Bool { NSApplication.shared.isActive }

    /// Opens a link that passes the shell's own check (`LinkRule`) with the app that handles it.
    private func openLink(_ text: String) {
        guard let url = LinkRule.url(text) else { return NSSound.beep() }
        if !NSWorkspace.shared.open(url) { NSSound.beep() }
    }

    /// Shows the sharing menu for `text` at the middle of this view (`ShareMenu.swift`), after the
    /// drain has ended, so the menu holds up neither the drain nor what follows it (Secure Event
    /// Input among it). It starts in a run loop block and not in a main-queue block: the menu
    /// tracks in a nested run loop, which serves no main-queue block while one is running, so
    /// Rust's wakes and an app's timed lock would wait until the menu closes.
    ///
    /// The window can be hidden and the app left before the block runs, and core's drop of the
    /// pending actions no longer reaches this one, so both are looked at again there. While a menu
    /// is about to start or tracks, another share is dropped.
    private func share(_ text: String) {
        guard !text.isEmpty, !shareMenu.isOpening else { return }
        shareMenu.isOpening = true
        RunLoop.main.perform { [weak self] in
            // The main run loop's blocks run on the main thread.
            MainActor.assumeIsolated { self?.startShareMenu(text) }
        }
    }

    /// Shows the menu if the app is still in use and its window still seen; returns once it closed.
    private func startShareMenu(_ text: String) {
        defer { shareMenu.isOpening = false }
        guard isActive, let window, window.isVisible, !window.isMiniaturized,
            window.occlusionState.contains(.visible)
        else { return }
        shareMenu.show(text, in: self)
    }

    /// Plays haptic `kind` (`FRAMEBIND_HAPTIC_*`) on a Force Touch trackpad, which the performer
    /// reaches only while the user touches it; elsewhere it plays nothing. A Mac app plays a
    /// trackpad haptic only for a snap and a step, so a selection step is `.levelChange` and a
    /// threshold `.alignment`; a tap, a long press, a toggle, a confirm and a reject play nothing
    /// (the trackpad's own click is the feedback for a press).
    private func playHaptic(_ kind: Int64) {
        let pattern: NSHapticFeedbackManager.FeedbackPattern
        switch kind {
        case Int64(FRAMEBIND_HAPTIC_SELECTION): pattern = .levelChange
        case Int64(FRAMEBIND_HAPTIC_THRESHOLD): pattern = .alignment
        default: return
        }
        NSHapticFeedbackManager.defaultPerformer.perform(pattern, performanceTime: .now)
    }
}
#endif
