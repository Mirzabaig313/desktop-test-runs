#if os(iOS)
import FramebindHostFFI
import Foundation
import UIKit

/// The system's display settings the app follows: Reduce Transparency, Increase Contrast (iOS's
/// Darker System Colors) and Low Power Mode. `flags` packs the three as the header's
/// `FRAMEBIND_DISPLAY_*` bits, and `start` calls back on the main queue after the system changes
/// any of them. The owner calls `stop()` before it ends the session.
final class DisplaySettings {
    private var observers: [NSObjectProtocol] = []

    deinit { stop() }

    /// The three settings now, each as its bit.
    static var flags: UInt32 {
        var flags: UInt32 = 0
        if UIAccessibility.isReduceTransparencyEnabled {
            flags |= UInt32(FRAMEBIND_DISPLAY_REDUCE_TRANSPARENCY)
        }
        if UIAccessibility.isDarkerSystemColorsEnabled {
            flags |= UInt32(FRAMEBIND_DISPLAY_INCREASE_CONTRAST)
        }
        if ProcessInfo.processInfo.isLowPowerModeEnabled {
            flags |= UInt32(FRAMEBIND_DISPLAY_POWER_SAVING)
        }
        return flags
    }

    /// Starts calling `onChange` on the main queue when one of the three changes. Low Power Mode's
    /// notification may arrive on another thread, and every call into the host is on the main one,
    /// so each observer names the main queue.
    func start(onChange: @escaping () -> Void) {
        let names: [Notification.Name] = [
            UIAccessibility.reduceTransparencyStatusDidChangeNotification,
            UIAccessibility.darkerSystemColorsStatusDidChangeNotification,
            .NSProcessInfoPowerStateDidChange,
        ]
        observers = names.map { name in
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { _ in onChange() }
        }
    }

    /// Stops the callbacks.
    func stop() {
        observers.forEach { NotificationCenter.default.removeObserver($0) }
        observers = []
    }
}
#endif
