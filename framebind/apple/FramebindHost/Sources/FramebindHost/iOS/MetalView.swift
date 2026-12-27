#if os(iOS)
import QuartzCore
import UIKit

/// The view whose layer Rust draws into, and nothing else: it takes no touch and has no element, and
/// `HostView`, whose first subview it is, takes the input. It is a view of its own so that a return to
/// the screen can put a fresh layer in the old one's place (`HostView.replaceMetalView`) while the
/// keyboard, the focus, the gestures and the accessibility container stay where they are.
///
/// Rust sets the layer's device, pixel format and drawable count when it takes it; `HostView` sets the
/// scale, the size and the colour shown before the first frame. It never overrides `draw(_:)`, so it
/// has no backing store of its own.
final class MetalView: UIView {
    override class var layerClass: AnyClass { CAMetalLayer.self }

    var metalLayer: CAMetalLayer { unsafeDowncast(layer, to: CAMetalLayer.self) }

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
        isOpaque = true
        metalLayer.isOpaque = true
        metalLayer.colorspace = CGColorSpace(name: CGColorSpace.sRGB)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("MetalView is made in code")
    }
}
#endif
