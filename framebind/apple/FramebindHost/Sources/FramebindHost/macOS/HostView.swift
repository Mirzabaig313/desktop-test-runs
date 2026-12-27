#if os(macOS)
import AppKit
import FramebindHostFFI
import QuartzCore

/// The view whose layer Rust draws into, on a native Mac. It is layer-backed: its backing layer is
/// the `CAMetalLayer` it makes, so AppKit lays it out and Rust fills it.
///
/// It sets what the view depends on (scale, colour space, opacity, the colour shown before the
/// first frame and behind a resize); Rust sets the rest of the layer (device, pixel format,
/// drawable count) when it takes the layer. It draws nothing itself: `updateLayer` is empty, so
/// AppKit never puts contents of its own into the layer.
///
/// It takes the input and hands it on through its callbacks: the primary button, the hover and
/// the cursor (`PointerInput.swift`), the secondary click (there too), the wheel and the trackpad
/// (`ScrollInput.swift`), the keys (`KeyPresses.swift`, and `keyDown` and `keyUp` here) and the
/// menu bar's items that are the app's (`MenuActions.swift`).
///
/// It is also the text input client (`TextInputView.swift`): while a field has the focus, a key
/// Rust passes on goes to the input method. The platform requests are carried out by its drain
/// (`RequestDrain.swift`), with the pasteboard in `Clipboard.swift`.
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

    /// Called with each touch of the primary mouse button (`PointerInput.swift`).
    var onTouch: ((TouchSample) -> Void)?

    /// Called to end every gesture, with the time in nanoseconds: the window stopped being key or
    /// is hidden while the button was down.
    var onCancelTouches: ((_ timeNanoseconds: Int64) -> Void)?

    /// Called with a secondary click's position in physical pixels and the time.
    var onSecondaryClick: ((_ xPixels: Float, _ yPixels: Float, _ timeNanoseconds: Int64) -> Void)?

    /// Called with the pointer's position in physical pixels and the time while no button is down.
    var onHover: ((_ xPixels: Float, _ yPixels: Float, _ timeNanoseconds: Int64) -> Void)?

    /// Called when the pointer leaves the view, or its window stops being key or is hidden.
    var onHoverEnd: (() -> Void)?

    /// The cursor Rust asks for, a `FRAMEBIND_CURSOR_*` code.
    var cursorCode: (() -> Int32)?

    /// Called with each wheel step and trackpad scroll phase (`ScrollInput.swift`).
    var onScroll: ((ScrollSample) -> Void)?

    /// Called with each key down (`KeyPresses.swift`); true when the app took it.
    var onKey: ((KeySample) -> Bool)?

    /// Whether the primary button's press was sent and has not ended.
    var pointerDown = false
    /// Whether the pointer is over the view in a key window, as the tracking area last said.
    var pointerInside = false
    /// The cursor code last set, nil when the cursor is not this view's to set.
    var shownCursor: Int32?
    /// The trackpad scroll in progress.
    var scrollGesture = ScrollGesture()
    /// Where each key down went, so its up goes the same way.
    let heldKeys = HeldKeys()

    /// The host session, for the text input's queries and edits; set by the app delegate.
    weak var session: HostSession?

    /// Runs the after-call step with the frame bit of a call the text input made: the request
    /// drain, the frame, the cursor and Secure Event Input.
    var afterCall: ((Bool) -> Void)?

    /// Told when the text input starts or stops being held, for `framebind_host_text_view`.
    var onTextInputHeld: ((Bool) -> Void)?

    /// Told when the view became (true) or stopped being (false) the window's first responder.
    var onFirstResponderChange: ((_ isFirstResponder: Bool) -> Void)?

    /// Whether a field has the focus and its keys go to the input method (`RequestDrain.swift`).
    var textInputHeld = false
    /// Whether the input method holds marked text it set and has not ended.
    var inputMethodComposing = false
    /// Whether the app moved the focus to another field while the input method handles one key
    /// (`passToTextInput`): what the key still brings was for the field before.
    var keyLeftItsField = false
    /// Whether the input method handles a key now. A focus that moves at any other time marks no key:
    /// dictation, the emoji viewer and Voice Control bring their text with none.
    var isInterpretingKey = false
    /// Whether the focused field asks for the ASCII keyboard (`followInputSources`).
    var asciiInputWanted = false
    /// Whether the input context allows the Roman input sources only.
    var romanInputOnly = false
    /// Whether the app is not active, so nothing restricts the input sources.
    var inputSourcesSuspended = false
    /// The user's input source and the Roman one that replaced it; identifiers, not text.
    var replacedInputSource: (user: NSTextInputSourceIdentifier, roman: NSTextInputSourceIdentifier)?
    /// The text system's calls into this view that are running.
    var systemCalls = 0
    /// Whether the request drain runs, so an edit it sends starts no second drain.
    var isDraining = false
    /// The user's key downs and primary clicks being handled (`userAction`).
    var userActions = 0
    /// Whether the paste action runs (`paste(_:)`).
    var pasteActionRuns = false
    /// The pasteboard for the copy and paste requests.
    let clipboard = Clipboard()
    /// The sharing menu for the share request.
    let shareMenu = ShareMenu()

    /// The layer Rust draws into, the view's backing layer.
    let metalLayer = CAMetalLayer()

    /// AppKit's three questions for the app's accessibility elements: the view's own, in order, the
    /// one at a point in the view's points from its top left, and the one the app's focus is on.
    /// The app delegate answers them from Rust. They change nothing in the app, so no after-call
    /// step follows.
    var onAccessibilityElements: (() -> [Any]?)?
    var onAccessibilityHitTest: ((_ point: NSPoint) -> Any?)?
    var onAccessibilityFocused: (() -> Any?)?

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        // Rust presents into the layer; a resize must not ask AppKit to redraw it.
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

    /// Empty: Rust draws the layer.
    override func updateLayer() {}

    override var isOpaque: Bool { true }

    /// The view takes the keyboard: the app delegate makes it the window's first responder, so a
    /// key reaches `keyDown`.
    override var acceptsFirstResponder: Bool { true }

    override func becomeFirstResponder() -> Bool {
        let became = super.becomeFirstResponder()
        if became { onFirstResponderChange?(true) }
        return became
    }

    override func resignFirstResponder() -> Bool {
        let resigned = super.resignFirstResponder()
        // The window still names this view as its first responder while this runs.
        if resigned { onFirstResponderChange?(false) }
        return resigned
    }

    /// A key the app takes stops here, and so do the repeats of a down it took; the rest go to the
    /// input method while a field has the focus (`passToTextInput`), else to `super`, so AppKit's
    /// own path (the window's key view loop, the beep for a key nothing takes) still sees them
    /// (`HeldKeys.passesOn`).
    override func keyDown(with event: NSEvent) {
        userAction {
            // A key with no code and no character is not sent and always goes on.
            let taken = KeyPress.sample(of: event).map { onKey?($0) ?? false } ?? false
            let passOn = heldKeys.passesOn(keyCode: event.keyCode, taken: taken, isRepeat: event.isARepeat)
            // `onKey` ran the after-call step, so the drain has already moved the text input for a
            // focus this key changed.
            if passOn, !passToTextInput(event) { super.keyDown(with: event) }
        }
    }

    /// A key's up goes where its down went: to AppKit when the down did, nowhere when the app took
    /// it.
    override func keyUp(with event: NSEvent) {
        if heldKeys.end(keyCode: event.keyCode) { super.keyUp(with: event) }
    }

    /// The system's key for a context menu (macOS 15: Control-Return, or what the user chose), sent
    /// as the keyboard's Menu key: the focused field opens its menu. AppKit's own handling follows
    /// when the app does not take it.
    @available(macOS 15.0, *)
    override func contextMenuKeyDown(_ event: NSEvent) {
        let key = KeySample(
            key: Int32(FRAMEBIND_KEY_CONTEXT_MENU), character: 0, modifiers: 0, isRepeat: event.isARepeat,
            soft: false)
        if onKey?(key) != true { super.contextMenuKeyDown(event) }
    }

    /// The view is no element itself: AppKit lists the app's elements in its place, in the window.
    override func isAccessibilityElement() -> Bool { false }

    /// The app's elements (VoiceOver, Switch Control, and every program with the Accessibility
    /// permission). AppKit's first question is what makes Rust build the tree.
    override func accessibilityChildren() -> [Any]? { onAccessibilityElements?() }

    /// The app's element at `point`, which is a point of the screen from its bottom left; the
    /// view's own points go up too, and Rust's go down from the top left.
    override func accessibilityHitTest(_ point: NSPoint) -> Any? {
        guard let window else { return super.accessibilityHitTest(point) }
        let inView = convert(window.convertPoint(fromScreen: point), from: nil)
        return onAccessibilityHitTest?(NSPoint(x: inView.x, y: bounds.height - inView.y))
            ?? super.accessibilityHitTest(point)
    }

    /// The app's element that has the keyboard focus. AppKit asks the first responder, and with
    /// none (the focus is on nothing, or nothing asked for the elements before) its own answer
    /// stands, the window. Whether the window is key is not asked: while a menu is open or the
    /// About panel is in front, the field is still where the app's focus is.
    override var accessibilityFocusedUIElement: Any? {
        onAccessibilityFocused?() ?? super.accessibilityFocusedUIElement
    }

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
