#if os(iOS)
import FramebindHostFFI
import QuartzCore
import UIKit

/// The app's view on an iPhone, an iPad and Mac Catalyst. It takes the input and hands it to the
/// scene delegate through its callbacks. `metalView` shows what Rust draws.
final class HostView: UIView {
    /// `replaceMetalView` puts a new one here.
    private(set) var metalView = MetalView(frame: .zero)

    /// The Metal layer's scale. This view's own layer has the scale UIKit chose.
    var pixelsPerPoint: CGFloat { metalView.metalLayer.contentsScale }

    /// The layer's size in physical pixels, 0 by 0 when the view has no area, and the scale. Runs
    /// on each layout in a window.
    var onLayout: ((_ widthPixels: UInt32, _ heightPixels: UInt32, _ scale: CGFloat) -> Void)?

    /// The safe area in physical pixels, rounded up so that no content is under a bar by a part of
    /// a pixel.
    var onInsets: ((_ left: Int32, _ top: Int32, _ right: Int32, _ bottom: Int32) -> Void)?

    /// The soft keyboard in physical pixels down from this view's top, all 0 for none.
    var onKeyboard:
        ((_ viewHeight: Float, _ screenBottom: Float, _ top: Float, _ bottom: Float) -> Void)?

    /// Kept, since a layout moves the view under a keyboard that stays.
    var keyboard: KeyboardFrame? {
        didSet { reportKeyboard() }
    }

    var onTraitChange: (() -> Void)?

    var onTouch: ((TouchSample) -> Void)?
    var onCancelTouches: ((_ timeNanoseconds: Int64) -> Void)?

    var onHover: ((_ xPixels: Float, _ yPixels: Float, _ timeNanoseconds: Int64) -> Void)?
    var onHoverEnd: (() -> Void)?

    /// A `FRAMEBIND_CURSOR_*` code.
    var cursorCode: (() -> Int32)?

    var pointerInteraction: UIPointerInteraction?

    /// Held here, since UIKit keeps it weakly.
    let hoverDelegate = HoverRecognizerDelegate()
    var shownCursor = Int32(FRAMEBIND_CURSOR_DEFAULT)

    var onScroll: ((ScrollSample) -> Void)?

    /// One phase of the pan from the left edge, in physical pixels.
    var onBackSwipe: ((_ phase: Int32, _ dxPixels: Float, _ vxPixelsPerSecond: Float) -> Void)?

    /// A back event for VoiceOver's escape gesture. True when the app handled it.
    var onBack: ((_ kind: Int32, _ fraction: Float, _ edge: Int32) -> Bool)?

    /// UIKit's questions for the accessibility elements, which Rust answers. The point is in the
    /// view's points.
    var onAccessibilityElements: (() -> [Any]?)?
    var onAccessibilityHitTest: ((_ point: CGPoint) -> Any?)?

    /// Whether the app can go back now. The pan from the left edge is on only then.
    var backEnabled = false {
        didSet {
            guard backEnabled != oldValue else { return }
            backRecognizer?.isEnabled = backEnabled
        }
    }

    var backRecognizer: UIScreenEdgePanGestureRecognizer?

    /// True when the app took the key.
    var onKey: ((KeySample) -> Bool)?

    /// Shared with the text input view, since the first responder can move while a key is down.
    private let heldKeys: HeldKeys

    /// The first responder while a field has the focus. It has no size.
    let keyInputView: KeyInputView

    var isDraining = false

    let clipboard = Clipboard()

    /// The share sheet while it is open.
    weak var shareSheet: UIActivityViewController?

    var touchIds = TouchIds()

    var scrollGesture = ScrollGesture()

    /// The page's colour from Rust, packed as 0xRRGGBBAA. The layer shows it where no frame covers
    /// it, at the start and during a resize.
    var pageColor: ((_ dark: Bool) -> UInt32)? {
        didSet { showPageColor() }
    }

    var pageIsDark = false {
        didSet { showPageColor() }
    }

