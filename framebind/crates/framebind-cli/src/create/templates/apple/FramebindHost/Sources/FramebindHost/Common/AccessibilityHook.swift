import FramebindHostFFI
import Foundation

/// The context of Rust's accessibility hook. `call` runs the step in the main queue's next turn,
/// since Rust calls it from inside a call into the host. Keep the object until the host has ended.
final class AccessibilityHook {
    private let run: () -> Void

    init(run: @escaping () -> Void) {
        self.run = run
    }

    static let call: framebind_accessibility_hook_fn = { context in
        guard let context else { return }
        let hook = Unmanaged<AccessibilityHook>.fromOpaque(context).takeUnretainedValue()
        DispatchQueue.main.async { hook.run() }
    }
}
