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
/// Pointer, scroll, keys, text input, the menu bar and accessibility are not handled here.
@MainActor
class HostApp: NSObject, NSApplicationDelegate {
    /// The window's title: the bundle's display name, else its name, else the process's.
    static var windowTitle: String {
        let info = Bundle.main.infoDictionary
        return info?["CFBundleDisplayName"] as? String ?? info?["CFBundleName"] as? String
            ?? ProcessInfo.processInfo.processName
    }

    private var session: HostSession?
    private var driver: FrameDriver?
    private var hostView: HostView?
    private var window: HostWindow?
    private var displaySettings: DisplaySettings?
    private var layerAttached = false
    /// The scale and the dark setting the last `config` call sent, so a later layout sends it
    /// again only when one changed.
    private var configuredScale: CGFloat = 0
    private var configuredDark = false
    /// A change of the backing properties or the screen happened: the next layout sends `config`
    /// whatever it holds.
    private var configOwed = false

    /// Starts the app with `delegate` and runs its event loop. `NSApplication` holds its delegate
    /// weakly, so this call keeps it alive for as long as the loop runs.
    static func run(_ delegate: HostApp) {
        let application = NSApplication.shared
        application.setActivationPolicy(.regular)
        application.delegate = delegate
        withExtendedLifetime(delegate) { application.run() }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        let session = HostSession()
        self.session = session
        let window = HostWindow(title: Self.windowTitle)
        self.window = window
        if session.hasHost {
            let view = makeHostView(session)
            hostView = view
            window.contentView = view
            if !HostSession.isCheckRun {
                window.onShownChange = { [weak self] shown in self?.setShown(shown) }
            }
            window.onScreenChange = { [weak self] in self?.displayChanged() }
        } else {
            window.contentView = Self.errorView()
            if HostSession.isCheckRun { session.failCheck() }
        }
        window.center()
        window.makeKeyAndOrderFront(nil)
        NSApplication.shared.activate()
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    func applicationWillTerminate(_ notification: Notification) {
        driver?.stop()
        driver = nil
        displaySettings?.stop()
        displaySettings = nil
        session?.destroy()
        session = nil
        hostView?.onLayout = nil
        hostView?.onInsets = nil
        hostView?.onBackingChange = nil
        hostView?.onAppearanceChange = nil
        hostView?.pageColor = nil
        hostView = nil
        window?.onShownChange = nil
        window?.onScreenChange = nil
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
            return false
        }
        self.driver = driver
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

    /// What every call into the host ends with: the frame it asked for.
    private func afterCall(_ wanted: Bool) {
        driver?.scheduleFrame(wanted)
    }

    private func setShown(_ shown: Bool) {
        guard let session, let driver else { return }
        session.setForeground(shown)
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
            driver.drawNow()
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
