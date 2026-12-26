import FramebindHostFFI
import Foundation

/// What Rust's accessibility hook reaches: it holds the step to run and has an address to hand
/// over as the hook's context. Rust calls `call` from inside an element's method or a call into
/// the host, so the step runs in the main queue's next turn, which also comes while a menu is
/// open or a window is resized. Its owner keeps it until the host has ended.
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
