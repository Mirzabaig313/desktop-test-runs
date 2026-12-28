#if os(iOS)
import FramebindHostFFI
import Foundation
import UIKit

/// Reduce Transparency, Increase Contrast (Darker System Colors in UIKit), Reduce Motion and Low
/// Power Mode, as `FRAMEBIND_DISPLAY_*` bits. Call `stop()` before the session ends.
final class DisplaySettings {
    private var observers: [NSObjectProtocol] = []

    deinit { stop() }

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
        if UIAccessibility.isReduceMotionEnabled {
            flags |= UInt32(FRAMEBIND_DISPLAY_REDUCE_MOTION)
        }
        return flags
    }

    /// Calls `onChange` on the main queue after each change, one of Bold Text too. The power notification can arrive on
    /// another thread.
    func start(onChange: @escaping () -> Void) {
        let names: [Notification.Name] = [
            UIAccessibility.reduceTransparencyStatusDidChangeNotification,
            UIAccessibility.darkerSystemColorsStatusDidChangeNotification,
            UIAccessibility.reduceMotionStatusDidChangeNotification,
            UIAccessibility.boldTextStatusDidChangeNotification,
            .NSProcessInfoPowerStateDidChange,
        ]
        observers = names.map { name in
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { _ in onChange() }
        }
    }

    func stop() {
        observers.forEach { NotificationCenter.default.removeObserver($0) }
        observers = []
    }
}
#endif
