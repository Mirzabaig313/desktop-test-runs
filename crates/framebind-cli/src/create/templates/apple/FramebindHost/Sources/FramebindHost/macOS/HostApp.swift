#if os(macOS)
import AppKit
import FramebindHostFFI
import Foundation

/// The application delegate of a Mac app with one Framebind host in one window. Subclass it and
/// start the app with `HostApp.run(_:)`. No nib or storyboard is needed. A subclass that overrides
/// a delegate method of this class has to call `super`.
///
/// Every call into the host ends with `afterCall`, which carries out what the app asked for and
/// schedules the next frame. A window that is minimised or fully covered counts as hidden, and the
/// app then draws nothing. Closing the window ends the app.
@MainActor
class HostApp: NSObject, NSApplicationDelegate {
    /// The name in the window's title and the menu bar.
    static var appName: String {
        let info = Bundle.main.infoDictionary
        return info?["CFBundleDisplayName"] as? String ?? info?["CFBundleName"] as? String
            ?? ProcessInfo.processInfo.processName
    }

    private var session: HostSession?
    private var driver: FrameDriver?
    private var hostView: HostView?
    private var window: HostWindow?
    private var displaySettings: DisplaySettings?
    private var assistiveTechnology: AssistiveTechnology?
    private var isShown = true
    /// Rust keeps only its address, so it is released after the host has ended.
    private var accessibilityHook: AccessibilityHook?
    private var layerAttached = false
    /// The layer is attached only then: a subclass may size the window as the app launches, and a
    /// frame drawn before would leave a drawable of a size that no later frame uses.
    private var launchEnded = false
    /// What the last `config` call sent.
    private var configuredScale: CGFloat = 0
    private var configuredDark = false
    /// The screen or the backing scale changed: the next layout sends `config`.
    private var configOwed = false
    /// Whether the two-finger swipe may go back, as last sent.
    private var trackpadBackOn = false
    private let secureInput = SecureInput()
    /// A frame asked for inside `onFrame` is handed back to the driver, which schedules after it.
    private var inFrame = false
    private var frameOwed = false

    /// Runs the app until it ends. `NSApplication` holds its delegate weakly, so this call keeps
    /// it.
    static func run(_ delegate: HostApp) {
        let application = NSApplication.shared
        application.setActivationPolicy(.regular)
        application.delegate = delegate
        MainMenu.install(in: application, appName: appName)
        withExtendedLifetime(delegate) { application.run() }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        let session = HostSession()
        self.session = session
        let window = HostWindow(
            title: Self.appName,
            start: session.windowSize(smallest: false),
            smallest: session.windowSize(smallest: true))
        self.window = window
        if session.hasHost {
            let view = makeHostView(session)
            hostView = view
            window.contentView = view
            window.makeFirstResponder(view)
            if !HostSession.isCheckRun {
                window.onShownChange = { [weak self] shown in self?.setShown(shown) }
            }
            window.onScreenChange = { [weak self] in self?.displayChanged() }
            window.onResignKey = { [weak self] in self?.windowResignedKey() }
            window.onBecomeKey = { [weak self] in self?.windowBecameKey() }
            window.onMainChange = { [weak self] in self?.syncWindowActive() }
        } else {
            window.contentView = Self.errorView()
            if HostSession.isCheckRun { session.failCheck() }
        }
        window.center()
        window.makeKeyAndOrderFront(nil)
        // A window that is not on the screen is neither key nor main.
        syncWindowActive()
        NSApplication.shared.activate()
        DispatchQueue.main.async { [weak self] in
            self?.launchEnded = true
            self?.hostView?.reportLayout()
        }
    }

