#if os(macOS)
import AppKit
import FramebindHostFFI
import Foundation

/// The application delegate of a Mac app that shows one Framebind host in one window. An app
/// subclasses it (the gallery's `AppDelegate` does) and starts it with `HostApp.run(_:)`, which
/// needs no nib or storyboard.
///
/// At launch it makes the session, the window, the view and the frame driver. It sends the
/// `Compact` density before anything asks for the page colour, so the colour and the first frame
/// are the Mac's. It attaches the layer on the first layout that has an area and draws a frame
/// after the attach and after each resize, live resize and full screen included; the driver draws
/// the rest. It sends `config` (scale and dark) before the attach, again on a change of the
/// window's backing properties or screen (the scale first, then the size it converts), and again
/// when the appearance turns light or dark. Reduce Transparency, Increase Contrast and Low Power
/// Mode are read at launch and again on their notifications (`DisplaySettings.swift`).
///
/// A window that is minimised or wholly covered is hidden from the host (`foreground(false)`) and
/// the driver pauses; shown again, the host draws. The window reports a change on AppKit's
/// notifications, and its state is read once a short time after the first attach, so a window that
/// opens wholly covered is hidden too (`HostWindow.readShownSoon`). A check run (`--check`) reports
/// neither, so a check started behind another window still draws and ends. At terminate it stops
/// the driver and ends the host first and releases the view after. Closing the window ends the app.
///
/// The view is the window's first responder. It hands the primary button's touches, the hover,
/// the wheel and trackpad scrolls and the keys to the host; every call ends with the after-call
/// step (`afterCall`), which schedules the frame it asked for and sets the cursor Rust asks for. A
/// window that stops being key, or is hidden, ends a press, a trackpad scroll, the hover and the keys held. The
/// two-finger swipe may go back while the user's "Swipe between pages" setting is on, read before
/// each trackpad scroll's begin (`followSwipeSetting`). The after-call step carries out the
/// platform requests the call or frame queued (`RequestDrain.swift`): the text input the host view
/// holds while a field has the focus (`TextInputView.swift`), and the copy and paste requests on
/// the pasteboard (`Clipboard.swift`). It ends with `syncSecureInput`, which keeps Secure Event
/// Input on while a secret field has the focus (`SecureInput.swift`); the window's key changes,
/// the app's active changes and the view's first responder changes run it too, and terminate
/// turns it off first. The input sources a secret field restricts are the user's again while the
/// app is not active (`HostView.followInputSources`).
///
/// `run(_:)` makes the menu bar (`MainMenu.swift`); the view answers the items that are the app's
/// (`MenuActions.swift`).
///
/// The app's accessibility elements hang under the view (`connectAccessibility`): the view's three
/// questions go to the session, and the after-call step begins with the flush that runs what the
/// elements queued and posts AppKit's notifications.
@MainActor
class HostApp: NSObject, NSApplicationDelegate {
    /// The app's name, which the window's title and the menu bar show: the bundle's display name,
    /// else its name, else the process's.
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
    /// Whether the window can be seen, as `setShown` last heard.
    private var isShown = true
    /// The context of Rust's accessibility hook, which keeps only its address: it goes after the
    /// host ends.
    private var accessibilityHook: AccessibilityHook?
    private var layerAttached = false
    /// The scale and the dark setting the last `config` call sent, so a later layout sends it
    /// again only when one changed.
    private var configuredScale: CGFloat = 0
    private var configuredDark = false
    /// A change of the backing properties or the screen happened: the next layout sends `config`
    /// whatever it holds.
    private var configOwed = false
    /// Whether the two-finger swipe may go back, as last sent; the host starts with it off.
    private var trackpadBackOn = false
    /// Secure Event Input, on while a secret field has the focus (`syncSecureInput`).
    private let secureInput = SecureInput()
    /// Whether the after-call step runs inside a frame (`afterFrame`), and whether a frame was
    /// asked for meanwhile.
    private var inFrame = false
    private var frameOwed = false

