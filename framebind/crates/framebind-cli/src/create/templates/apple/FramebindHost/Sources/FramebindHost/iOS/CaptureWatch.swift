#if os(iOS)
import UIKit

/// Whether the system says that the scene is recorded, mirrored or shared. iOS 17 has a trait for
/// it, iOS 16 a notification. The system tells of a capture only after it has begun and can miss
/// one, and it never tells of a screenshot beforehand.
@MainActor
final class CaptureWatch {
    private weak var scene: UIWindowScene?
    private var observer: NSObjectProtocol?

    /// Calls `onChange` on the main thread after each change.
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
