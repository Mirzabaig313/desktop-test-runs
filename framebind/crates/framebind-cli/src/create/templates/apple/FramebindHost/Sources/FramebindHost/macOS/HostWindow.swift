#if os(macOS)
import AppKit

/// The one window of a Mac app that shows a Framebind host: titled, resizable, with a full-screen
/// mode, and its own delegate. It reports whether it can be seen (`onShownChange`: false while it
/// is minimised to the Dock or wholly covered, from AppKit's occlusion state) and when it moved to
/// another screen (`onScreenChange`), when it stops or starts being key (`onResignKey`,
/// `onBecomeKey`), and when it stops or starts being main (`onMainChange`). It reports a change
/// from the shown state it starts in: on AppKit's
/// notifications, and once from `readShownSoon()`, for a window that opens wholly covered and so
/// gets no notification.
///
/// It keeps no frame of its own between launches (no autosave name), so it writes nothing to the
/// user's defaults, and it is not restorable, so AppKit saves neither its state nor a picture of it. Closing it ends the app (`HostApp.applicationShouldTerminateAfterLastWindowClosed`).
final class HostWindow: NSWindow, NSWindowDelegate {
    /// The content's size at launch, in points.
    private static let initialContentSize = NSSize(width: 960, height: 720)
    /// The smallest content the window takes, in points.
    private static let smallestContentSize = NSSize(width: 360, height: 480)
    /// How long after the first attach `readShownSoon()` reads the state. A window just ordered
    /// front reads as not visible until the window server answers, which took 0.03 to 0.6 s on
    /// this Mac; a read before then would hide a window that is about to show.
    private static let firstReadDelaySeconds = 1.0

    /// Called when the window starts or stops being seen.
    var onShownChange: ((_ shown: Bool) -> Void)?

    /// Called when the window moved to another screen, which may have another scale.
    var onScreenChange: (() -> Void)?

    /// Called when the window stops being the key window: the keys and the pointer go elsewhere,
    /// and no up comes for a press or a key that is down.
    var onResignKey: (() -> Void)?

    /// Called when the window becomes the key window again: Secure Event Input follows it.
    var onBecomeKey: (() -> Void)?

    /// Called when the window stops or starts being the app's main window.
    var onMainChange: (() -> Void)?

    /// Whether the window was seen at the last report; it starts as seen, as the host does.
    private var reportedShown = true

    init(title: String) {
        super.init(
            contentRect: NSRect(origin: .zero, size: Self.initialContentSize),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered,
            defer: false)
        self.title = title
        contentMinSize = Self.smallestContentSize
        collectionBehavior.insert(.fullScreenPrimary)
        // The app owns the window and releases it at terminate; AppKit must not release it again.
        isReleasedWhenClosed = false
        // A titled window is restorable by default, and AppKit may then write a picture of what it
        // shows to the user's Library.
        isRestorable = false
        disableSnapshotRestoration()
        delegate = self
    }

    /// Whether the window can be seen now: not in the Dock, and some part of it visible.
    var isShown: Bool { !isMiniaturized && occlusionState.contains(.visible) }

    /// Whether AppKit draws the window as the active one: it is the key or the main window. A sheet,
    /// a menu or a panel (About, Fonts) takes the key from a window that stays main, and AppKit's
    /// own materials keep their active look there; they lose it with the main window, when another
    /// window or another app comes to the front (`NSVisualEffectView` in `followsWindowActiveState`
    /// and `NSGlassEffectView`, measured on macOS 26.6). Its controls follow the key alone
    /// (`isKeyWindow`): behind a sheet or the About panel they have no accent, and a field has no
    /// caret and no ring.
    var looksActive: Bool { isKeyWindow || isMainWindow }

    func windowDidChangeOcclusionState(_ notification: Notification) {
        reportShown()
    }

    func windowDidMiniaturize(_ notification: Notification) {
        reportShown()
    }

    func windowDidDeminiaturize(_ notification: Notification) {
        reportShown()
    }

    func windowDidChangeScreen(_ notification: Notification) {
        onScreenChange?()
    }

    func windowDidResignKey(_ notification: Notification) {
        onResignKey?()
    }

    func windowDidBecomeKey(_ notification: Notification) {
        onBecomeKey?()
    }

    func windowDidResignMain(_ notification: Notification) {
        onMainChange?()
    }

    func windowDidBecomeMain(_ notification: Notification) {
        onMainChange?()
    }

    /// Reads the shown state once, `firstReadDelaySeconds` from now, and reports it if it differs
    /// from the last one reported. The owner calls it after the first attach.
    func readShownSoon() {
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.firstReadDelaySeconds) { [weak self] in
            self?.reportShown()
        }
    }

    private func reportShown() {
        let shown = isShown
        guard shown != reportedShown else { return }
        reportedShown = shown
        onShownChange?(shown)
    }
}
#endif
