#if os(iOS)
import FramebindHostFFI
import UIKit

extension HostView {
    /// The pan from the left edge that goes back. It is on only while the app can go back, so a
    /// swipe on the root page is the platform's. It takes fingers only: on a Mac, Back is Escape,
    /// Command-[ or a two-finger swipe.
    func installBackRecognizer() {
        let recognizer = UIScreenEdgePanGestureRecognizer(target: self, action: #selector(edgePanned(_:)))
        recognizer.edges = .left
        recognizer.cancelsTouchesInView = true
        recognizer.allowedTouchTypes = [NSNumber(value: UITouch.TouchType.direct.rawValue)]
        recognizer.isEnabled = backEnabled
        addGestureRecognizer(recognizer)
        backRecognizer = recognizer
    }

    @objc private func edgePanned(_ recognizer: UIScreenEdgePanGestureRecognizer) {
        switch recognizer.state {
        case .began:
            sendSwipe(BackSwipePhase.begin)
            moveSwipe(recognizer)
        case .changed:
            moveSwipe(recognizer)
        case .ended:
            moveSwipe(recognizer)
            let speed = Float(recognizer.velocity(in: self).x * pixelsPerPoint)
            sendSwipe(BackSwipePhase.end, vxPixelsPerSecond: speed)
        case .cancelled, .failed:
            sendSwipe(BackSwipePhase.cancel)
        default:
            break
        }
    }

    /// Sends the move since the last call.
    private func moveSwipe(_ recognizer: UIScreenEdgePanGestureRecognizer) {
        let translation = recognizer.translation(in: self)
        recognizer.setTranslation(.zero, in: self)
        guard translation.x != 0 else { return }
        sendSwipe(BackSwipePhase.move, dxPixels: Float(translation.x * pixelsPerPoint))
    }

    private func sendSwipe(_ phase: Int32, dxPixels: Float = 0, vxPixelsPerSecond: Float = 0) {
        onBackSwipe?(phase, dxPixels, vxPixelsPerSecond)
    }
}

enum BackSwipePhase {
    static let begin = Int32(FRAMEBIND_SWIPE_BEGIN)
    static let move = Int32(FRAMEBIND_SWIPE_MOVE)
    static let end = Int32(FRAMEBIND_SWIPE_END)
    static let cancel = Int32(FRAMEBIND_SWIPE_CANCEL)
}

enum BackCode {
    static let invoked = Int32(FRAMEBIND_BACK_INVOKED)
    static let noEdge = Int32(FRAMEBIND_EDGE_NONE)
}
#endif
