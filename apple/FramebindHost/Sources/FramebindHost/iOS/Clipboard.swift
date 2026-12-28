#if os(iOS)
import FramebindHostFFI
import UIKit
import UniformTypeIdentifiers

/// The pasteboard for copy, clear and paste requests. A sensitive copy, such as a revealed
/// password, stays on this device and expires. Rust hands those over only to an iPhone or iPad that
/// runs its own build.
///
/// Command-V and the Edit menu read the pasteboard within the system's paste action, where iOS
/// should not ask the user. Not checked on a device.
@MainActor
final class Clipboard {
    /// The same time as `SENSITIVE_CLIP_MS` in Rust.
    static let sensitiveSeconds: TimeInterval = 60

    /// The last copy's serial, and the pasteboard's `changeCount` right after it.
    private var lastCopy: (serial: Int64, changeCount: Int)?

    /// Puts the copied text on the pasteboard and confirms it to Rust, which deletes a cut's text
    /// only then. An unchanged `changeCount` means that the pasteboard dropped it. True when a
    /// frame is wanted.
    func copy(_ request: HostRequest, session: HostSession) -> Bool {
        let pasteboard = UIPasteboard.general
        let before = pasteboard.changeCount
        let put: Void? = session.withCopyText(units: request.textUnits) { text in
            if request.isSensitive {
                let expiry = Date(timeIntervalSinceNow: Self.sensitiveSeconds)
                pasteboard.setItems(
                    [[UTType.utf8PlainText.identifier: text]],
                    options: [.localOnly: true, .expirationDate: expiry])
            } else {
                pasteboard.string = text
            }
        }
        let after = pasteboard.changeCount
        guard put != nil, after != before else { return false }
        lastCopy = (request.serial, after)
        return session.copied(serial: request.serial)
    }

    /// Empties the pasteboard if it still holds the copy with `serial`. It compares `changeCount`
    /// and never reads the text.
    func clear(serial: Int64) {
        guard let last = lastCopy, last.serial == serial else { return }
        lastCopy = nil
        let pasteboard = UIPasteboard.general
        if pasteboard.changeCount == last.changeCount { pasteboard.items = [] }
    }

    /// Reads the pasteboard and hands its text to the focused field. It does nothing when the user
    /// does not allow it, and a text that Rust refuses plays the error haptic. True when a frame is
    /// wanted.
    func paste(session: HostSession) -> Bool {
        guard let text = UIPasteboard.general.string, !text.isEmpty else { return false }
        let taken = session.paste(text)
        if !taken { refused() }
        return taken
    }

    private func refused() {
        UINotificationFeedbackGenerator().notificationOccurred(.error)
    }
}
#endif
