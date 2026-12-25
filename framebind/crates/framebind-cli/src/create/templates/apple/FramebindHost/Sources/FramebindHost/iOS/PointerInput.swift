#if os(iOS)
import FramebindHostFFI
import Foundation
import UIKit

/// The hover recognizer's delegate: it lets the recognizer run beside the scroll recognizers (a
/// two-finger trackpad scroll, a wheel) and the left-edge pan, so a pointer resting over the window
/// blocks none of them. UIKit keeps a delegate weakly, so `HostView` holds this one.
final class HoverRecognizerDelegate: NSObject, UIGestureRecognizerDelegate {
    func gestureRecognizer(
        _ gestureRecognizer: UIGestureRecognizer,
        shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer
    ) -> Bool {
        true
    }
}

extension HostView: UIPointerInteractionDelegate {
    /// Makes the two things a pointer needs: a hover recognizer, which reports where the pointer is
    /// while no button is down (a mouse or a trackpad over the window; it never fires for a
    /// finger), and a pointer interaction, which draws the shape the app asks for.
    func installPointerInput() {
        let hover = UIHoverGestureRecognizer(target: self, action: #selector(hovered(_:)))
        hover.delegate = hoverDelegate
        addGestureRecognizer(hover)
        let interaction = UIPointerInteraction(delegate: self)
        addInteraction(interaction)
        pointerInteraction = interaction
    }

    /// The pointer moved over the view, or left it. UIKit gives no time with a hover, so it is the
    /// system uptime, the clock touches and frames use.
    @objc private func hovered(_ recognizer: UIHoverGestureRecognizer) {
        switch recognizer.state {
        case .began, .changed:
            let point = recognizer.location(in: self)
            let scale = layer.contentsScale
            let nanoseconds = Self.nanoseconds(ofSeconds: ProcessInfo.processInfo.systemUptime) ?? 0
            onHover?(Float(point.x * scale), Float(point.y * scale), nanoseconds)
        case .ended, .cancelled:
            onHoverEnd?()
        default:
            break
        }
    }

    /// Asks the interaction for a new style when the cursor Rust reports is not the one shown: the
    /// region's identifier is the cursor code (`pointerInteraction(_:regionFor:defaultRegion:)`),
    /// and `invalidate()` makes UIKit ask for the region again. Called
    /// after each hover and after each frame, since a layout change moves what is under a pointer
    /// that did not move.
    func syncCursor() {
        guard let cursorCode else { return }
        let code = cursorCode()
        guard code != shownCursor else { return }
        shownCursor = code
        pointerInteraction?.invalidate()
    }

    /// The one region of the view, named by the cursor code. A new code is a new region, so UIKit
    /// asks `pointerInteraction(_:styleFor:)` again while the pointer stays inside the view: the
    /// system asks for a style only when the pointer enters a region.
    func pointerInteraction(
        _ interaction: UIPointerInteraction, regionFor request: UIPointerRegionRequest,
        defaultRegion: UIPointerRegion
    ) -> UIPointerRegion? {
        let code = cursorCode?() ?? Int32(FRAMEBIND_CURSOR_DEFAULT)
        return UIPointerRegion(rect: bounds, identifier: NSNumber(value: code))
    }

    /// The shape for the cursor the app asks for. The arrow, and every shape the system draws as
    /// well as it can be, stay the system's own style (nil): the system keeps the arrow over
    /// buttons on a Mac and a hover effect on iPad. Only the beam over text is drawn here.
    func pointerInteraction(_ interaction: UIPointerInteraction, styleFor region: UIPointerRegion) -> UIPointerStyle? {
        guard let code = cursorCode?() else { return nil }
        shownCursor = code
        switch code {
        case Int32(FRAMEBIND_CURSOR_TEXT):
            return UIPointerStyle(shape: .verticalBeam(length: Self.beamLength))
        default:
            return nil
        }
    }

    /// The beam's length in points: a line of the Mac's 13-point body text.
    private static var beamLength: CGFloat { 18 }
}
#endif
