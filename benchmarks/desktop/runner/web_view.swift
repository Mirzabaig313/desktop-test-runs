// A window with a web view that works, for the test that counts WebKit's helper processes.
import AppKit
import WebKit

final class Delegate: NSObject, NSApplicationDelegate, WKNavigationDelegate {
    let view = WKWebView(frame: NSRect(x: 0, y: 0, width: 400, height: 300))
    var window: NSWindow?

    func applicationDidFinishLaunching(_ notification: Notification) {
        let window = NSWindow(
            contentRect: view.frame, styleMask: [.titled], backing: .buffered, defer: false)
        window.contentView = view
        window.makeKeyAndOrderFront(nil)
        self.window = window
        view.navigationDelegate = self
        view.loadHTMLString("<h1>Web view</h1>", baseURL: nil)
    }

    func webView(_ view: WKWebView, didFinish navigation: WKNavigation!) {
        say("first-frame")
        say("begin")
        // Only the helper process works here.
        let work = "const t = performance.now(); while (performance.now() - t < 1000) {} 0"
        view.evaluateJavaScript(work) { _, _ in
            say("end")
            DispatchQueue.main.asyncAfter(deadline: .now() + 1) { exit(0) }
        }
    }
}

func say(_ mark: String) {
    print(mark)
    fflush(stdout)
}

let delegate = Delegate()
NSApplication.shared.setActivationPolicy(.regular)
NSApplication.shared.delegate = delegate
NSApplication.shared.run()
