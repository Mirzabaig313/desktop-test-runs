#if os(iOS)
import FramebindHostFFI
import UIKit

/// The host actions the request drain (`RequestDrain.swift`) hands here, as Android's
/// `PlatformActions` carries them out: open a link, share a text, play a haptic, open the app's
/// settings page. Main thread only; it logs nothing, and no field keeps a link or a text: each is
/// handed to UIKit in the call that got it. A `String` cannot be wiped, and the share sheet holds
/// its text until the sheet goes. A link the shell refuses and a start that fails end with the
/// refusal feedback, with no answer to the app.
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
            guard isActive, let url = URL(string: UIApplication.openSettingsURLString) else { return true }
            UIApplication.shared.open(url) { [weak self] opened in if !opened { self?.refuse() } }
        default:
            return false
        }
        return true
    }

    /// Whether this view's scene is the one in use. Core drops the pending actions in the
    /// background; one drained while the scene is shown but not active (a system alert or Control
    /// Center over it) is dropped here, and the app is not told.
    private var isActive: Bool { window?.windowScene?.activationState == .foregroundActive }

    /// Opens a link that passes the shell's own check (`LinkRule`).
    private func openLink(_ text: String) {
        guard let url = LinkRule.url(text) else { return refuse() }
        UIApplication.shared.open(url) { [weak self] opened in if !opened { self?.refuse() } }
    }

    /// Shows the share sheet with `text` as plain text, from the topmost controller the window
    /// presents; on an iPad as a popover from this view's centre. Nothing when a sheet is already
    /// being shown or dismissed.
    private func share(_ text: String) {
        guard !text.isEmpty, var top = window?.rootViewController else { return }
        while let shown = top.presentedViewController { top = shown }
        guard !top.isBeingPresented, !top.isBeingDismissed else { return }
        let sheet = UIActivityViewController(activityItems: [text], applicationActivities: nil)
        if let popover = sheet.popoverPresentationController {
            popover.sourceView = self
            popover.sourceRect = CGRect(x: bounds.midX, y: bounds.midY, width: 1, height: 1)
            popover.permittedArrowDirections = []
        }
        top.present(sheet, animated: true)
        shareSheet = sheet
    }

    /// Takes the share sheet away, with what it shows of the text and anything presented over it: the
    /// app is leaving the screen.
    func dismissShareSheet() {
        shareSheet?.presentingViewController?.dismiss(animated: false)
        shareSheet = nil
    }

    /// Plays haptic `kind` (`FRAMEBIND_HAPTIC_*`); an unknown kind plays nothing. UIKit follows
    /// the system's haptics setting, and plays nothing on a device without a Taptic Engine or on
    /// a Mac.
    private func playHaptic(_ kind: Int64) {
        switch kind {
        case Int64(FRAMEBIND_HAPTIC_TAP):
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
        case Int64(FRAMEBIND_HAPTIC_LONG_PRESS), Int64(FRAMEBIND_HAPTIC_THRESHOLD):
            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        case Int64(FRAMEBIND_HAPTIC_SELECTION):
            UISelectionFeedbackGenerator().selectionChanged()
        case Int64(FRAMEBIND_HAPTIC_TOGGLE_ON):
            UIImpactFeedbackGenerator(style: .rigid).impactOccurred()
        case Int64(FRAMEBIND_HAPTIC_TOGGLE_OFF):
            UIImpactFeedbackGenerator(style: .soft).impactOccurred()
        case Int64(FRAMEBIND_HAPTIC_CONFIRM):
            UINotificationFeedbackGenerator().notificationOccurred(.success)
        case Int64(FRAMEBIND_HAPTIC_REJECT):
            refuse()
        default:
            break
        }
    }

    /// The refusal feedback, Android's `REJECT` haptic: played for a link the shell refuses and a
    /// start no app took.
    private func refuse() {
        UINotificationFeedbackGenerator().notificationOccurred(.error)
    }
}
#endif