    /// The About panel does not count as a window here.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    func applicationWillTerminate(_ notification: Notification) {
        // Before the host ends, since nothing turns it off afterwards.
        secureInput.turnOff()
        hostView?.suspendInputSources()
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
        hostView?.onAccessibilityFocused = nil
        hostView?.onLayout = nil
        hostView?.onInsets = nil
        hostView?.onBackingChange = nil
        hostView?.onAppearanceChange = nil
        hostView?.pageColor = nil
        hostView?.onTouch = nil
        hostView?.onCancelTouches = nil
        hostView?.onSecondaryClick = nil
        hostView?.onHover = nil
        hostView?.onHoverEnd = nil
        hostView?.cursorCode = nil
        hostView?.onScroll = nil
        hostView?.onKey = nil
        hostView?.afterCall = nil
        hostView?.onTextInputHeld = nil
        hostView?.onFirstResponderChange = nil
        hostView?.session = nil
        hostView = nil
        window?.onShownChange = nil
        window?.onScreenChange = nil
        window?.onResignKey = nil
        window?.onBecomeKey = nil
        window?.onMainChange = nil
        window?.contentView = nil
        window = nil
    }

    private func makeHostView(_ session: HostSession) -> HostView {
        let view = HostView(frame: .zero)
        // The density first: the page colour and the first layout depend on it.
        session.setDensity(code: Int32(FRAMEBIND_DENSITY_COMPACT))
        view.pageColor = { [weak self] dark in self?.session?.pageColor(dark: dark) ?? 0 }
        view.pageIsDark = view.appearanceIsDark
        let settings = DisplaySettings()
        session.setDisplay(flags: DisplaySettings.flags)
        settings.start { [weak self] in
            guard let self, let session = self.session else { return }
            self.afterCall(session.setDisplay(flags: DisplaySettings.flags))
        }
        displaySettings = settings
        let driver = FrameDriver(session: session, view: view)
        driver.onFrame = { [weak self, weak view] in
            guard let session = self?.session else { return false }
            view?.pageIsDark = session.pageIsDark
            return self?.afterFrame() ?? false
        }
        self.driver = driver
        session.onWake = { [weak self] wanted in self?.afterCall(wanted) }
        connectInput(view)
        connectAccessibility(session, view)
        view.onInsets = { [weak self] left, top, right, bottom in
            guard let session = self?.session else { return }
            self?.afterCall(
                session.insets(leftPixels: left, topPixels: top, rightPixels: right, bottomPixels: bottom))
        }
        view.onBackingChange = { [weak self] in self?.configOwed = true }
        view.onAppearanceChange = { [weak self] in self?.appearanceChanged() }
        view.onLayout = { [weak self] width, height, scale in
            self?.layout(widthPixels: width, heightPixels: height, scale: scale)
        }
        return view
    }

    /// Each callback sends its call to the host and ends with the after-call step.
    private func connectInput(_ view: HostView) {
        view.onTouch = { [weak self] sample in
            guard let session = self?.session else { return }
            self?.afterCall(session.touch(sample))
        }
        view.onCancelTouches = { [weak self] time in
            guard let session = self?.session else { return }
            self?.afterCall(session.cancelTouches(timeNanoseconds: time))
        }
        view.onSecondaryClick = { [weak self] x, y, time in
            guard let session = self?.session else { return }
            self?.afterCall(session.secondaryClick(xPixels: x, yPixels: y, timeNanoseconds: time))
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
            guard let self, let session = self.session else { return }
            if sample.phase == ScrollInputPhase.begin { self.followSwipeSetting(session) }
            self.afterCall(session.scroll(sample))
        }
        view.onKey = { [weak self] sample in
            guard let session = self?.session else { return false }
            let answer = session.key(sample)
            self?.afterCall(answer.frame)
            return answer.handled
        }
        view.session = session
        view.afterCall = { [weak self] wanted in self?.afterCall(wanted) }
        view.onTextInputHeld = { [weak self] held in self?.session?.textView(held: held) }
        view.onFirstResponderChange = { [weak self] isFirst in self?.firstResponderChanged(isFirst) }
    }

    /// Connects the app's accessibility elements to `view`, and the state of VoiceOver and Switch
    /// Control to the host.
    private func connectAccessibility(_ session: HostSession, _ view: HostView) {
        let hook = AccessibilityHook { [weak self] in self?.afterCall(false, forElement: true) }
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
        view.onAccessibilityFocused = { [weak self] in self?.session?.accessibilityFocused() }
        let technology = AssistiveTechnology()
        technology.start { [weak self] in
            guard let self, self.layerAttached else { return }
            self.session?.accessibilityAppear(running: AssistiveTechnology.isRunning)
        }
        assistiveTechnology = technology
    }

    /// Follows the user's "Swipe between pages" setting, as Safari does. The setting has no change
    /// notification, so it is read when a scroll begins.
    private func followSwipeSetting(_ session: HostSession) {
        let on = NSEvent.isSwipeTrackingFromScrollEventsEnabled
        guard on != trackpadBackOn else { return }
        trackpadBackOn = on
        session.setTrackpadBack(on)
    }

    /// Runs after every call into the host. The order matters: an accessibility action can focus a
    /// field, whose request then moves the keyboard, and Secure Event Input follows the focus.
    ///
    /// While the window is hidden only an element's own action (`forElement`) runs the flush.
    private func afterCall(_ wanted: Bool, forElement: Bool = false) {
        let flushed = isShown || forElement ? session?.flushAccessibility() ?? false : false
        var drained = false
        if let session, let hostView { drained = hostView.drainRequests(session) }
        if inFrame {
            frameOwed = frameOwed || wanted || flushed || drained
        } else {
            driver?.scheduleFrame(wanted || flushed || drained)
        }
        syncSecureInput()
        hostView?.syncCursor()
    }

    /// The after-call step of a frame. True when another frame is wanted.
    private func afterFrame() -> Bool {
        inFrame = true
        frameOwed = false
        defer { inFrame = false }
        afterCall(false)
        return frameOwed
    }

    /// Secure Event Input is on exactly while a secret field has the keyboard, the window is key
    /// and the app is active. A covered window can still be key and get keys, so whether it can be
    /// seen does not matter.
    private func syncSecureInput() {
        guard let session, let hostView, let window else {
            secureInput.turnOff()
            return
        }
        let secret = session.editorInfo()?.has(Int32(FRAMEBIND_EDITOR_SECURE)) ?? false
        let focused = hostView.textInputHeld && window.isKeyWindow && window.firstResponder === hostView
        secureInput.set(secret && focused && NSApplication.shared.isActive)
    }

    /// A resign turns Secure Event Input off at once, since the window still names the view as its
    /// first responder at that moment.
    private func firstResponderChanged(_ isFirstResponder: Bool) {
        if isFirstResponder {
            syncSecureInput()
        } else {
            secureInput.turnOff()
        }
    }

    /// The user's input source can be selected again only while the app is still active.
    func applicationWillResignActive(_ notification: Notification) {
        hostView?.suspendInputSources()
    }

    func applicationDidResignActive(_ notification: Notification) {
        syncSecureInput()
    }

    func applicationDidBecomeActive(_ notification: Notification) {
        hostView?.resumeInputSources()
        syncSecureInput()
    }

    private func windowBecameKey() {
        hostView?.followInputSources()
        syncSecureInput()
        syncWindowActive()
    }

    /// No up or end comes for a press, a scroll or a key that is down.
    private func windowResignedKey() {
        hostView?.endPointerAndKeys()
        syncSecureInput()
        syncWindowActive()
    }

    /// Tells the app whether its window looks active and whether it has the keyboard.
    private func syncWindowActive() {
        guard let session, let window else { return }
        let activeChanged = session.setWindowActive(window.looksActive)
        afterCall(session.setWindowFocused(window.isKeyWindow) || activeChanged)
    }

    /// The window can be seen, or cannot. The after-call step runs at once, since the app may move
    /// the focus away from a secret, and a covered window can still get the next key. The driver
    /// pauses last.
    ///
    /// Hiding drops the accessibility tree. With VoiceOver or Switch Control running it is built
    /// again on the return, so that they hear of announcements at once.
    private func setShown(_ shown: Bool) {
        guard let session, let driver else { return }
        if !shown { hostView?.endPointerAndKeys() }
        isShown = shown
        session.setForeground(shown)
        if shown, layerAttached, AssistiveTechnology.isRunning { session.accessibilityAppear(running: true) }
        afterCall(false)
        if shown {
            driver.scheduleFrame(true)
        } else {
            driver.pause()
        }
    }

    /// The window moved to another screen.
    private func displayChanged() {
        configOwed = true
        hostView?.reportLayout()
    }

    private func appearanceChanged() {
        guard layerAttached, let session, let hostView else { return }
        afterCall(sendConfig(session, hostView, scale: hostView.backingScale))
    }

    private func layout(widthPixels: UInt32, heightPixels: UInt32, scale: CGFloat) {
        guard let session, let hostView, let driver else { return }
        if layerAttached {
            // The scale first: the host converts the size and the insets with it.
            if configOwed || scale != configuredScale || hostView.appearanceIsDark != configuredDark {
                afterCall(sendConfig(session, hostView, scale: scale))
            }
            if session.resize(widthPixels: widthPixels, heightPixels: heightPixels) { driver.drawNow() }
            return
        }
        guard launchEnded, widthPixels > 0, heightPixels > 0 else { return }
        sendConfig(session, hostView, scale: scale)
        hostView.pageIsDark = session.pageIsDark
        layerAttached = session.attach(
            layer: hostView.metalLayer, widthPixels: widthPixels, heightPixels: heightPixels)
        if layerAttached {
            if HostSession.isCheckRun { session.startCheckTimer() } else { window?.readShownSoon() }
            #if FRAMEBIND_LAB
                session.startLabTimer()
            #endif
            driver.drawNow()
            // VoiceOver that runs at launch sends no notification.
            session.accessibilityAppear(running: AssistiveTechnology.isRunning)
        } else if HostSession.isCheckRun {
            session.failCheck()
        }
    }

    /// The font scale and weight are fixed, as macOS has no text size or bold text for every app.
    @discardableResult
    private func sendConfig(_ session: HostSession, _ hostView: HostView, scale: CGFloat) -> Bool {
        let dark = hostView.appearanceIsDark
        configOwed = false
        configuredScale = scale
        configuredDark = dark
        return session.config(scale: Float(scale), fontScale: 1.0, weightAdjustment: 0, dark: dark)
    }

    private static func errorView() -> NSView {
        let label = NSTextField(labelWithString: "The host did not start.")
        label.alignment = .center
        return label
    }
}
#endif
