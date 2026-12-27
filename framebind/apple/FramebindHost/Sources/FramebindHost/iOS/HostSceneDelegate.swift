#if os(iOS)
import FramebindHostFFI
import Foundation
import UIKit

/// The scene delegate of an app that shows one Framebind host in one window. An app subclasses it
/// (the gallery's `SceneDelegate` does) and names the subclass in `Info.plist`.
///
/// It makes the window, the view, the session and the frame driver, and sends the display config.
/// It attaches the layer on the first layout that has an area, and draws a frame after the attach
/// and after each resize; the driver draws the rest. The view's touches and scrolls go to the
/// session, and `sceneWillResignActive` cancels the touches. The view's safe area goes to the
/// session as it changes, so the page starts below the Catalyst title bar and inside an iPhone's
/// bars; the host converts it with the scale `config` sets, whichever call came first.
///
/// The view is the first responder, so hardware key presses reach it (`KeyPresses.swift`): the
/// host says which ones the app takes, and the rest go on to UIKit. While a field has the focus
/// the view's `keyInputView` (`KeyInputView.swift`) is first responder instead, and the after-call
/// step first carries out the platform requests the call or frame queued (`RequestDrain.swift`).
///
/// The control density follows the idiom: `Compact` for a Mac window, `Touch` otherwise, sent at
/// connect, before any frame, and when the view's traits change. The page colour the layer shows
/// before a frame is Rust's (`HostView.pageColor`). Reduce Transparency, Increase Contrast and
/// Low Power Mode are read at connect and again on their notifications (`DisplaySettings.swift`).
///
/// On Mac Catalyst the host is told once, at connect, that a two-finger horizontal swipe may go
/// back (`setTrackpadBack`); a scroll that no scroll view takes with its direction then goes back
/// as the edge pan does, over the same back events.
///
/// A hover recognizer and a pointer interaction (`PointerInput.swift`) send the pointer's
/// position to the host and draw the cursor it asks for.
///
/// After every call into the host and after every frame it reads whether Back is possible
/// (`afterCall`, `syncBack`), and the view's left-edge pan is on only then. The pan and the
/// VoiceOver escape go to the host as back events.
/// A delivery posted by the host's wake hook (a channel value, a `spawn` result or a
/// picture that came from another thread at rest) ends with the same after-call step
/// (`HostSession.onWake`).
///
/// The app's accessibility elements hang under the view (`connectAccessibility`): the view's two
/// questions go to the session, and the after-call step begins with the flush that runs what the
/// elements queued and posts UIKit's notifications.
///
/// `sceneDidEnterBackground` hides the app and `sceneWillEnterForeground` shows it. An iPhone refuses
/// GPU work in the background, so there the layer is let go too (`HostSession.enterBackground`) and no
/// layout attaches one before the return. The return first puts a fresh layer in the place of the old
/// one, which may hold an old picture (`HostView.replaceMetalView`), then attaches it and draws at once.
/// A renderer that stopped is replaced while the scene is active, once for each time. A Mac Catalyst
/// window keeps its layer: it may draw while it is hidden.
///
/// On an iPhone the privacy cover (`PrivacyCover.swift`) is over the app whenever the scene is not
/// active: in the app switcher, under Control Centre and a system alert, and in the background. An app
/// turns that off with `coversWhenInactive`.
///
/// Whether the screen is recorded, mirrored or shared goes to Rust at connect, on each change
/// (`CaptureWatch.swift`), and once more on a return and when the scene is active, since the system is
/// reported to miss some changes. Rust then leaves the app's secrets out of every frame it makes, or
/// says that the cover is up, as the app chose in `AppConfig::hide_in_capture`.
///
/// On `sceneDidDisconnect` it stops the driver and ends the host first and releases the view after.
class HostSceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?

    /// Whether the privacy cover is over the app while its scene is not active: true, so the app
    /// switcher, and the picture iOS keeps of the app, show the page's colour and nothing of the page.
    ///
    /// A subclass that answers false keeps the page in sight while the scene is only inactive, a revealed
    /// secret included: nothing is hidden in the live card of the app switcher, under Control Centre and
    /// under a system alert. The picture iOS keeps then shows the page, its texts and pictures too,
    /// or an empty page when iOS takes it while the renderer lets go. Only when a secret is on the page as
    /// the app goes to the background, or was a moment before, is the cover up all the same, until the
    /// return: a secret field, masked or not, sensitive text, or what the app marked with `mark_secret`. It is up as well when the last frame was not completed in time.
    var coversWhenInactive: Bool { true }

    /// What the cover says while it is up because the screen is recorded, mirrored or shared, in the app's
    /// own words: nil, so it is empty. It shows only in an app that hides all of itself then
    /// (`CaptureHiding::App`), and VoiceOver speaks it, as the cover itself is no accessibility element.
    var captureCoverText: String? { nil }

    private var captureWatch: CaptureWatch?
    /// `captureCoverText` was spoken since the scene was active and the cover of a capture was up.
    private var hasSpoken = false

    /// The cover; none on Mac Catalyst and for an iPhone app on a Mac, where a window is not active
    /// whenever another one is.
    private var privacyCover: PrivacyCover?

    private var session: HostSession?
    private var driver: FrameDriver?
    private var hostView: HostView?
    private var displaySettings: DisplaySettings?
    private var assistiveTechnology: AssistiveTechnology?
    /// The context of Rust's accessibility hook, which keeps only its address: it goes after the
    /// host ends.
    private var accessibilityHook: AccessibilityHook?
    private var layerAttached = false
    /// Whether a layer was attached before: what the first one starts is not started again.
    private var hasShown = false
    /// The last layout's size in physical pixels and scale, for the attach on a return.
    private var lastLayout: (width: UInt32, height: UInt32, scale: CGFloat)?
    /// Whether the app is in the background, where no layer is attached. An iPhone's scene starts so:
    /// UIKit calls `sceneWillEnterForeground` for a new scene too, and not for one it connects in the
    /// background. A Mac Catalyst window is never away.
    private var isAway = HostSceneDelegate.startsAway
    #if targetEnvironment(macCatalyst)
    private static let startsAway = false
    #else
    private static let startsAway = true
    #endif
    /// The display scale the last `config` call sent, so a later layout sends it again only when
    /// the scale changed (a window moved to a screen of another density).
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
            // The density first: the page colour is asked for at once, and a Mac window's page is
            // not the phone's. It is also before the first frame, so the first layout has the
            // density's sizes.
            session.setDensity(code: Self.densityCode(windowScene.traitCollection))
            #if targetEnvironment(macCatalyst)
            // The two-finger swipe goes back on a Mac, as in Safari. It is always on: nothing reads
            // the "Swipe between pages" setting, and the iPhone build never turns it on.
            session.setTrackpadBack(true)
            #endif
            view.pageColor = { [weak self] dark in self?.session?.pageColor(dark: dark) ?? 0 }
            view.pageIsDark = windowScene.traitCollection.userInterfaceStyle == .dark
            view.onTraitChange = { [weak self, weak view] in
                guard let self, let session = self.session, let view else { return }
                self.afterCall(session.setDensity(code: Self.densityCode(view.traitCollection)))
                // Light or dark. Away, iOS turns both on in turn for the switcher's pictures; the next
                // attach sends the one that holds then.
                if self.layerAttached {
                    self.afterCall(self.sendConfig(session, view, scale: self.configuredScale))
                }
            }
            let settings = DisplaySettings()
            session.setDisplay(flags: DisplaySettings.flags)
            settings.start { [weak self] in
                guard let self, let session = self.session else { return }
                self.afterCall(session.setDisplay(flags: DisplaySettings.flags))
            }
            displaySettings = settings
            let driver = FrameDriver(session: session)
            driver.onFrame = { [weak self, weak view] in
                guard let self, let session = self.session else { return false }
                view?.pageIsDark = session.pageIsDark
                return self.afterFrame()
            }
            self.driver = driver
            // A value from another thread at rest: the delivery its wake posted ends with the
            // after-call step, as a touch does, so a wanted frame unpauses the link.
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
                // A frame is wanted whatever the answer: a back the app did not handle may still
                // have cancelled a press, and its frame is owed (Android's `sendBack` does the same).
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
            }
            #endif
            // Before the first frame: a recording may run already.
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

    /// The host view takes the keyboard back when the scene becomes active, unless it or the
    /// text input view has it already: a field that holds the keyboard must not lose it here.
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
        // Before all else, while the cover is still up: the old layer may hold an old picture, and
        // `setForeground` tells Rust that it is gone.
        if isAway, hasShown { hostView?.replaceMetalView() }
        isAway = false
        session.setForeground(true)
        syncCapture()
        if !layerAttached { attachAgain() }
        // The move to the background dropped the tree. With VoiceOver running it is built again
        // now, so an announcement made before UIKit's first question is spoken. With none running
        // nothing is said: a tree UIKit asked for on its own stays on.
        if layerAttached, AssistiveTechnology.isRunning { session.accessibilityAppear(running: true) }
        driver.scheduleFrame(true)
        syncBack()
    }

    func sceneDidEnterBackground(_ scene: UIScene) {
        guard let session, let driver else { return }
        #if targetEnvironment(macCatalyst)
        session.setForeground(false)
        #else
        // The cover first, and on the screen: the rest can take seconds, and the system takes its
        // picture of the app once this method has returned.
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
        // Last: nothing of the page is left under it.
        privacyCover = nil
    }

    /// Whether the after-call step runs inside a frame (`afterFrame`): the frame ends with its own
    /// scheduling, so a frame asked for meanwhile is handed back to it and not scheduled here.
    private var inFrame = false
    private var frameOwed = false

    /// Connects the app's accessibility elements to `view`: its address and the hook to Rust,
    /// UIKit's two questions to the session, and the system's assistive technologies to
    /// `accessibilityAppear`, which the first layout with a layer also calls.
    private func connectAccessibility(_ session: HostSession, _ view: HostView) {
        let hook = AccessibilityHook { [weak self] in self?.afterCall(false) }
        accessibilityHook = hook
        if !session.attachAccessibility(view: view, hook: AccessibilityHook.call, context: hook) {
            // Only a mistake in this file is refused here: the app then runs with no elements.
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

    /// What every call into the host ends with: the accessibility flush, then the platform
    /// requests the call or the flush queued, carried out (a field an accessibility action
    /// focused gets the keyboard in this turn), then the frame either asked for, then whether Back
    /// is possible, since a tap or a frame may have pushed or popped a page.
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

    /// The after-call step of a frame, which runs the flush and the drain and follows Back. True
    /// when one of them asked for another frame.
    private func afterFrame() -> Bool {
        inFrame = true
        frameOwed = false
        defer { inFrame = false }
        afterCall(false)
        return tellCover(Int32(FRAMEBIND_COVER_EVENT_FRAME)) || frameOwed
    }

    /// Tells Rust what the scene did, puts the cover up or takes it off as it answers, and attaches the
    /// layer again when the renderer stopped. True when a layer was attached and a frame is wanted.
    private func tellCover(_ event: Int32) -> Bool {
        guard let session else { return false }
        let answer = session.cover(event: event, always: coversWhenInactive)
        privacyCover?.text = answer.isCaptured ? captureCoverText : nil
        privacyCover?.set(up: answer.isUp)
        coverCapture(answer.isCaptured)
        return answer.attachAgain && attachAgain()
    }

    /// Ends editing while the cover hides the whole app for a capture, and says why. Nothing where the
    /// shell has no cover: the app is used there as ever.
    private func coverCapture(_ isCaptured: Bool) {
        guard privacyCover != nil, let hostView else { return }
        hostView.isCovered = isCaptured
        let speaks = isCaptured && hostView.window?.windowScene?.activationState == .foregroundActive
        if speaks, !hasSpoken, let captureCoverText {
            UIAccessibility.post(notification: .announcement, argument: captureCoverText)
        }
        hasSpoken = speaks
    }

    /// Sends whether the screen is captured. On a change the cover is asked for again and a frame is drawn
    /// now, not at the next tick: it is the first one without the secrets.
    private func syncCapture() {
        guard let session, let captureWatch, session.setCaptured(captureWatch.isCaptured) else { return }
        _ = tellCover(Int32(FRAMEBIND_COVER_EVENT_FRAME))
        if layerAttached { driver?.drawNow() }
        afterCall(true)
    }

    /// Attaches the layer at the last layout's size and draws; nothing before the first layout. True when
    /// a layer is attached.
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
            // The scale first: the host converts the size and the insets that follow with it.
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
            // VoiceOver running at launch gets the tree with no question and no notification. A return
            // tells it in `sceneWillEnterForeground`.
            if !hasShown { session.accessibilityAppear(running: AssistiveTechnology.isRunning) }
            hasShown = true
        } else if HostSession.isCheckRun {
            session.failCheck()
        }
    }

    /// Sends the scale and the theme. True when one changed, and the app then wants a frame.
    @discardableResult
    private func sendConfig(_ session: HostSession, _ hostView: HostView, scale: CGFloat) -> Bool {
        let dark = hostView.traitCollection.userInterfaceStyle == .dark
        configuredScale = scale
        return session.config(
            scale: Float(scale), fontScale: 1.0, weightAdjustment: 0, dark: dark)
    }

    /// The density for a window's traits: a window of the Mac idiom is used with a pointer, so its
    /// controls are the small ones; every other idiom is fingers.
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

/// The assistive technologies the system reports as running: VoiceOver and Switch Control.
/// `start` calls back on the main queue after one starts or stops. The others do not say that
/// they run (Voice Control, Full Keyboard Access; for Speak Screen UIKit reports the setting, not
/// the speaking), and UIKit's first question for the elements stands for them.
private final class AssistiveTechnology {
    private var observers: [NSObjectProtocol] = []

    deinit { stop() }

    /// Whether one of them runs now.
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

    /// Stops the callbacks.
    func stop() {
        observers.forEach { NotificationCenter.default.removeObserver($0) }
        observers = []
    }
}
#endif
