#if os(iOS)
import FramebindHostFFI
import UIKit
import UniformTypeIdentifiers

/// The pasteboard for the app's copy, clear and paste requests, which the request drain
/// (`RequestDrain.swift`) hands here. Main thread only; it logs nothing.
///
/// A copy puts its text on `UIPasteboard.general` and then confirms it with
/// `framebind_host_copied`, so a cut's text goes only once the pasteboard took it. A sensitive
/// copy (a revealed password) is local only, so Universal Clipboard sends it to no other device,
/// and expires after 60 s. Rust hands a sensitive copy over on an iPhone or iPad running its own
/// build only (`HostSession` tells it at create): on Mac Catalyst, an iPhone build on a Mac, the
/// simulator and the Mac it refuses the copy and drops its clear (D-SEC-21). A clear empties the
/// pasteboard only while it still holds the copy it names, known by `changeCount`; the text is
/// never read back. A paste reads the pasteboard only for a paste request. Command-V and the Edit
/// menu reach `KeyInputView.paste(_:)`, so the read happens inside the system's paste action,
/// where the system does not ask the user; that no prompt shows is not read on a device yet
/// (to-verify 10).
///
/// The `[UInt16]` buffers of text to and from Rust are zeroed with `memset_s` (`HostSession`'s
/// `withCopyText` and `paste`); the `String`s UIKit takes and gives cannot be wiped (iOS design
/// R17).
@MainActor
final class Clipboard {
    /// How long a sensitive copy stays on the pasteboard: the core's `SENSITIVE_CLIP_MS`, and the
    /// twin of Android's `Clipboard.SENSITIVE_CLEAR_MS`.
    static let sensitiveSeconds: TimeInterval = 60

    /// The last copy this app put on the pasteboard: its serial, and the pasteboard's
    /// `changeCount` right after. One pair is enough: each copy changes the pasteboard, so an
    /// earlier copy's clear finds nothing of that copy left to clear.
    private var lastCopy: (serial: Int64, changeCount: Int)?

    /// Carries out a COPY request just taken: fetches its text from Rust, puts it on the
    /// pasteboard and confirms it. True when the confirmation changed a field (a cut), and the app
    /// then wants a frame. A copy whose text Rust no longer holds, or that leaves `changeCount`
    /// where it was (the pasteboard dropped the write), is not confirmed, so a cut keeps its text.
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

    /// Carries out a CLEAR_CLIPBOARD request: empties the pasteboard when it still holds the copy
    /// with `serial`, its `changeCount` unchanged since. A clear for any other serial does nothing.
    func clear(serial: Int64) {
        guard let last = lastCopy, last.serial == serial else { return }
        lastCopy = nil
        let pasteboard = UIPasteboard.general
        if pasteboard.changeCount == last.changeCount { pasteboard.items = [] }
    }

    /// Carries out a PASTE request: reads the pasteboard's text and hands it to Rust. True when the
    /// focused field took it, and the app then wants a frame. No text (an empty pasteboard, or the
    /// user's "Don't Allow") does nothing; a text that is refused (longer than the cap, in
    /// `HostSession.paste`, or refused by Rust) plays the error haptic, which a Mac does not play.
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
