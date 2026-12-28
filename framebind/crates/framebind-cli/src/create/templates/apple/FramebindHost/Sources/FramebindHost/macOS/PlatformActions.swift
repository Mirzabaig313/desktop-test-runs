#if os(macOS)
import AppKit
import FramebindHostFFI

/// Opens links, shares text and plays haptics for the app. A link that is refused or that no app
/// opens beeps.
extension HostView {
    /// Carries out a link, a share or a haptic request. False for any other kind.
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
            // macOS has no settings page for an app.
            break
        default:
            return false
        }
        return true
    }

    /// A request that comes while another app is in front is dropped, and the app is not told.
    private var isActive: Bool { NSApplication.shared.isActive }

    private func openLink(_ text: String) {
        guard let url = LinkRule.url(text) else { return NSSound.beep() }
        if !NSWorkspace.shared.open(url) { NSSound.beep() }
    }

    /// Shows the sharing menu after the drain has ended, since a menu blocks until it closes. It
    /// starts in a run loop block and not on the main queue: the menu's own run loop serves no main
    /// queue block while one runs, and Rust's wakes would wait for it.
    private func share(_ text: String) {
        guard !text.isEmpty, !shareMenu.isOpening else { return }
        shareMenu.isOpening = true
        RunLoop.main.perform { [weak self] in
            // The main run loop's blocks run on the main thread.
            MainActor.assumeIsolated { self?.startShareMenu(text) }
        }
    }

    /// Returns when the menu has closed. The app may have been left since the request, so it checks
    /// again.
    private func startShareMenu(_ text: String) {
        defer { shareMenu.isOpening = false }
        guard isActive, let window, window.isVisible, !window.isMiniaturized,
            window.occlusionState.contains(.visible)
        else { return }
        shareMenu.show(text, in: self)
    }

    /// Plays a haptic on a Force Touch trackpad. A Mac app plays one for a step and a snap only,
    /// and the trackpad's click is the feedback for a press.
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