    private var shownPageColor: UInt32?

    /// Runs after every frame, since the app can change its look.
    func showPageColor() {
        guard let pageColor else { return }
        let packed = pageColor(pageIsDark)
        // Rust answers 0 when the host is gone. The last colour stays.
        guard packed & 0xFF != 0, packed != shownPageColor else { return }
        shownPageColor = packed
        metalView.metalLayer.backgroundColor = Self.color(packed: packed)
    }

    /// Puts a new Metal layer in place of the old one, which may still hold a picture of the page
    /// from before the app went to the background. Rust has let go of the old layer by then. The
    /// flush takes it off the screen before any later change shows.
    func replaceMetalView() {
        let old = metalView
        let fresh = MetalView(frame: bounds)
        fresh.metalLayer.contentsScale = old.metalLayer.contentsScale
        fresh.metalLayer.drawableSize = old.metalLayer.drawableSize
        fresh.metalLayer.backgroundColor = old.metalLayer.backgroundColor
        insertSubview(fresh, at: 0)
        old.removeFromSuperview()
        metalView = fresh
        CATransaction.flush()
    }

    static func color(packed: UInt32) -> CGColor {
        let fullByte: CGFloat = 255
        func channel(_ shift: UInt32) -> CGFloat { CGFloat((packed >> shift) & 0xFF) / fullByte }
        return CGColor(
            srgbRed: channel(24), green: channel(16), blue: channel(8), alpha: channel(0))
    }

    override init(frame: CGRect) {
        let held = HeldKeys()
        heldKeys = held
        keyInputView = KeyInputView(heldKeys: held)
        super.init(frame: frame)
        insertSubview(metalView, at: 0)
        addSubview(keyInputView)
        // The system took the keyboard from a field. Hardware keys still have to reach the app, so
        // this view takes it one turn later, unless something else has it by then.
        keyInputView.onLostKeyboard = { [weak self] in
            DispatchQueue.main.async { self?.takeKeyboardIfFree() }
        }
        isOpaque = true
        isMultipleTouchEnabled = true
        installScrollRecognizers()
        installBackRecognizer()
        installPointerInput()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("HostView is made in code")
    }

    /// Hardware keys go to the first responder. Not while the cover of a capture is up.
    override var canBecomeFirstResponder: Bool { !isCovered }

    /// The privacy cover hides the whole app because of a capture. Editing ends, and no key reaches
    /// the app. It stays false under the cover of an inactive scene, where a password manager can
    /// fill in a field.
    var isCovered = false {
        didSet {
            guard isCovered != oldValue else { return }
            keyInputView.isCovered = isCovered
            guard isCovered else { return takeKeyboardIfFree() }
            if keyInputView.isFirstResponder { _ = keyInputView.resignFirstResponder() }
            if isFirstResponder { _ = resignFirstResponder() }
        }
    }

    /// Makes this view the first responder, unless a field has the keyboard.
    func takeKeyboardIfFree() {
        guard !isFirstResponder, !keyInputView.isFirstResponder else { return }
        becomeFirstResponder()
    }

