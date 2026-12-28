#if os(macOS)
import AppKit
import FramebindHostFFI

/// The pasteboard for copy and paste requests. A sensitive copy never gets here, since Rust hands
/// those to an iPhone only.
///
/// The request drain allows a paste only while the user's key, click or paste action is handled.
/// App code that asks for a paste in such a moment gets one too.
@MainActor
final class Clipboard {
    /// Puts the copied text on the pasteboard and confirms it to Rust, which deletes a cut's text
    /// only then. `clearContents()` changes `changeCount` too, so the result of `setString` counts
    /// as well. True when a frame is wanted.
    func copy(_ request: HostRequest, session: HostSession) -> Bool {
        guard !request.isSensitive else { return false }
        let pasteboard = NSPasteboard.general
        let before = pasteboard.changeCount
        let put = session.withCopyText(units: request.textUnits) { text in
            pasteboard.clearContents()
            return pasteboard.setString(text, forType: .string)
        }
        guard put == true, pasteboard.changeCount != before else { return false }
        return session.copied(serial: request.serial)
    }

    /// Reads the pasteboard and hands its text to the focused field. A text that Rust refuses
    /// beeps. True when a frame is wanted.
    func paste(session: HostSession) -> Bool {
        guard let text = NSPasteboard.general.string(forType: .string), !text.isEmpty else { return false }
        let taken = session.paste(text)
        if !taken { NSSound.beep() }
        return taken
    }
}
#endif
