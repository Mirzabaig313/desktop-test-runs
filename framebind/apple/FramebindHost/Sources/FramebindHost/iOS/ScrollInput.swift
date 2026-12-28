#if os(iOS)
import FramebindHostFFI
import Foundation
import QuartzCore
import UIKit

/// Whether the begin of the trackpad scroll was sent. A scroll that never moved sends nothing.
struct ScrollGesture {
    var begun = false
}

extension HostView {
    /// One recognizer for wheels and one for trackpads, since the host applies a wheel notch at
    /// once and lets a trackpad scroll fling. Neither takes touches.
    ///
    /// The deltas already follow the user's scroll direction setting, so their signs stay.
    func installScrollRecognizers() {
        for (types, action) in [
            (UIScrollTypeMask.discrete, #selector(wheelScrolled(_:))),
            (UIScrollTypeMask.continuous, #selector(trackpadScrolled(_:))),
        ] {
            let recognizer = UIPanGestureRecognizer(target: self, action: action)
            recognizer.allowedScrollTypesMask = types
            recognizer.allowedTouchTypes = []
            recognizer.cancelsTouchesInView = false
            addGestureRecognizer(recognizer)
        }
    }

    @objc private func wheelScrolled(_ recognizer: UIPanGestureRecognizer) {
        switch recognizer.state {
        case .began, .changed, .ended:
            let delta = takeTranslation(of: recognizer)
            if delta != .zero {
                send(ScrollInputPhase.step, recognizer, delta: delta)
            }
        default:
            break
        }
    }

    /// The host flings from the velocity of the end, and decides whether the gesture is a scroll or
    /// a Back swipe.
    @objc private func trackpadScrolled(_ recognizer: UIPanGestureRecognizer) {
        switch recognizer.state {
        case .began:
            scrollGesture = ScrollGesture()
            move(recognizer)
        case .changed:
            move(recognizer)
        case .ended:
            move(recognizer)
            finish(recognizer, phase: ScrollInputPhase.end, velocity: recognizer.velocity(in: self))
        case .cancelled, .failed:
            finish(recognizer, phase: ScrollInputPhase.cancel)
        default:
            break
        }
    }

    /// The begin does not move the content, so its delta is sent again as the first update.
    private func move(_ recognizer: UIPanGestureRecognizer) {
        let delta = takeTranslation(of: recognizer)
        guard delta != .zero else { return }
        if !scrollGesture.begun {
            scrollGesture.begun = true
            send(ScrollInputPhase.begin, recognizer, delta: delta)
        }
        send(ScrollInputPhase.update, recognizer, delta: delta)
    }

    private func finish(
        _ recognizer: UIPanGestureRecognizer, phase: Int32, velocity: CGPoint = .zero
    ) {
        guard scrollGesture.begun else { return }
        scrollGesture.begun = false
        send(phase, recognizer, delta: .zero, velocity: velocity)
    }

    /// The move since the last call.
    private func takeTranslation(of recognizer: UIPanGestureRecognizer) -> CGPoint {
        let translation = recognizer.translation(in: self)
        recognizer.setTranslation(.zero, in: self)
        return translation
    }

    private func send(
        _ phase: Int32, _ recognizer: UIPanGestureRecognizer, delta: CGPoint,
        velocity: CGPoint = .zero
    ) {
        let scale = pixelsPerPoint
        let point = recognizer.location(in: self)
        onScroll?(
            ScrollSample(
                phase: phase,
                xPixels: Float(point.x * scale), yPixels: Float(point.y * scale),
                dxPixels: Float(delta.x * scale), dyPixels: Float(delta.y * scale),
                vxPixels: Float(velocity.x * scale), vyPixels: Float(velocity.y * scale),
                timeNanoseconds: Self.nanoseconds(ofSeconds: CACurrentMediaTime()) ?? 0))
    }
}

enum ScrollInputPhase {
    static let step = Int32(FRAMEBIND_SCROLL_STEP)
    static let begin = Int32(FRAMEBIND_SCROLL_BEGIN)
    static let update = Int32(FRAMEBIND_SCROLL_UPDATE)
    static let end = Int32(FRAMEBIND_SCROLL_END)
    static let cancel = Int32(FRAMEBIND_SCROLL_CANCEL)
}
#endif
