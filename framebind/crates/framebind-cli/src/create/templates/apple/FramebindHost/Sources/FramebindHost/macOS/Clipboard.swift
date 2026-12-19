#if os(macOS)
import AppKit
import FramebindHostFFI

/// The pasteboard for the app's copy and paste requests on a native Mac, which the request drain
/// (`RequestDrain.swift`) hands here. Main thread only; it logs nothing.
///
/// A copy puts its text on `NSPasteboard.general` and then confirms it with
/// `framebind_host_copied`, so a cut's text goes only once the pasteboard took it. A sensitive copy
/// (a revealed password) never comes: Rust drops it on every Apple host but an iPhone running its
/// own build, and this shell tells it `FRAMEBIND_DEVICE_OTHER` (D-SEC-21). So no
/// `CLEAR_CLIPBOARD` comes either, since a clear follows only a sensitive copy, and nothing here
/// clears the pasteboard. A copy marked sensitive is refused here as well, unconfirmed and with
/// its text left unfetched in Rust, which wipes it at the next take. A paste reads the pasteboard
/// only for a paste request that the drain takes while the view handles a key down, the primary
/// button's down or up, or the paste action (`paste(_:)`). That covers Command-V and the field's
/// own menu, and also any app code that asks for a paste (core's `clipboard_paste`) inside such a
/// key down or click, whatever the key or the control: the shell cannot tell them apart. The
/// drain refuses a paste asked for from a timer, a frame or a delivery.
///
/// The `[UInt16]` buffers of text to and from Rust are zeroed with `memset_s` (`HostSession`'s
/// `withCopyText` and `paste`); the `String`s AppKit takes and gives cannot be wiped (iOS design
/// R17).
@MainActor
final class Clipboard {
    /// Carries out a COPY request just taken: fetches its text from Rust, puts it on the pasteboard
    /// and confirms it. True when the confirmation changed a field (a cut), and the app then wants a
    /// frame. It is confirmed only when the pasteboard took the string and its `changeCount` moved;
    /// `clearContents()` moves the count by itself, so the count alone would confirm a write that
    /// failed. A copy whose text Rust no longer holds is not confirmed, so a cut keeps its text.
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

    /// Carries out a PASTE request: reads the pasteboard's text and hands it to Rust. True when the
    /// focused field took it, and the app then wants a frame. No text does nothing; a text that is
    /// refused (longer than the cap, in `HostSession.paste`, or refused by Rust) beeps, as AppKit
    /// does for an action that cannot run.
    func paste(session: HostSession) -> Bool {
        guard let text = NSPasteboard.general.string(forType: .string), !text.isEmpty else { return false }
        let taken = session.paste(text)
        if !taken { NSSound.beep() }
        return taken
    }
}
#endif
