#if os(iOS)
import FramebindHostFFI
import QuartzCore
import UIKit

/// The app's view: it takes the input and holds the view with the layer Rust draws into
/// (`MetalView.swift`). UIKit code, used on iPhone and through Mac Catalyst.
///
/// It sets what the layer depends on (scale, size, the colour shown before the first frame and
/// behind a resize). It never overrides `draw(_:)`, so it has no backing store of its own.
final class HostView: UIView {
    /// The view with the Metal layer, under the text input view and as large as this one. A return
    /// from the background puts a new one in its place (`replaceMetalView`).
    private(set) var metalView = MetalView(frame: .zero)

    /// Physical pixels per point: the Metal layer's scale, which the frames are drawn at. This view's
    /// own layer is a plain one, whose scale UIKit chooses.
    var pixelsPerPoint: CGFloat { metalView.metalLayer.contentsScale }

    /// Called from `layoutSubviews` once the view is in a window, with the layer's size in
    /// physical pixels (0 by 0 when the bounds have no area) and the display scale.
    var onLayout: ((_ widthPixels: UInt32, _ heightPixels: UInt32, _ scale: CGFloat) -> Void)?

    /// Called with the safe area's four sides in physical pixels (each side's points times the
    /// layer's scale, rounded up, so content never sits under a bar by part of a pixel). It runs
    /// when the system changes the insets (the Catalyst title bar hiding in full screen) and from
    /// `layoutSubviews`, once the view is in a window. Rust ignores a repeat.
    var onInsets: ((_ left: Int32, _ top: Int32, _ right: Int32, _ bottom: Int32) -> Void)?

    /// Called when the view's traits change (the idiom among them), so the control density follows.
    var onTraitChange: (() -> Void)?

    /// Called for each touch sample (`TouchInput.swift`), and when the system takes the touches
    /// away, with the time of the cancel.
    var onTouch: ((TouchSample) -> Void)?
    var onCancelTouches: ((_ timeNanoseconds: Int64) -> Void)?

    /// Called when a mouse or trackpad pointer that is not pressed moves over the view
    /// (`PointerInput.swift`): its position in physical pixels and the time, and when it leaves.
    var onHover: ((_ xPixels: Float, _ yPixels: Float, _ timeNanoseconds: Int64) -> Void)?
    var onHoverEnd: (() -> Void)?

    /// The cursor the app asks for now, a `FRAMEBIND_CURSOR_*` code, which the pointer interaction
    /// turns into a style.
    var cursorCode: (() -> Int32)?

    /// The pointer interaction (`PointerInput.swift`) and the cursor code it last styled.
    var pointerInteraction: UIPointerInteraction?

    /// The hover recognizer's delegate (`PointerInput.swift`), held here because UIKit's reference
    /// to it is weak.
    let hoverDelegate = HoverRecognizerDelegate()
    var shownCursor = Int32(FRAMEBIND_CURSOR_DEFAULT)

    /// Called for each wheel step and each phase of a trackpad scroll (`ScrollInput.swift`).
    var onScroll: ((ScrollSample) -> Void)?

    /// Called for each phase of the left-edge pan (`BackGesture.swift`): the phase code, the move
    /// since the last call and the release speed, in physical pixels.
    var onBackSwipe: ((_ phase: Int32, _ dxPixels: Float, _ vxPixelsPerSecond: Float) -> Void)?

    /// Sends a back event for the VoiceOver escape and returns whether the app handled it: the
    /// kind, the progress and the edge as `framebind_host_back` takes them.
    var onBack: ((_ kind: Int32, _ fraction: Float, _ edge: Int32) -> Bool)?

    /// UIKit's two questions for the app's accessibility elements: the view's own, in order, and
    /// the one at a point in the view's points. The scene delegate answers them from Rust. They
    /// change nothing in the app, so no after-call step follows.
    var onAccessibilityElements: (() -> [Any]?)?
    var onAccessibilityHitTest: ((_ point: CGPoint) -> Any?)?

    /// Whether the app can go back now, from `framebind_host_can_go_back` (the scene delegate
    /// sets it after every call into Rust and every frame). The left-edge pan is on only then.
    var backEnabled = false {
        didSet {
            guard backEnabled != oldValue else { return }
            backRecognizer?.isEnabled = backEnabled
        }
    }

    /// The left-edge pan (`BackGesture.swift`).
    var backRecognizer: UIScreenEdgePanGestureRecognizer?

    /// Called for each hardware key press (`KeyPresses.swift`): true when the app took it, and
    /// the press then does not go on to UIKit.
    var onKey: ((KeySample) -> Bool)?

    /// The hardware keys that are down, shared with the text input view: a key that begins in one
    /// view and ends in the other (the first responder moved while it was down) finds its record.
    private let heldKeys: HeldKeys

    /// The text input connection (`KeyInputView.swift`): a direct subview at the origin, with no
    /// size. It is a stored property so the view that owns it, and the request drain, reach it
    /// without a search of the subviews. It adopts `UITextInput` and is first responder while a
    /// field has the focus. The scene delegate's request drain (`RequestDrain.swift`) moves the
    /// keyboard between this view and it.
    let keyInputView: KeyInputView

    /// Whether the request drain is running: the edits it sends do not start a second drain.
    var isDraining = false

