#if os(macOS)
import AppKit
import FramebindHostFFI
import Foundation

/// Reduce Transparency, Increase Contrast, Reduce Motion and Low Power Mode, as
/// `FRAMEBIND_DISPLAY_*` bits. Call `stop()` before the session ends.
final class DisplaySettings {
    /// Each observer with its centre: `NSWorkspace` posts on a centre of its own.
    private var observers: [(NotificationCenter, NSObjectProtocol)] = []

    deinit { stop() }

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
        if workspace.accessibilityDisplayShouldReduceMotion {
            flags |= UInt32(FRAMEBIND_DISPLAY_REDUCE_MOTION)
        }
        return flags
    }

    /// Calls `onChange` on the main queue after each change. The power notification can arrive on
    /// another thread.
    func start(onChange: @escaping () -> Void) {
        let sources: [(NotificationCenter, Notification.Name)] = [
            (NSWorkspace.shared.notificationCenter, NSWorkspace.accessibilityDisplayOptionsDidChangeNotification),
            (NotificationCenter.default, .NSProcessInfoPowerStateDidChange),
        ]
        observers = sources.map { center, name in
            (center, center.addObserver(forName: name, object: nil, queue: .main) { _ in onChange() })
        }
    }

    func stop() {
        observers.forEach { center, observer in center.removeObserver(observer) }
        observers = []
    }
}
#endif
