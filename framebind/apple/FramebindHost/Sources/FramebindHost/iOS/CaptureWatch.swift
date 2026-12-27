#if os(iOS)
import UIKit

/// Whether the system says that the scene is recorded, mirrored or shared, and each change of it: the
/// trait `sceneCaptureState` from iOS 17 on, `UIScreen.isCaptured` with its notification on iOS 16, each
/// told on the main thread. It decides nothing: the owner sends the value to Rust. The system tells of a
/// capture once it runs, says not which kind it is, and is reported to miss some; it never tells of a
/// screenshot before it is taken.
@MainActor
final class CaptureWatch {
    private weak var scene: UIWindowScene?
    private var observer: NSObjectProtocol?

    /// Calls `onChange` on each change until `stop`, and reads nothing now.
    init(scene: UIWindowScene, onChange: @escaping @MainActor () -> Void) {
        self.scene = scene
        if #available(iOS 17.0, *) {
            // UIKit drops the registration with the scene.
            scene.registerForTraitChanges([UITraitSceneCaptureState.self]) { (_: UIWindowScene, _) in onChange() }
        } else {
            observer = NotificationCenter.default.addObserver(
                forName: UIScreen.capturedDidChangeNotification, object: nil, queue: .main
            ) { _ in MainActor.assumeIsolated { onChange() } }
        }
    }

    /// The value now. A scene that is gone is not captured: nothing of it shows.
    var isCaptured: Bool {
        guard let scene else { return false }
        if #available(iOS 17.0, *) { return scene.traitCollection.sceneCaptureState == .active }
        return scene.screen.isCaptured
    }

    func stop() {
        if let observer { NotificationCenter.default.removeObserver(observer) }
        observer = nil
    }
}
#endif