    /// The pasteboard the request drain carries copies, clears and pastes out on
    /// (`Clipboard.swift`). A stored property, so the last copy's `changeCount` lives as long as
    /// the view.
    let clipboard = Clipboard()

    /// The share sheet while it is shown (`PlatformActions.swift`): it goes when the app leaves the
    /// screen.
    weak var shareSheet: UIActivityViewController?

    /// The numbers the touches that are down hold.
    var touchIds = TouchIds()

    /// Where the trackpad scroll in progress is.
    var scrollGesture = ScrollGesture()

    /// Where the layer's colour comes from: the page colour for the dark or the light theme, packed
    /// as `framebind_host_page_color` gives it. The scene delegate sets it to ask Rust, so the
    /// colour is the app's page and no colour is written in this file.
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

    /// Shows the page colour Rust gives for the current theme. It runs on every set of
    /// `pageIsDark`, which the scene delegate makes after each frame, so a new look that gives the
    /// page another colour in the same theme shows too.
    func showPageColor() {
        guard let pageColor else { return }
        let packed = pageColor(pageIsDark)
        // 0 is what Rust answers for a host that is gone: the last colour stays.
        guard packed & 0xFF != 0, packed != shownPageColor else { return }
        shownPageColor = packed
        metalView.metalLayer.backgroundColor = Self.color(packed: packed)
    }

    /// Puts a fresh Metal layer in the old one's place, for a return from the background: the old
    /// layer may still hold a picture of the app from before, and the fresh one shows the page's colour
    /// until its first frame. Rust has let go of the old layer by then. When this returns, the change is
    /// with the system, or in the transaction the caller has open: the old layer is gone from the screen
    /// no later than any change made after this.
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

    /// A packed colour (red in the top byte, alpha in the low one) as an sRGB colour.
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
        // The text input view lost the keyboard to the system. The host view takes it back one turn
        // later, when nothing else holds it. The host's window holds no other responder (the host
        // makes the window, this view and the text input view itself), so nothing is taken from one.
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

    /// The view takes the hardware keyboard: it is the first responder, so a key press reaches
    /// `pressesBegan` (the scene delegate makes it first responder once the layer is attached).
    /// Not under the cover of a capture.
    override var canBecomeFirstResponder: Bool { !isCovered }

    /// Whether the privacy cover hides the whole app for a capture of the screen: editing has ended then
    /// and no key reaches the app until the cover is off. Never true for the cover of a scene that is
    /// not active, under which a password manager fills a field.
    var isCovered = false {
        didSet {
            guard isCovered != oldValue else { return }
            keyInputView.isCovered = isCovered
            guard isCovered else { return takeKeyboardIfFree() }
            if keyInputView.isFirstResponder { _ = keyInputView.resignFirstResponder() }
            if isFirstResponder { _ = resignFirstResponder() }
        }
    }

    /// Takes the keyboard back for this view unless it or the text input view holds it already, so
    /// the scene becoming active (and the first attach) never take it from a field that has it.
    func takeKeyboardIfFree() {
        guard !isFirstResponder, !keyInputView.isFirstResponder else { return }
        becomeFirstResponder()
    }

    /// A key the app takes stops here; the rest go to `super`, so UIKit's own path (the system's
    /// Command shortcuts, the text system) still sees them.
    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        // A press the text input view passed on to its `super` reaches this view through the
        // responder chain; Rust has answered it once already, so it goes on without a second call.
        if keyInputView.isFirstResponder {
            super.pressesBegan(presses, with: event)
            return
        }
        // `onKey` runs the after-call step, which may move the first responder and so reach
        // `resignFirstResponder`; no access to `heldKeys` is open while it runs.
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

    /// Forgets the keys that are down: no end comes for them (the view or the scene lost the
    /// focus).
    func releaseHeldKeys() {
        heldKeys.releaseAll()
    }

    /// The view is the container of the app's elements, not an element itself.
    override var isAccessibilityElement: Bool {
        get { false }
        set {}
    }

    /// The app's elements (VoiceOver, Switch Control, Voice Control, the Mac's accessibility
    /// clients). UIKit's first question is what makes Rust build the tree.
    override var accessibilityElements: [Any]? {
        get { onAccessibilityElements?() }
        set {}
    }

    /// The app's element at `point`, taken as a point of the screen, as AccessKit's adapter takes
    /// it: UIKit's header names no space, and for a window at the screen's origin the two are the
    /// same. The SDK declares the method from iOS 18.
    @available(iOS 18.0, *)
    override func accessibilityHitTest(_ point: CGPoint, event: UIEvent?) -> Any? {
        guard let window else { return nil }
        return onAccessibilityHitTest?(convert(point, from: window.screen.coordinateSpace))
    }

    /// The VoiceOver two-finger scrub (the escape gesture) is a back: it goes where the left-edge
    /// pan goes. True when the app handled it.
    override func accessibilityPerformEscape() -> Bool {
        onBack?(BackCode.invoked, 0, BackCode.noEdge) ?? false
    }

    override func traitCollectionDidChange(_ previousTraitCollection: UITraitCollection?) {
        super.traitCollectionDidChange(previousTraitCollection)
        onTraitChange?()
        // A new display scale changes the pixel size of an unchanged bounds, which no other
        // callback reports: lay out again so the host gets the scale, the size and the insets.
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
