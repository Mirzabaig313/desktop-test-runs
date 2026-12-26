#if os(iOS)
import FramebindHostFFI
import Foundation
import QuartzCore
import UIKit

/// Where a trackpad scroll is: whether its begin has been sent. Updates and an end follow a begin
/// only, so a scroll that never moved sends nothing.
struct ScrollGesture {
    var begun = false
}

extension HostView {
    /// Two pan recognizers that take scroll events and no touches (`allowedTouchTypes` is empty,
    /// so a click and drag stays a touch, `TouchInput.swift`): one for a mouse wheel
    /// (`.discrete`), one for a two-finger trackpad scroll (`.continuous`). One recognizer for
    /// both would not tell a wheel notch from a trackpad scroll, and a notch is applied at once
    /// where a trackpad scroll is a drag that flings.
    ///
    /// `translation(in:)` and `velocity(in:)` are sent unchanged, in points times the layer's
    /// scale: nothing here or in the framework inverts them, so the direction is the one UIKit
    /// reports for the user's scroll direction setting.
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

    /// A wheel: whatever the recognizer moved since the last call is one step, in whichever
    /// state it arrives.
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

    /// A trackpad scroll: `.began` is a begin and its first move, `.changed` a move, `.ended` the
    /// last move and an end with the release velocity, `.cancelled` and `.failed` a cancel (which
    /// the host takes as an end with no velocity, and as a cancelled Back swipe). Momentum events
    /// after the fingers lift are not used: the framework flings from the end's velocity. The host
    /// decides whether the gesture is a scroll or a Back swipe (`framebind_host_trackpad_back`);
    /// this sends the same calls for both.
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

    /// Sends what the recognizer moved since the last call: the begin first, with that move (it
    /// picks the axis and is not applied), then the update.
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

    /// The translation since the last call: it is read, then set back to zero.
    private func takeTranslation(of recognizer: UIPanGestureRecognizer) -> CGPoint {
        let translation = recognizer.translation(in: self)
        recognizer.setTranslation(.zero, in: self)
        return translation
    }

    private func send(
        _ phase: Int32, _ recognizer: UIPanGestureRecognizer, delta: CGPoint,
        velocity: CGPoint = .zero
    ) {
        let scale = layer.contentsScale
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

/// The codes of `framebind_host_scroll`'s phase, as Swift values.
enum ScrollInputPhase {
    static let step = Int32(FRAMEBIND_SCROLL_STEP)
    static let begin = Int32(FRAMEBIND_SCROLL_BEGIN)
    static let update = Int32(FRAMEBIND_SCROLL_UPDATE)
    static let end = Int32(FRAMEBIND_SCROLL_END)
    static let cancel = Int32(FRAMEBIND_SCROLL_CANCEL)
}
#endif