    /// A key the app takes stops here. The rest go on to UIKit.
    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        // The text input view passed this press on through the responder chain, and Rust has
        // already answered it.
        if keyInputView.isFirstResponder {
            super.pressesBegan(presses, with: event)
            return
        }
        // `onKey` can move the first responder, whose `resignFirstResponder` also changes
        // `heldKeys`.
        let begins = KeyPress.begin(presses) { onKey?($0) ?? false }
        let rest = heldKeys.record(begins)
        if !rest.isEmpty { super.pressesBegan(rest, with: event) }
    }

    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if keyInputView.isFirstResponder {
            super.pressesEnded(presses, with: event)
            return
        }
        let rest = heldKeys.end(presses)
        if !rest.isEmpty { super.pressesEnded(rest, with: event) }
    }

    override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if keyInputView.isFirstResponder {
            super.pressesCancelled(presses, with: event)
            return
        }
        let rest = heldKeys.end(presses)
        if !rest.isEmpty { super.pressesCancelled(rest, with: event) }
    }

    override func resignFirstResponder() -> Bool {
        let resigned = super.resignFirstResponder()
        if resigned { releaseHeldKeys() }
        return resigned
    }

    /// No end comes for the keys that are down.
    func releaseHeldKeys() {
        heldKeys.releaseAll()
    }

    /// The app's elements stand in place of the view.
    override var isAccessibilityElement: Bool {
        get { false }
        set {}
    }

    override var accessibilityElements: [Any]? {
        get { onAccessibilityElements?() }
        set {}
    }

    /// Takes `point` as a point of the screen, since UIKit does not say which space it is in. Both
    /// are the same for a full-screen window.
    @available(iOS 18.0, *)
    override func accessibilityHitTest(_ point: CGPoint, event: UIEvent?) -> Any? {
        guard let window else { return nil }
        return onAccessibilityHitTest?(convert(point, from: window.screen.coordinateSpace))
    }

    /// VoiceOver's two-finger scrub goes back.
    override func accessibilityPerformEscape() -> Bool {
        onBack?(BackCode.invoked, 0, BackCode.noEdge) ?? false
    }

    override func traitCollectionDidChange(_ previousTraitCollection: UITraitCollection?) {
        super.traitCollectionDidChange(previousTraitCollection)
        onTraitChange?()
        // A new scale changes the size in pixels and not in points, so nothing else asks for a
        // layout.
        if previousTraitCollection?.displayScale != traitCollection.displayScale { setNeedsLayout() }
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        setNeedsLayout()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard let window else { return }
        let scale = window.screen.nativeScale
        metalView.frame = bounds
        metalView.metalLayer.contentsScale = scale
        let width = Self.pixels(bounds.width, scale: scale)
        let height = Self.pixels(bounds.height, scale: scale)
        let hasArea = width > 0 && height > 0
        metalView.metalLayer.drawableSize =
            hasArea ? CGSize(width: CGFloat(width), height: CGFloat(height)) : .zero
        onLayout?(hasArea ? width : 0, hasArea ? height : 0, scale)
        reportInsets()
        reportKeyboard()
    }

    override func safeAreaInsetsDidChange() {
        super.safeAreaInsetsDidChange()
        reportInsets()
    }

    private func reportInsets() {
        guard let window else { return }
        let scale = window.screen.nativeScale
        let insets = safeAreaInsets
        onInsets?(
            Self.insetPixels(insets.left, scale: scale), Self.insetPixels(insets.top, scale: scale),
            Self.insetPixels(insets.right, scale: scale), Self.insetPixels(insets.bottom, scale: scale))
    }

    private func reportKeyboard() {
        guard let window else { return }
        let screen = window.screen
        guard let keyboard, keyboard.screen == nil || keyboard.screen === screen else {
            onKeyboard?(0, 0, 0, 0)
            return
        }
        let space = screen.coordinateSpace
        let frame = convert(keyboard.end, from: space)
        let scale = screen.nativeScale
        onKeyboard?(
            Float(bounds.height * scale), Float(convert(space.bounds, from: space).maxY * scale),
            Float(frame.minY * scale), Float(frame.maxY * scale))
    }

    /// Rounded up, and 0 for a value that is not a length.
    private static func insetPixels(_ points: CGFloat, scale: CGFloat) -> Int32 {
        let value = (points * scale).rounded(.up)
        guard value.isFinite, value > 0 else { return 0 }
        return Int32(min(value, CGFloat(Int32.max)))
    }

    /// At least 1 for a side that has a length.
    private static func pixels(_ points: CGFloat, scale: CGFloat) -> UInt32 {
        let value = (points * scale).rounded()
        guard value.isFinite, value > 0 else { return 0 }
        return UInt32(min(max(value, 1), CGFloat(UInt32.max)))
    }
}
#endif
