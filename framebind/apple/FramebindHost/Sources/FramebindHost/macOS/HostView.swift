#if os(macOS)
import AppKit
import QuartzCore

/// The view whose layer Rust draws into, on a native Mac. It is layer-backed: its backing layer is
/// the `CAMetalLayer` it makes, so AppKit lays it out and Rust fills it.
///
/// It sets what the view depends on (scale, colour space, opacity, the colour shown before the
/// first frame and behind a resize); Rust sets the rest of the layer (device, pixel format,
/// drawable count) when it takes the layer. It draws nothing itself: `updateLayer` is empty, so
/// AppKit never puts contents of its own into the layer.
final class HostView: NSView {
    /// Called once the view is in a window and after each change of its size or of the window's
    /// backing scale, with the layer's size in physical pixels (0 by 0 when the bounds have no
    /// area) and the scale.
    var onLayout: ((_ widthPixels: UInt32, _ heightPixels: UInt32, _ scale: CGFloat) -> Void)?

    /// Called with the safe area's four sides in physical pixels, rounded up, from the same places
    /// as `onLayout`. A titled window's content has none; Rust ignores a repeat.
    var onInsets: ((_ left: Int32, _ top: Int32, _ right: Int32, _ bottom: Int32) -> Void)?

    /// Called when the window's backing scale or colour space changed (a move to a screen of
    /// another density), before the layout that reports the new size.
    var onBackingChange: (() -> Void)?

    /// Called when the view's appearance changed between light and dark.
    var onAppearanceChange: (() -> Void)?

    /// Where the layer's colour comes from: the page colour for the dark or the light theme, packed
    /// as `framebind_host_page_color` gives it. The app delegate sets it to ask Rust, so the colour
    /// is the app's page and no colour is written in this file.
    var pageColor: ((_ dark: Bool) -> UInt32)? {
        didSet { showPageColor() }
    }

    /// Whether the page is dark: the last frame's background, and the system setting before a frame
    /// (`framebind_host_page_dark`). It picks which theme's page colour the layer shows before a
    /// frame covers it (the first show, and behind a resize).
    var pageIsDark = false {
        didSet { showPageColor() }
    }

    /// The colour the layer shows now, so a repeat of the same colour sets nothing.
    private var shownPageColor: UInt32?

    /// The layer Rust draws into, the view's backing layer.
    let metalLayer = CAMetalLayer()

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        // Rust presents into the layer; a resize must not ask AppKit to redraw it.
        layerContentsRedrawPolicy = .never
        metalLayer.isOpaque = true
        metalLayer.colorspace = CGColorSpace(name: CGColorSpace.sRGB)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("HostView is made in code")
    }

    override func makeBackingLayer() -> CALayer { metalLayer }

    override var wantsUpdateLayer: Bool { true }

    /// Empty: Rust draws the layer.
    override func updateLayer() {}

    override var isOpaque: Bool { true }

    /// Whether the view's appearance is a dark one.
    var appearanceIsDark: Bool {
        effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    }

    /// The window's backing scale, 0 when the view is in no window.
    var backingScale: CGFloat { window?.backingScaleFactor ?? 0 }

    /// Shows the page colour Rust gives for the current theme, on the layer and on the window
    /// behind it. It runs on every set of `pageIsDark`, which the app delegate makes after each
    /// frame, so a new look that gives the page another colour in the same theme shows too.
    func showPageColor() {
        guard let pageColor else { return }
        let packed = pageColor(pageIsDark)
        // 0 is what Rust answers for a host that is gone: the last colour stays.
        guard packed & 0xFF != 0, packed != shownPageColor else { return }
        shownPageColor = packed
        let color = Self.color(packed: packed)
        metalLayer.backgroundColor = color
        window?.backgroundColor = NSColor(cgColor: color)
    }

    /// A packed colour (red in the top byte, alpha in the low one) as an sRGB colour.
    private static func color(packed: UInt32) -> CGColor {
        let fullByte: CGFloat = 255
        func channel(_ shift: UInt32) -> CGFloat { CGFloat((packed >> shift) & 0xFF) / fullByte }
        return CGColor(
            srgbRed: channel(24), green: channel(16), blue: channel(8), alpha: channel(0))
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        shownPageColor = nil
        showPageColor()
        reportLayout()
    }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        reportLayout()
    }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        onBackingChange?()
        reportLayout()
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        onAppearanceChange?()
    }

    /// Sets the layer's scale and drawable size from the bounds and the window's backing scale,
    /// then reports the size and the insets. Nothing is reported while the view is in no window.
    func reportLayout() {
        let scale = backingScale
        guard scale > 0 else { return }
        metalLayer.contentsScale = scale
        let width = Self.pixels(bounds.width, scale: scale)
        let height = Self.pixels(bounds.height, scale: scale)
        let hasArea = width > 0 && height > 0
        metalLayer.drawableSize = hasArea ? CGSize(width: CGFloat(width), height: CGFloat(height)) : .zero
        onLayout?(hasArea ? width : 0, hasArea ? height : 0, scale)
        let insets = safeAreaInsets
        onInsets?(
            Self.insetPixels(insets.left, scale: scale), Self.insetPixels(insets.top, scale: scale),
            Self.insetPixels(insets.right, scale: scale), Self.insetPixels(insets.bottom, scale: scale))
    }

    /// Points to physical pixels, rounded up; 0 for a value that is not a finite length, and at
    /// most `Int32.max` (Rust caps it again).
    private static func insetPixels(_ points: CGFloat, scale: CGFloat) -> Int32 {
        let value = (points * scale).rounded(.up)
        guard value.isFinite, value > 0 else { return 0 }
        return Int32(min(value, CGFloat(Int32.max)))
    }

    /// Points to whole pixels: at least 1 for a side that has length, 0 for one that has none.
    private static func pixels(_ points: CGFloat, scale: CGFloat) -> UInt32 {
        let value = (points * scale).rounded()
        guard value.isFinite, value > 0 else { return 0 }
        return UInt32(min(max(value, 1), CGFloat(UInt32.max)))
    }
}
#endif
