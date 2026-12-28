import AppKit

/// The app's delegate. Add your own code here.
final class AppDelegate: HostApp {
    override func applicationDidFinishLaunching(_ notification: Notification) {
        super.applicationDidFinishLaunching(notification)
        // The host opens its window at a size of its own.
        let window = NSApplication.shared.windows.first
        window?.setContentSize(NSSize(width: 1200, height: 800))
        window?.center()
    }
}

/// Starts the app. Without a nib, nothing else would create the delegate.
@main
enum AppMain {
    @MainActor
    static func main() {
        HostApp.run(AppDelegate())
    }
}
