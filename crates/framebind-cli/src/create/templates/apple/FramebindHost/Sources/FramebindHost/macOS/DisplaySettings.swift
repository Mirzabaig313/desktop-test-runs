#if os(macOS)
import AppKit
import FramebindHostFFI
import Foundation

/// The system's display settings the app follows on a Mac: Reduce Transparency and Increase
/// Contrast (System Settings, Accessibility, Display, read from `NSWorkspace`) and Low Power Mode
/// (`ProcessInfo`). `flags` packs the three as the header's `FRAMEBIND_DISPLAY_*` bits, and `start`
/// calls back on the main queue after the system changes any of them. The owner calls `stop()`
/// before it ends the session.
final class DisplaySettings {
    /// The observers and the centre each was added to: `NSWorkspace` posts its accessibility
    /// display change on its own centre, `ProcessInfo` its power change on the default one.
    private var observers: [(NotificationCenter, NSObjectProtocol)] = []

    deinit { stop() }

    /// The three settings now, each as its bit.
    static var flags: UInt32 {
        let workspace = NSWorkspace.shared
        var flags: UInt32 = 0
        if workspace.accessibilityDisplayShouldReduceTransparency {
            flags |= UInt32(FRAMEBIND_DISPLAY_REDUCE_TRANSPARENCY)
        }
        if workspace.accessibilityDisplayShouldIncreaseContrast {
            flags |= UInt32(FRAMEBIND_DISPLAY_INCREASE_CONTRAST)
        }
        if ProcessInfo.processInfo.isLowPowerModeEnabled {
            flags |= UInt32(FRAMEBIND_DISPLAY_POWER_SAVING)
        }
        return flags
    }

    /// Starts calling `onChange` on the main queue when one of the three changes. The power
    /// notification may arrive on another thread, and every call into the host is on the main one,
    /// so each observer names the main queue.
    func start(onChange: @escaping () -> Void) {
        let sources: [(NotificationCenter, Notification.Name)] = [
            (NSWorkspace.shared.notificationCenter, NSWorkspace.accessibilityDisplayOptionsDidChangeNotification),
            (NotificationCenter.default, .NSProcessInfoPowerStateDidChange),
        ]
        observers = sources.map { center, name in
            (center, center.addObserver(forName: name, object: nil, queue: .main) { _ in onChange() })
        }
    }

    /// Stops the callbacks.
    func stop() {
        observers.forEach { center, observer in center.removeObserver(observer) }
        observers = []
    }
}
#endif
