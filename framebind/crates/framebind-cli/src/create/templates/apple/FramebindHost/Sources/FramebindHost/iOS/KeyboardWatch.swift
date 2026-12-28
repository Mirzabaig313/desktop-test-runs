#if os(iOS)
import UIKit

/// Where the soft keyboard goes, or the bar that a hardware keyboard leaves of it.
struct KeyboardFrame {
    /// The frame at the end of its animation, in the screen's coordinates.
    let end: CGRect
    /// Nil before iOS 16.1, which does not say it.
    let screen: UIScreen?
}

/// Follows the soft keyboard. Call `stop()` before the session ends.
@MainActor
final class KeyboardWatch {
    private var observers: [NSObjectProtocol] = []

    /// Calls `onChange` on the main thread before the keyboard moves, with nil when it goes.
    init(onChange: @escaping @MainActor (KeyboardFrame?) -> Void) {
        let names = [
            UIResponder.keyboardWillChangeFrameNotification, UIResponder.keyboardWillHideNotification,
        ]
        observers = names.map { name in
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { note in
                let hides = note.name == UIResponder.keyboardWillHideNotification
                let end = note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect
                let screen = note.object as? UIScreen
                MainActor.assumeIsolated {
                    onChange(hides ? nil : end.map { KeyboardFrame(end: $0, screen: screen) })
                }
            }
        }
    }

    func stop() {
        observers.forEach { NotificationCenter.default.removeObserver($0) }
        observers = []
    }
}
#endif
