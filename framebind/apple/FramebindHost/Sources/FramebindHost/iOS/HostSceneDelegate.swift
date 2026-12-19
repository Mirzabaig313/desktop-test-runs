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
/// `sceneDidEnterBackground` hides the app and `sceneWillEnterForeground` shows it. On
/// `sceneDidDisconnect` it stops the driver and ends the host first and releases the view after.
class HostSceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?

    private var session: HostSession?
    private var driver: FrameDriver?
    private var hostView: HostView?
    private var displaySettings: DisplaySettings?
    private var assistiveTechnology: AssistiveTechnology?
    /// The context of Rust's accessibility hook, which keeps only its address: it goes after the
    /// host ends.
    private var accessibilityHook: AccessibilityHook?
    private var layerAttached = false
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
    }

    func sceneWillResignActive(_ scene: UIScene) {
        hostView?.cancelAllTouches(at: ProcessInfo.processInfo.systemUptime)
        hostView?.releaseHeldKeys()
    }

    func sceneWillEnterForeground(_ scene: UIScene) {
        guard let session, let driver else { return }
        session.setForeground(true)
        // The move to the background dropped the tree. With VoiceOver running it is built again
        // now, so an announcement made before UIKit's first question is spoken. With none running
        // nothing is said: a tree UIKit asked for on its own stays on.
        if layerAttached, AssistiveTechnology.isRunning { session.accessibilityAppear(running: true) }
        driver.scheduleFrame(true)
        syncBack()
    }

    func sceneDidEnterBackground(_ scene: UIScene) {
        guard let session, let driver else { return }
        session.setForeground(false)
        driver.pause()
    }

    func sceneDidDisconnect(_ scene: UIScene) {
        driver?.stop()
        driver = nil
        displaySettings?.stop()
        displaySettings = nil
        assistiveTechnology?.stop()
        assistiveTechnology = nil
        session?.destroy()
        session = nil
        accessibilityHook = nil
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
        return frameOwed
    }

    private func syncBack() {
        guard let session, let hostView else { return }
        hostView.backEnabled = session.canGoBack
    }

    private func layout(widthPixels: UInt32, heightPixels: UInt32, scale: CGFloat) {
        guard let session, let hostView, let driver else { return }
        if layerAttached {
            // The scale first: the host converts the size and the insets that follow with it.
            if scale != configuredScale { sendConfig(session, hostView, scale: scale) }
            if session.resize(widthPixels: widthPixels, heightPixels: heightPixels) { driver.drawNow() }
            return
        }
        guard widthPixels > 0, heightPixels > 0 else { return }
        sendConfig(session, hostView, scale: scale)
        hostView.pageIsDark = session.pageIsDark
        layerAttached = session.attach(layer: hostView.layer, widthPixels: widthPixels, heightPixels: heightPixels)
        if layerAttached {
            hostView.takeKeyboardIfFree()
            if HostSession.isCheckRun { session.startCheckTimer() }
            driver.drawNow()
            // VoiceOver running at launch gets the tree with no question and no notification.
            session.accessibilityAppear(running: AssistiveTechnology.isRunning)
        } else if HostSession.isCheckRun {
            session.failCheck()
        }
    }

    private func sendConfig(_ session: HostSession, _ hostView: HostView, scale: CGFloat) {
        let dark = hostView.traitCollection.userInterfaceStyle == .dark
        session.config(scale: Float(scale), fontScale: 1.0, weightAdjustment: 0, dark: dark)
        configuredScale = scale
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

/// What Rust's accessibility hook reaches: it holds the step to run and has an address to hand
/// over as the hook's context. Rust calls `call` from inside an element's method or a call into
/// the host, so the step runs in the main queue's next turn.
private final class AccessibilityHook {
    private let run: () -> Void

    init(run: @escaping () -> Void) {
        self.run = run
    }

    static let call: framebind_accessibility_hook_fn = { context in
        guard let context else { return }
        let hook = Unmanaged<AccessibilityHook>.fromOpaque(context).takeUnretainedValue()
        DispatchQueue.main.async { hook.run() }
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
