#if os(iOS)
import FramebindHostFFI
import UIKit

extension HostView {
    /// A pan from the screen's left edge, which goes back. It is off until the app can go back
    /// (`backEnabled`), so a swipe on the root page reaches the platform. It takes fingers only
    /// (`.direct`): a mouse click is no edge swipe, and the Mac's Back is Escape, Command-[ and
    /// the two-finger trackpad swipe.
    ///
    /// `cancelsTouchesInView` is true, so a press that began on the content is cancelled when the
    /// pan takes the gesture (Rust cancels the press as well, when the swipe starts). The pan
    /// sends UIKit's own numbers in physical pixels, and the host decides everything:
    /// `.began` is a begin and its first move, `.changed` a move, `.ended` the last move and an
    /// end with the release speed, `.cancelled` and `.failed` a cancel.
    ///
    /// Fingers only, so on Mac Catalyst this pan does not fire from a click or a trackpad.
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
            let speed = Float(recognizer.velocity(in: self).x * layer.contentsScale)
            sendSwipe(BackSwipePhase.end, vxPixelsPerSecond: speed)
        case .cancelled, .failed:
            sendSwipe(BackSwipePhase.cancel)
        default:
            break
        }
    }

    /// Sends what the pan moved since the last call: it is read, then set back to zero.
    private func moveSwipe(_ recognizer: UIScreenEdgePanGestureRecognizer) {
        let translation = recognizer.translation(in: self)
        recognizer.setTranslation(.zero, in: self)
        guard translation.x != 0 else { return }
        sendSwipe(BackSwipePhase.move, dxPixels: Float(translation.x * layer.contentsScale))
    }

    private func sendSwipe(_ phase: Int32, dxPixels: Float = 0, vxPixelsPerSecond: Float = 0) {
        onBackSwipe?(phase, dxPixels, vxPixelsPerSecond)
    }
}

/// The codes of `framebind_host_back_swipe`'s phase, as Swift values.
enum BackSwipePhase {
    static let begin = Int32(FRAMEBIND_SWIPE_BEGIN)
    static let move = Int32(FRAMEBIND_SWIPE_MOVE)
    static let end = Int32(FRAMEBIND_SWIPE_END)
    static let cancel = Int32(FRAMEBIND_SWIPE_CANCEL)
}

/// The codes of `framebind_host_back`'s kind and edge that the shell sends, as Swift values.
enum BackCode {
    static let invoked = Int32(FRAMEBIND_BACK_INVOKED)
    static let noEdge = Int32(FRAMEBIND_EDGE_NONE)
}
#endif
