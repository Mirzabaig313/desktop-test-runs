#if os(macOS)
import AppKit
import FramebindHostFFI
import QuartzCore

/// The view of a native Mac app. Its backing layer is the `CAMetalLayer` that Rust draws into, and
/// it hands the user's input to the app delegate through its callbacks.
final class HostView: NSView {
    /// The layer's size in physical pixels, 0 by 0 when the view has no area, and the scale. Runs
    /// once the view is in a window and after each change.
    var onLayout: ((_ widthPixels: UInt32, _ heightPixels: UInt32, _ scale: CGFloat) -> Void)?

    /// The safe area in physical pixels, rounded up.
    var onInsets: ((_ left: Int32, _ top: Int32, _ right: Int32, _ bottom: Int32) -> Void)?

    /// The window's scale or colour space changed. Runs before `onLayout`.
    var onBackingChange: (() -> Void)?

    /// Light or dark changed.
    var onAppearanceChange: (() -> Void)?

    /// The page's colour from Rust, packed as 0xRRGGBBAA. The layer shows it where no frame covers
    /// it, at the start and during a resize.
    var pageColor: ((_ dark: Bool) -> UInt32)? {
        didSet { showPageColor() }
    }

    var pageIsDark = false {
        didSet { showPageColor() }
    }

    private var shownPageColor: UInt32?

    var onTouch: ((TouchSample) -> Void)?

    var onCancelTouches: ((_ timeNanoseconds: Int64) -> Void)?

    var onSecondaryClick: ((_ xPixels: Float, _ yPixels: Float, _ timeNanoseconds: Int64) -> Void)?

    var onHover: ((_ xPixels: Float, _ yPixels: Float, _ timeNanoseconds: Int64) -> Void)?

    var onHoverEnd: (() -> Void)?

    /// A `FRAMEBIND_CURSOR_*` code.
    var cursorCode: (() -> Int32)?

    var onScroll: ((ScrollSample) -> Void)?

    /// True when the app took the key.
    var onKey: ((KeySample) -> Bool)?

    var pointerDown = false
    var pointerInside = false
    /// The cursor code last set, nil when the cursor is not this view's to set.
    var shownCursor: Int32?
    var scrollGesture = ScrollGesture()
    let heldKeys = HeldKeys()

    weak var session: HostSession?

    /// Runs after each call into the host that the text input makes, with whether a frame is
    /// wanted.
    var afterCall: ((Bool) -> Void)?

    /// The text input started or stopped holding the keyboard for a field.
    var onTextInputHeld: ((Bool) -> Void)?

    var onFirstResponderChange: ((_ isFirstResponder: Bool) -> Void)?

    /// Whether a field has the focus and its keys go to the input method.
    var textInputHeld = false
    /// Whether the input method has marked text.
    var inputMethodComposing = false
    /// The app moved the focus while the input method handled one key. What that key still brings
    /// was for the field before.
    var keyLeftItsField = false
    /// Whether the input method handles a key now. Dictation and the emoji viewer bring text
    /// without one.
    var isInterpretingKey = false
    /// Whether the focused field asks for the ASCII keyboard.
    var asciiInputWanted = false
    var romanInputOnly = false
    /// True while the app is not active.
    var inputSourcesSuspended = false
    /// The source the user had selected, and the Roman one in its place.
    var replacedInputSource: (user: NSTextInputSourceIdentifier, roman: NSTextInputSourceIdentifier)?
    /// How many of the text system's calls are running.
    var systemCalls = 0
    var isDraining = false
    /// How many key downs and primary clicks are being handled.
    var userActions = 0
    var pasteActionRuns = false
    let clipboard = Clipboard()
    let shareMenu = ShareMenu()

    let metalLayer = CAMetalLayer()

