#if os(iOS)
import QuartzCore
import UIKit

/// The view whose `CAMetalLayer` Rust draws into. It is apart from `HostView`, which takes the
/// input, so that a return from the background can replace the layer and keep the keyboard, the
/// gestures and the accessibility elements.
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
