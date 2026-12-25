#if os(macOS)
import AppKit

/// The assistive technologies the system reports as running: VoiceOver and Switch Control, from
/// `NSWorkspace`. `start` calls back on the main queue after one starts or stops. The others do not
/// say that they run (Voice Control, Full Keyboard Access, Accessibility Inspector, and every
/// other program with the Accessibility permission), and AppKit's first question for the elements
/// stands for them.
final class AssistiveTechnology {
    private var observations: [NSKeyValueObservation] = []

    deinit { stop() }

    /// Whether one of them runs now.
    static var isRunning: Bool {
        NSWorkspace.shared.isVoiceOverEnabled || NSWorkspace.shared.isSwitchControlEnabled
    }

    func start(onChange: @escaping () -> Void) {
        let changed: (NSWorkspace, NSKeyValueObservedChange<Bool>) -> Void = { _, _ in
            DispatchQueue.main.async { onChange() }
        }
        observations = [
            NSWorkspace.shared.observe(\.isVoiceOverEnabled, changeHandler: changed),
            NSWorkspace.shared.observe(\.isSwitchControlEnabled, changeHandler: changed),
        ]
    }

    /// Stops the callbacks.
    func stop() {
        observations.forEach { $0.invalidate() }
        observations = []
    }
}
#endif