    /// AppKit's questions for the accessibility elements, which Rust answers. The point is in the
    /// view's points from its top left.
    var onAccessibilityElements: (() -> [Any]?)?
    var onAccessibilityHitTest: ((_ point: NSPoint) -> Any?)?
    var onAccessibilityFocused: (() -> Any?)?

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        // Rust presents into the layer, so a resize must not make AppKit redraw it.
        layerContentsRedrawPolicy = .never
        metalLayer.isOpaque = true
        metalLayer.colorspace = CGColorSpace(name: CGColorSpace.sRGB)
        installPointerTracking()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("HostView is made in code")
    }

    override func makeBackingLayer() -> CALayer { metalLayer }

    override var wantsUpdateLayer: Bool { true }

    /// Empty, since Rust draws the layer.
    override func updateLayer() {}

    override var isOpaque: Bool { true }

    override var acceptsFirstResponder: Bool { true }

    /// Nil while no field has the focus: macOS starts its text services, such as AutoFill's helper,
    /// for a window whose first responder has a context. It stays while the input sources are
    /// restricted, since only the context can give them back.
    override var inputContext: NSTextInputContext? {
        textInputHeld || romanInputOnly ? super.inputContext : nil
    }

    override func becomeFirstResponder() -> Bool {
        let became = super.becomeFirstResponder()
        if became { onFirstResponderChange?(true) }
        return became
    }

    override func resignFirstResponder() -> Bool {
        let resigned = super.resignFirstResponder()
        // The window still names this view as its first responder here.
        if resigned { onFirstResponderChange?(false) }
        return resigned
    }

    /// A key the app takes stops here. The rest go to the input method while a field has the focus,
    /// and to AppKit otherwise.
    override func keyDown(with event: NSEvent) {
        userAction {
            // A key without a code or a character always goes on.
            let taken = KeyPress.sample(of: event).map { onKey?($0) ?? false } ?? false
            let passOn = heldKeys.passesOn(keyCode: event.keyCode, taken: taken, isRepeat: event.isARepeat)
            // `onKey` has already moved the text input when the key changed the focus.
            if passOn, !passToTextInput(event) { super.keyDown(with: event) }
        }
    }

    override func keyUp(with event: NSEvent) {
        if heldKeys.end(keyCode: event.keyCode) { super.keyUp(with: event) }
    }

    /// The system's shortcut for a context menu, Control-Return by default. The app gets it as the
    /// keyboard's Menu key.
    @available(macOS 15.0, *)
    override func contextMenuKeyDown(_ event: NSEvent) {
        let key = KeySample(
            key: Int32(FRAMEBIND_KEY_CONTEXT_MENU), character: 0, modifiers: 0, isRepeat: event.isARepeat,
            soft: false)
        if onKey?(key) != true { super.contextMenuKeyDown(event) }
    }

    /// The app's elements stand in place of the view.
    override func isAccessibilityElement() -> Bool { false }

    override func accessibilityChildren() -> [Any]? { onAccessibilityElements?() }

    /// AppKit gives a point of the screen, from the bottom left.
    override func accessibilityHitTest(_ point: NSPoint) -> Any? {
        guard let window else { return super.accessibilityHitTest(point) }
        let inView = convert(window.convertPoint(fromScreen: point), from: nil)
        return onAccessibilityHitTest?(NSPoint(x: inView.x, y: bounds.height - inView.y))
            ?? super.accessibilityHitTest(point)
    }

    /// Without a focused element AppKit's own answer stands, which is the window.
    override var accessibilityFocusedUIElement: Any? {
        onAccessibilityFocused?() ?? super.accessibilityFocusedUIElement
    }

    var appearanceIsDark: Bool {
        effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    }

    /// 0 while the view is in no window.
    var backingScale: CGFloat { window?.backingScaleFactor ?? 0 }

    /// Runs after every frame, since the app can change its look.
    func showPageColor() {
        guard let pageColor else { return }
        let packed = pageColor(pageIsDark)
        // Rust answers 0 when the host is gone. The last colour stays.
        guard packed & 0xFF != 0, packed != shownPageColor else { return }
        shownPageColor = packed
        let color = Self.color(packed: packed)
        metalLayer.backgroundColor = color
        window?.backgroundColor = NSColor(cgColor: color)
    }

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
