#if os(macOS)
import AppKit

/// The Mac's sharing menu for one text: a menu with the sharing picker's own item ("Share…"), which
/// opens the picker when it is chosen. AppKit asks for the picker's own `show` on a mouse down, and
/// a share request comes after a mouse up, a key or a timer; a menu may pop up at any time.
///
/// The picker holds the text, and its item needs the picker, so both are kept from the menu's start
/// until the first of: the menu closed with no choice, the picker told which service was chosen (or
/// none), the window no longer seen, or the next share. The service that was chosen has the text
/// from then on. Main thread only; it logs nothing.
final class ShareMenu: NSObject, NSSharingServicePickerDelegate {
    /// Whether a menu is about to start or tracks (`HostView.share`): one at a time, so shares
    /// asked for meanwhile pile up no text.
    var isOpening = false

    /// The menu shown and its picker.
    private var open: (menu: NSMenu, picker: NSSharingServicePicker)?

    /// Counts the menus shown, so a release that comes late finds out that a newer one is open.
    private var shown = 0

    /// Shows the menu for `text` at the middle of `view` and returns when it has closed.
    func show(_ text: String, in view: NSView) {
        close()
        shown += 1
        let picker = NSSharingServicePicker(items: [text])
        picker.delegate = self
        let menu = NSMenu()
        menu.addItem(picker.standardShareMenuItem)
        open = (menu, picker)
        NotificationCenter.default.addObserver(
            self, selector: #selector(occlusionChanged(_:)),
            name: NSWindow.didChangeOcclusionStateNotification, object: view.window)
        let middle = NSPoint(x: view.bounds.midX, y: view.bounds.midY)
        if !menu.popUp(positioning: nil, at: middle, in: view) { release() }
    }

    /// The user chose a service, which starts after this returns, or closed the picker (nil).
    func sharingServicePicker(_ picker: NSSharingServicePicker, didChoose service: NSSharingService?) {
        // A picker that `close` has let go of already says so too.
        guard picker === open?.picker else { return }
        // The picker is still running this call, so it goes at the run loop's next turn.
        let ended = shown
        RunLoop.main.perform { [weak self] in
            MainActor.assumeIsolated { self?.release(ended) }
        }
    }

    /// Lets go of the menu number `ended`, unless a newer share took its place.
    private func release(_ ended: Int) {
        if shown == ended { release() }
    }

    /// The window can no longer be seen: nothing of the text stays on the screen or here.
    @objc private func occlusionChanged(_ notification: Notification) {
        guard let window = notification.object as? NSWindow, !window.occlusionState.contains(.visible)
        else { return }
        close()
    }

    /// Lets go of what is shown and closes it, in this order: a picker calls `didChoose` as it
    /// closes, and that call must not find itself open.
    private func close() {
        let ended = open
        release()
        ended?.menu.cancelTracking()
        ended?.picker.close()
    }

    private func release() {
        open = nil
        NotificationCenter.default.removeObserver(self)
    }
}
#endif
