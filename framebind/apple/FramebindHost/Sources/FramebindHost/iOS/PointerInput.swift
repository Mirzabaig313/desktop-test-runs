#if os(iOS)
import FramebindHostFFI
import Foundation
import UIKit

/// Lets the hover run beside the scroll recognizers and the edge pan. UIKit keeps a delegate
/// weakly, so `HostView` holds this one.
final class HoverRecognizerDelegate: NSObject, UIGestureRecognizerDelegate {
    func gestureRecognizer(
        _ gestureRecognizer: UIGestureRecognizer,
        shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer
    ) -> Bool {
        true
    }
}

extension HostView: UIPointerInteractionDelegate {
    /// Reports a pointer with no button down, which a finger never is, and shows the cursor the app
    /// asks for.
    func installPointerInput() {
        let hover = UIHoverGestureRecognizer(target: self, action: #selector(hovered(_:)))
        hover.delegate = hoverDelegate
        addGestureRecognizer(hover)
        let interaction = UIPointerInteraction(delegate: self)
        addInteraction(interaction)
        pointerInteraction = interaction
    }

    /// UIKit gives no time with a hover, so this takes the uptime, the clock of touches and frames.
    @objc private func hovered(_ recognizer: UIHoverGestureRecognizer) {
        switch recognizer.state {
        case .began, .changed:
            let point = recognizer.location(in: self)
            let scale = pixelsPerPoint
            let nanoseconds = Self.nanoseconds(ofSeconds: ProcessInfo.processInfo.systemUptime) ?? 0
            onHover?(Float(point.x * scale), Float(point.y * scale), nanoseconds)
        case .ended, .cancelled:
            onHoverEnd?()
        default:
            break
        }
    }

    /// Follows the cursor Rust asks for, which can change under a pointer that rests.
    func syncCursor() {
        guard let cursorCode else { return }
        let code = cursorCode()
        guard code != shownCursor else { return }
        shownCursor = code
        pointerInteraction?.invalidate()
    }

    /// The cursor code names the region. UIKit asks for a style only when the pointer enters a
    /// region, and a new code makes a new one.
    func pointerInteraction(
        _ interaction: UIPointerInteraction, regionFor request: UIPointerRegionRequest,
        defaultRegion: UIPointerRegion
    ) -> UIPointerRegion? {
        let code = cursorCode?() ?? Int32(FRAMEBIND_CURSOR_DEFAULT)
        return UIPointerRegion(rect: bounds, identifier: NSNumber(value: code))
    }

    /// Only the beam over text is the app's. Every other cursor stays the system's.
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

    /// A line of 13-point text.
    private static var beamLength: CGFloat { 18 }
}
#endif
