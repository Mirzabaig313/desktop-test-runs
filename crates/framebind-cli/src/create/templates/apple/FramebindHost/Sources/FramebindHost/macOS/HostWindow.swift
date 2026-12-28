#if os(macOS)
import AppKit

/// The app's window. It reports whether it can be seen, and when it changes its screen or becomes
/// or stops being the key or main window.
///
/// It keeps nothing between launches: no saved frame, and no state or picture of its content.
final class HostWindow: NSWindow, NSWindowDelegate {
    private static let initialContentSize = NSSize(width: 960, height: 720)
    private static let smallestContentSize = NSSize(width: 360, height: 480)
    /// A new window counts as not visible until the window server answers, which can take more than
    /// half a second. An earlier read would hide a window that is about to show.
    private static let firstReadDelaySeconds = 1.0

    /// False while the window is in the Dock or fully covered.
    var onShownChange: ((_ shown: Bool) -> Void)?

    /// The new screen can have another scale.
    var onScreenChange: (() -> Void)?

    var onResignKey: (() -> Void)?

    var onBecomeKey: (() -> Void)?

    var onMainChange: (() -> Void)?

    /// Starts as shown, as the host does.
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
        // The app owns the window, so AppKit must not release it as well.
        isReleasedWhenClosed = false
        // AppKit could otherwise save a picture of what the window shows to the user's Library.
        isRestorable = false
        disableSnapshotRestoration()
        delegate = self
    }

    var isShown: Bool { !isMiniaturized && occlusionState.contains(.visible) }

    /// Whether AppKit draws the window as active. A window behind a sheet or the About panel stays
    /// the main one and keeps this look, while its controls follow `isKeyWindow` alone.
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

    /// Reads the state once after the first attach, since a window that opens fully covered gets no
    /// notification.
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
