#if os(macOS)
import AppKit

/// Whether VoiceOver or Switch Control runs. The system does not report the others, such as Voice
/// Control. For them the first question for the elements builds the tree.
final class AssistiveTechnology {
    private var observations: [NSKeyValueObservation] = []

    deinit { stop() }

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

    func stop() {
        observations.forEach { $0.invalidate() }
        observations = []
    }
}
#endif
