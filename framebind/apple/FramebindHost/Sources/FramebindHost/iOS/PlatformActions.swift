#if os(iOS)
import FramebindHostFFI
import UIKit

/// Opens links and the settings page, shares text and plays haptics for the app. A link that is
/// refused or that no app opens plays the error haptic.
extension HostView {
    /// Carries out one of these requests. False for any other kind.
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

    /// A request that comes while a system alert or Control Center is over the app is dropped, and
    /// the app is not told.
    private var isActive: Bool { window?.windowScene?.activationState == .foregroundActive }

    private func openLink(_ text: String) {
        guard let url = LinkRule.url(text) else { return refuse() }
        UIApplication.shared.open(url) { [weak self] opened in if !opened { self?.refuse() } }
    }

    /// Shows the share sheet, on an iPad as a popover at this view's centre. Nothing happens while
    /// another sheet is opening or closing.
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

    /// Closes the share sheet, and what is presented over it, before the app leaves the screen.
    func dismissShareSheet() {
        shareSheet?.presentingViewController?.dismiss(animated: false)
        shareSheet = nil
    }

    /// UIKit follows the system's haptics setting, and plays nothing without a Taptic Engine or on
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

    private func refuse() {
        UINotificationFeedbackGenerator().notificationOccurred(.error)
    }
}
#endif
