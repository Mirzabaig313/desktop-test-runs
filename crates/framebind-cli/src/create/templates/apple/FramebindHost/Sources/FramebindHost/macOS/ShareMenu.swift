#if os(macOS)
import AppKit

/// A menu with the sharing picker's item for one text. AppKit wants the picker's own `show` on a
/// mouse down, and a share can come from a key or a timer, while a menu can open at any time.
///
/// It holds the text until the menu closes, a service is chosen, the window is hidden or the next
/// share comes. A service that was chosen keeps the text after that.
final class ShareMenu: NSObject, NSSharingServicePickerDelegate {
    /// Whether a menu is about to open or is open. Other shares are dropped meanwhile.
    var isOpening = false

    private var open: (menu: NSMenu, picker: NSSharingServicePicker)?

    /// Counts the menus, so that a late release leaves a newer one alone.
    private var shown = 0

    /// Returns when the menu has closed.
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

    /// A nil service means that the user closed the picker.
    func sharingServicePicker(_ picker: NSSharingServicePicker, didChoose service: NSSharingService?) {
        // A picker that `close` let go of calls this too.
        guard picker === open?.picker else { return }
        // The picker is still running this call, so it is released in the run loop's next turn.
        let ended = shown
        RunLoop.main.perform { [weak self] in
            MainActor.assumeIsolated { self?.release(ended) }
        }
    }

    private func release(_ ended: Int) {
        if shown == ended { release() }
    }

    /// A hidden window leaves nothing of the text on the screen.
    @objc private func occlusionChanged(_ notification: Notification) {
        guard let window = notification.object as? NSWindow, !window.occlusionState.contains(.visible)
        else { return }
        close()
    }

    /// Releases first, since a picker calls `didChoose` while it closes.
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
