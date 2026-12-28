#if os(iOS)
import FramebindHostFFI
import Foundation
import UIKit

/// The scene delegate of an app with one Framebind host in one window. Subclass it and name the
/// subclass in Info.plist. A subclass can override `coversWhenInactive` and `captureCoverText`. One
/// that overrides a delegate method of this class has to call `super`.
///
/// Every call into the host ends with `afterCall`, which carries out what the app asked for and
/// schedules the next frame.
///
/// iOS refuses GPU work in the background, so an iPhone lets go of the layer there and gets a new
/// one on the return. A Mac Catalyst window keeps its layer. The order of the steps in the
/// background and foreground methods keeps old pictures of the page off the screen.
class HostSceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?

    /// Whether the privacy cover is up while the scene is not active, so that the app switcher
    /// shows nothing of the page. True by default.
    ///
    /// With false the page can be seen in the app switcher and under Control Center, a revealed
    /// secret too, and iOS keeps a picture of it. In the background the cover is still up when the
    /// page shows a secret or has just shown one: a secret field, sensitive text or what the app
    /// marked with `mark_secret`. The same holds when the last frame did not complete in time.
    var coversWhenInactive: Bool { true }

    /// What the cover says while the screen is recorded, mirrored or shared, in an app that hides
    /// all of itself then (`CaptureHiding::App`). VoiceOver speaks it. Nil shows an empty cover.
    var captureCoverText: String? { nil }

    private var captureWatch: CaptureWatch?
    /// Whether VoiceOver has spoken `captureCoverText` for this capture.
    private var hasSpoken = false

    /// Nil on a Mac, where a window is inactive whenever another one is in front.
    private var privacyCover: PrivacyCover?

    private var session: HostSession?
    private var driver: FrameDriver?
    private var hostView: HostView?
    private var displaySettings: DisplaySettings?
    /// Nil on a Mac, which has no soft keyboard.
    private var keyboardWatch: KeyboardWatch?
    private var assistiveTechnology: AssistiveTechnology?
    /// Rust keeps only its address, so it is released after the host has ended.
    private var accessibilityHook: AccessibilityHook?
    private var layerAttached = false
    /// Whether a layer was attached before.
    private var hasShown = false
    /// In physical pixels, for the attach on a return.
    private var lastLayout: (width: UInt32, height: UInt32, scale: CGFloat)?
    /// Whether the app is in the background, where no layer is attached. An iPhone's scene starts
    /// there, since UIKit calls `sceneWillEnterForeground` for a new scene too.
    private var isAway = HostSceneDelegate.startsAway
    #if targetEnvironment(macCatalyst)
    private static let startsAway = false
    #else
    private static let startsAway = true
    #endif
    /// What the last `config` call sent.
    private var configuredScale: CGFloat = 0

    func scene(
        _ scene: UIScene, willConnectTo connectionSession: UISceneSession,
        options connectionOptions: UIScene.ConnectionOptions
    ) {
        guard let windowScene = scene as? UIWindowScene else { return }
        let session = HostSession()
        self.session = session
        let controller = UIViewController()
        if session.hasHost {
            let view = HostView(frame: .zero)
            // The density first: the page colour and the first layout depend on it.
            session.setDensity(code: Self.densityCode(windowScene.traitCollection))
            #if targetEnvironment(macCatalyst)
            // The two-finger swipe goes back as in Safari. The user's "Swipe between pages" setting
            // is not read here.
            session.setTrackpadBack(true)
            #endif
            view.pageColor = { [weak self] dark in self?.session?.pageColor(dark: dark) ?? 0 }
            view.pageIsDark = windowScene.traitCollection.userInterfaceStyle == .dark
            view.onTraitChange = { [weak self, weak view] in
                guard let self, let session = self.session, let view else { return }
                self.afterCall(session.setDensity(code: Self.densityCode(view.traitCollection)))
                self.resendConfig()
            }
            let settings = DisplaySettings()
            session.setDisplay(flags: DisplaySettings.flags)
            settings.start { [weak self] in
                guard let self, let session = self.session else { return }
                self.afterCall(session.setDisplay(flags: DisplaySettings.flags))
                self.resendConfig()
            }
            displaySettings = settings
            let driver = FrameDriver(session: session)
            driver.onFrame = { [weak self, weak view] in
                guard let self, let session = self.session else { return false }
                view?.pageIsDark = session.pageIsDark
                return self.afterFrame()
            }
            self.driver = driver
            session.onWake = { [weak self] wanted in self?.afterCall(wanted) }
            view.onTouch = { [weak self] sample in
                guard let session = self?.session else { return }
                self?.afterCall(session.touch(sample))
            }
            view.onHover = { [weak self] x, y, time in
                guard let session = self?.session else { return }
                self?.afterCall(session.hover(xPixels: x, yPixels: y, timeNanoseconds: time))
            }
            view.onHoverEnd = { [weak self] in
                guard let session = self?.session else { return }
                self?.afterCall(session.hoverEnd())
            }
            view.cursorCode = { [weak self] in self?.session?.cursor ?? Int32(FRAMEBIND_CURSOR_DEFAULT) }
            view.onScroll = { [weak self] sample in
                guard let session = self?.session else { return }
                self?.afterCall(session.scroll(sample))
            }
            view.onCancelTouches = { [weak self] time in
                guard let session = self?.session else { return }
                self?.afterCall(session.cancelTouches(timeNanoseconds: time))
            }
            view.onBackSwipe = { [weak self] phase, dxPixels, vxPixelsPerSecond in
                guard let session = self?.session else { return }
                // A back that the app did not handle can still have cancelled a press, which needs
                // a frame.
                _ = session.backSwipe(phase: phase, dxPixels: dxPixels, vxPixelsPerSecond: vxPixelsPerSecond)
                self?.afterCall(true)
            }
            view.onBack = { [weak self] kind, fraction, edge in
                guard let session = self?.session else { return false }
                let handled = session.back(kind: kind, fraction: fraction, edge: edge)
                self?.afterCall(true)
                return handled
            }
            let onKey: (KeySample) -> Bool = { [weak self] sample in
                guard let session = self?.session else { return false }
                let answer = session.key(sample)
                self?.afterCall(answer.frame)
                return answer.handled
            }
            view.onKey = onKey
            view.keyInputView.onKey = onKey
            view.keyInputView.session = session
            view.keyInputView.afterCall = { [weak self] wanted in self?.afterCall(wanted) }
            view.keyInputView.onHeld = { [weak self] held in self?.session?.textView(held: held) }
            view.onInsets = { [weak self] left, top, right, bottom in
                guard let session = self?.session else { return }
                self?.afterCall(
                    session.insets(leftPixels: left, topPixels: top, rightPixels: right, bottomPixels: bottom))
            }
            view.onKeyboard = { [weak self] viewHeight, screenBottom, top, bottom in
                guard let session = self?.session else { return }
                self?.afterCall(
                    session.keyboard(
                        viewHeightPixels: viewHeight, screenBottomPixels: screenBottom, topPixels: top,
                        bottomPixels: bottom))
            }
            view.onLayout = { [weak self] width, height, scale in
                self?.layout(widthPixels: width, heightPixels: height, scale: scale)
            }
            connectAccessibility(session, view)
            hostView = view
            controller.view = view
            #if !targetEnvironment(macCatalyst)
            if !ProcessInfo.processInfo.isiOSAppOnMac {
                privacyCover = PrivacyCover(scene: windowScene) { [weak session] dark in
                    session?.pageColor(dark: dark) ?? 0
                }
                keyboardWatch = KeyboardWatch { [weak view] frame in view?.keyboard = frame }
            }
            #endif
            // Before the first frame, since a recording may already run.
            captureWatch = CaptureWatch(scene: windowScene) { [weak self] in self?.syncCapture() }
            syncCapture()
        } else {
            controller.view = Self.errorView()
            if HostSession.isCheckRun { session.failCheck() }
        }
        let window = UIWindow(windowScene: windowScene)
        window.rootViewController = controller
        window.makeKeyAndVisible()
        self.window = window
    }

    func sceneDidBecomeActive(_ scene: UIScene) {
        hostView?.takeKeyboardIfFree()
        syncCapture()
        if tellCover(Int32(FRAMEBIND_COVER_EVENT_ACTIVE)) { driver?.scheduleFrame(true) }
    }

    func sceneWillResignActive(_ scene: UIScene) {
        _ = tellCover(Int32(FRAMEBIND_COVER_EVENT_INACTIVE))
        hostView?.cancelAllTouches(at: ProcessInfo.processInfo.systemUptime)
        hostView?.releaseHeldKeys()
    }

    func sceneWillEnterForeground(_ scene: UIScene) {
        guard let session, let driver else { return }
        // First, while the cover is still up: the old layer may hold an old picture, and
        // `setForeground` tells Rust that the layer is gone.
        if isAway, hasShown { hostView?.replaceMetalView() }
        isAway = false
        session.setForeground(true)
        syncCapture()
        if !layerAttached { attachAgain() }
        // The background dropped the accessibility elements. With VoiceOver running they are built
        // again now, so that it hears of announcements at once.
        if layerAttached, AssistiveTechnology.isRunning { session.accessibilityAppear(running: true) }
        driver.scheduleFrame(true)
        syncBack()
    }

    func sceneDidEnterBackground(_ scene: UIScene) {
        guard let session, let driver else { return }
        #if targetEnvironment(macCatalyst)
        session.setForeground(false)
        #else
        // The cover first: the rest can take seconds, and iOS takes its picture of the app when
        // this method has returned.
        _ = tellCover(Int32(FRAMEBIND_COVER_EVENT_BACKGROUND))
        hostView?.dismissShareSheet()
        isAway = true
        layerAttached = false
        if !session.enterBackground() { privacyCover?.set(up: true) }
        #endif
        driver.pause()
    }

    func sceneDidDisconnect(_ scene: UIScene) {
        driver?.stop()
        driver = nil
        captureWatch?.stop()
        captureWatch = nil
        displaySettings?.stop()
        displaySettings = nil
        keyboardWatch?.stop()
        keyboardWatch = nil
        assistiveTechnology?.stop()
        assistiveTechnology = nil
        session?.destroy()
        session = nil
        accessibilityHook = nil
        layerAttached = false
        hasShown = false
        lastLayout = nil
        isAway = Self.startsAway
        hostView?.onAccessibilityElements = nil
        hostView?.onAccessibilityHitTest = nil
        hostView?.onLayout = nil
        hostView?.onTraitChange = nil
        hostView?.pageColor = nil
        hostView?.onInsets = nil
        hostView?.onKeyboard = nil
        hostView?.onTouch = nil
        hostView?.onHover = nil
        hostView?.onHoverEnd = nil
        hostView?.cursorCode = nil
        hostView?.onScroll = nil
        hostView?.onCancelTouches = nil
        hostView?.onBackSwipe = nil
        hostView?.onBack = nil
        hostView?.onKey = nil
        hostView?.keyInputView.onKey = nil
        hostView?.keyInputView.afterCall = nil
        hostView?.keyInputView.onHeld = nil
        hostView?.keyInputView.session = nil
        hostView = nil
        window?.rootViewController = nil
        window = nil
        // Last, so that nothing of the page shows under it.
        privacyCover = nil
    }

    /// A frame asked for inside `onFrame` is handed back to the driver, which schedules after it.
    private var inFrame = false
    private var frameOwed = false

    /// Connects the app's accessibility elements to `view`, and the state of VoiceOver and Switch
    /// Control to the host.
    private func connectAccessibility(_ session: HostSession, _ view: HostView) {
        let hook = AccessibilityHook { [weak self] in self?.afterCall(false) }
        accessibilityHook = hook
        if !session.attachAccessibility(view: view, hook: AccessibilityHook.call, context: hook) {
            // Not fatal: the app runs without accessibility elements.
            if HostSession.isCheckRun { session.failCheck() }
            assertionFailure("the accessibility attach was refused")
        }
        view.onAccessibilityElements = { [weak self] in self?.session?.accessibilityElements() }
        view.onAccessibilityHitTest = { [weak self] point in
            self?.session?.accessibilityHitTest(x: Double(point.x), y: Double(point.y))
        }
        let technology = AssistiveTechnology()
        technology.start { [weak self] in
            self?.session?.accessibilityAppear(running: AssistiveTechnology.isRunning)
        }
        assistiveTechnology = technology
    }

    /// Runs after every call into the host. The order matters: an accessibility action can focus a
    /// field, whose request then moves the keyboard, and a tap or a frame can change whether Back
    /// is possible.
    private func afterCall(_ wanted: Bool) {
        let flushed = session?.flushAccessibility() ?? false
        if let session { hostView?.drainRequests(session) }
        if inFrame {
            frameOwed = frameOwed || wanted || flushed
        } else {
            driver?.scheduleFrame(wanted || flushed)
        }
        syncBack()
        hostView?.syncCursor()
    }

    /// The after-call step of a frame. True when another frame is wanted.
    private func afterFrame() -> Bool {
        inFrame = true
        frameOwed = false
        defer { inFrame = false }
        afterCall(false)
        return tellCover(Int32(FRAMEBIND_COVER_EVENT_FRAME)) || frameOwed
    }

    /// Tells Rust what the scene did and shows or hides the cover as it answers. True when the
    /// renderer had stopped, the layer is attached again and a frame is wanted.
    private func tellCover(_ event: Int32) -> Bool {
        guard let session else { return false }
        let answer = session.cover(event: event, always: coversWhenInactive)
        privacyCover?.text = answer.isCaptured ? captureCoverText : nil
        privacyCover?.set(up: answer.isUp)
        coverCapture(answer.isCaptured)
        return answer.attachAgain && attachAgain()
    }

    /// Ends editing while the cover hides the app for a capture, and lets VoiceOver say why.
    /// Nothing happens on a Mac, which has no cover.
    private func coverCapture(_ isCaptured: Bool) {
        guard privacyCover != nil, let hostView else { return }
        hostView.isCovered = isCaptured
        let speaks = isCaptured && hostView.window?.windowScene?.activationState == .foregroundActive
        if speaks, !hasSpoken, let captureCoverText {
            UIAccessibility.post(notification: .announcement, argument: captureCoverText)
        }
        hasSpoken = speaks
    }

    /// Sends whether the screen is captured. After a change it draws at once, since that frame is
    /// the first without the secrets.
    private func syncCapture() {
        guard let session, let captureWatch, session.setCaptured(captureWatch.isCaptured) else { return }
        _ = tellCover(Int32(FRAMEBIND_COVER_EVENT_FRAME))
        if layerAttached { driver?.drawNow() }
        afterCall(true)
    }

    /// Attaches the layer at the last layout's size. True when it is attached.
    @discardableResult
    private func attachAgain() -> Bool {
        guard let last = lastLayout else { return false }
        layerAttached = false
        layout(widthPixels: last.width, heightPixels: last.height, scale: last.scale)
        return layerAttached
    }

    private func syncBack() {
        guard let session, let hostView else { return }
        hostView.backEnabled = session.canGoBack
    }

    private func layout(widthPixels: UInt32, heightPixels: UInt32, scale: CGFloat) {
        guard let session, let hostView, let driver else { return }
        lastLayout = (width: widthPixels, height: heightPixels, scale: scale)
        if layerAttached {
            // The scale first: the host converts the size and the insets with it.
            if scale != configuredScale { sendConfig(session, hostView, scale: scale) }
            if session.resize(widthPixels: widthPixels, heightPixels: heightPixels) { driver.drawNow() }
            return
        }
        guard !isAway, widthPixels > 0, heightPixels > 0 else { return }
        sendConfig(session, hostView, scale: scale)
        hostView.pageIsDark = session.pageIsDark
        layerAttached = session.attach(
            layer: hostView.metalView.layer, widthPixels: widthPixels, heightPixels: heightPixels)
        if layerAttached {
            hostView.takeKeyboardIfFree()
            if HostSession.isCheckRun, !hasShown { session.startCheckTimer() }
            #if FRAMEBIND_LAB
                session.startLabTimer()
            #endif
            driver.drawNow()
            // VoiceOver that runs at launch sends no notification. `sceneWillEnterForeground` tells
            // the host on a return.
            if !hasShown { session.accessibilityAppear(running: AssistiveTechnology.isRunning) }
            hasShown = true
        } else if HostSession.isCheckRun {
            session.failCheck()
        }
    }

    /// Sends dark mode, the text size and Bold Text after a change of one of them.
    private func resendConfig() {
        // In the background iOS switches between light and dark for its pictures of the app. The
        // next attach sends the settings that hold then.
        guard layerAttached, let session, let hostView else { return }
        afterCall(sendConfig(session, hostView, scale: configuredScale))
    }

    @discardableResult
    private func sendConfig(_ session: HostSession, _ hostView: HostView, scale: CGFloat) -> Bool {
        let dark = hostView.traitCollection.userInterfaceStyle == .dark
        configuredScale = scale
        return session.config(
            scale: Float(scale), fontScale: Self.fontScale(hostView.traitCollection),
            weightAdjustment: UIAccessibility.isBoldTextEnabled ? 300 : 0, dark: dark)
    }

    /// How much Dynamic Type enlarges the body text, which has 17 points at the default size.
    private static func fontScale(_ traits: UITraitCollection) -> Float {
        Float(UIFontMetrics(forTextStyle: .body).scaledValue(for: 17, compatibleWith: traits) / 17)
    }

    /// Small controls in a Catalyst window of the Mac idiom, which is used with a pointer.
    private static func densityCode(_ traits: UITraitCollection) -> Int32 {
        Int32(traits.userInterfaceIdiom == .mac ? FRAMEBIND_DENSITY_COMPACT : FRAMEBIND_DENSITY_TOUCH)
    }

    private static func errorView() -> UIView {
        let label = UILabel()
        label.text = "The host did not start."
        label.textAlignment = .center
        label.textColor = .label
        label.backgroundColor = .systemBackground
        return label
    }
}

/// Whether VoiceOver or Switch Control runs. The system does not report the others, such as Voice
/// Control. For them the first question for the elements builds the tree.
private final class AssistiveTechnology {
    private var observers: [NSObjectProtocol] = []

    deinit { stop() }

    static var isRunning: Bool {
        UIAccessibility.isVoiceOverRunning || UIAccessibility.isSwitchControlRunning
    }

    func start(onChange: @escaping () -> Void) {
        let names: [Notification.Name] = [
            UIAccessibility.voiceOverStatusDidChangeNotification,
            UIAccessibility.switchControlStatusDidChangeNotification,
        ]
        observers = names.map { name in
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { _ in onChange() }
        }
    }

    func stop() {
        observers.forEach { NotificationCenter.default.removeObserver($0) }
        observers = []
    }
}
#endif