    /// Starts the app with `delegate` and runs its event loop. `NSApplication` holds its delegate
    /// weakly, so this call keeps it alive for as long as the loop runs.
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
        let window = HostWindow(title: Self.appName)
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
        // Not before the order: a window that is not on the screen is neither key nor main.
        syncWindowActive()
        NSApplication.shared.activate()
    }

    /// AppKit asks it as the app's window closes, also while the About panel, which it does not
    /// count, is open.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    func applicationWillTerminate(_ notification: Notification) {
        // Before the host ends: the count is this process's, and nothing turns it off after.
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

    /// The host view with its callbacks, the density and display settings sent, and the driver.
    private func makeHostView(_ session: HostSession) -> HostView {
        let view = HostView(frame: .zero)
        // The density first: the page colour is asked for at once, and a Mac window's page is not
        // the phone's. It is also before the first frame, so the first layout has the density's
        // sizes. A Mac is used with a pointer, so its controls are the small ones.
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
        // A value from another thread at rest: the delivery its wake posted ends with the
        // after-call step, as an input call does, so a wanted frame starts the link.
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

    /// The view's input callbacks: each sends its call and ends with the after-call step.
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

    /// Connects the app's accessibility elements to `view`: its address and the hook to Rust,
    /// AppKit's three questions to the session, and the system's assistive technologies to
    /// `accessibilityAppear`, which the first layout with a layer also calls.
    private func connectAccessibility(_ session: HostSession, _ view: HostView) {
        let hook = AccessibilityHook { [weak self] in self?.afterCall(false, forElement: true) }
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
        view.onAccessibilityFocused = { [weak self] in self?.session?.accessibilityFocused() }
        let technology = AssistiveTechnology()
        technology.start { [weak self] in
            guard let self, self.layerAttached else { return }
            self.session?.accessibilityAppear(running: AssistiveTechnology.isRunning)
        }
        assistiveTechnology = technology
    }

    /// Turns the two-finger Back on or off to follow the user's "Swipe between pages" setting, as
    /// Safari does on this Mac (D-IOS-22). `NSEvent.isSwipeTrackingFromScrollEventsEnabled` has
    /// no change notification, so it is read before each trackpad scroll's begin, the call that
    /// may start a Back swipe, and sent only when it changed; the host starts with it off.
    private func followSwipeSetting(_ session: HostSession) {
        let on = NSEvent.isSwipeTrackingFromScrollEventsEnabled
        guard on != trackpadBackOn else { return }
        trackpadBackOn = on
        session.setTrackpadBack(on)
    }

    /// What every call into the host ends with: the accessibility flush, then the platform requests
    /// the call or the flush queued, carried out (`RequestDrain.swift`: a field an accessibility
    /// action focused gets the keyboard in this turn), then the frame one of them asked for,
    /// Secure Event Input, which follows the focus the call may have moved, and the cursor Rust
    /// asks for, since a tap or a hover may have changed it. While the window is hidden the flush
    /// waits, but for the one an element's action asks for (`forElement`).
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

    /// The after-call step of a frame. True when the drain asked for another frame: the frame ends
    /// with its own scheduling, so a frame asked for meanwhile is handed back to it.
    private func afterFrame() -> Bool {
        inFrame = true
        frameOwed = false
        defer { inFrame = false }
        afterCall(false)
        return frameOwed
    }

    /// Turns Secure Event Input on exactly while a field that holds a secret, masked or revealed,
    /// has the focus with the text input held by the host view, the host view is the first
    /// responder of the key window and the app is active; off on every other path (D-SEC-22). It
    /// runs after every call, frame and wake delivery and on each change of those facts: the
    /// window's key state, the app's active state, the view's first responder state. Whether the
    /// window can be seen is not one of them: keys still reach a key window that another app's
    /// floating window covers, or whose display sleeps, and a minimised window is no longer key.
    private func syncSecureInput() {
        guard let session, let hostView, let window else {
            secureInput.turnOff()
            return
        }
        let secret = session.editorInfo()?.has(Int32(FRAMEBIND_EDITOR_SECURE)) ?? false
        let focused = hostView.textInputHeld && window.isKeyWindow && window.firstResponder === hostView
        secureInput.set(secret && focused && NSApplication.shared.isActive)
    }

    /// The host view became or stopped being the first responder. A resign turns Secure Event
    /// Input off at once: while it runs the window still names the view as its first responder.
    private func firstResponderChanged(_ isFirstResponder: Bool) {
        if isFirstResponder {
            syncSecureInput()
        } else {
            secureInput.turnOff()
        }
    }

    /// While the app is still active, so the user's input source can be selected again.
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

    /// The window stopped being key: a press, a scroll, the hover and the keys end, and Secure
    /// Event Input goes off.
    private func windowResignedKey() {
        hostView?.endPointerAndKeys()
        syncSecureInput()
        syncWindowActive()
    }

    /// Tells the app whether its window looks active (`HostWindow.looksActive`), which its glass
    /// follows, and whether it is the key window, which its controls and its caret follow, after the
    /// window was ordered front and on each change of its key or main state. A repeat draws nothing.
    private func syncWindowActive() {
        guard let session, let window else { return }
        let activeChanged = session.setWindowActive(window.looksActive)
        afterCall(session.setWindowFocused(window.isKeyWindow) || activeChanged)
    }

    /// The window can be seen, or cannot. The after-call step follows at once: the app hears of the
    /// change inside the call and may move the focus there (it blurs a secret, or asks for an
    /// unlock password), while a covered window can still be key and take the next key. Hidden, the
    /// driver pauses last, so a frame the step asked for waits for the show.
    ///
    /// From the hide on, the step has no accessibility flush: the hide dropped the tree, and what
    /// changed on the way there is not told of a window nobody sees. A program that asks a hidden
    /// window for its elements and presses one is still served (`forElement`). Shown again while VoiceOver or Switch
    /// Control runs, the tree is built again, so an announcement made before AppKit's first
    /// question is spoken; with none running nothing is said, and a tree AppKit asked for on its
    /// own stays on.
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

    /// The window moved to another screen: `config` again, then the layout at its scale.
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
            // The scale first: the host converts the size and the insets that follow with it.
            if configOwed || scale != configuredScale || hostView.appearanceIsDark != configuredDark {
                afterCall(sendConfig(session, hostView, scale: scale))
            }
            if session.resize(widthPixels: widthPixels, heightPixels: heightPixels) { driver.drawNow() }
            return
        }
        guard widthPixels > 0, heightPixels > 0 else { return }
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
            // VoiceOver running at launch gets the tree with no question and no notification.
            session.accessibilityAppear(running: AssistiveTechnology.isRunning)
        } else if HostSession.isCheckRun {
            session.failCheck()
        }
    }

    /// Sends the scale and the dark setting. True when the host changed, and then wants a frame.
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
