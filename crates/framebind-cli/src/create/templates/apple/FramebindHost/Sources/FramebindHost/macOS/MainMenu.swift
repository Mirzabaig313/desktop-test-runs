#if os(macOS)
import AppKit

/// The menu bar. An app that wants another one sets `NSApplication.mainMenu` in
/// `applicationWillFinishLaunching`, after `HostApp.run` installed this one.
///
/// No item has a target, so the responder chain finds one. The host view answers the Edit items,
/// the sidebar's and Back, and refuses them while another window has the keys.
///
/// AppKit offers a Command key to the menu before the view's `keyDown`, and a matching item stops
/// it there, enabled or not. A Command key that the menu knows never reaches the app as a key.
enum MainMenu {
    @MainActor
    static func install(in application: NSApplication, appName: String) {
        let main = NSMenu()
        add(appMenu(appName), to: main)
        add(fileMenu(), to: main)
        add(editMenu(), to: main)
        add(viewMenu(), to: main)
        let window = windowMenu()
        add(window, to: main)
        // AppKit puts its search field for menu items in the Help menu.
        let help = NSMenu(title: "Help")
        add(help, to: main)
        application.mainMenu = main
        application.windowsMenu = window
        application.helpMenu = help
        // The app has one window. Without this AppKit adds items for tabs.
        NSWindow.allowsAutomaticWindowTabbing = false
    }

    private static func add(_ menu: NSMenu, to main: NSMenu) {
        let item = NSMenuItem(title: menu.title, action: nil, keyEquivalent: "")
        item.submenu = menu
        main.addItem(item)
    }

    /// The system shows the bundle's name in place of this title.
    private static func appMenu(_ name: String) -> NSMenu {
        let menu = NSMenu(title: name)
        menu.addItem(
            withTitle: "About \(name)", action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)),
            keyEquivalent: "")
        menu.addItem(.separator())
        menu.addItem(withTitle: "Hide \(name)", action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
        let others = menu.addItem(
            withTitle: "Hide Others", action: #selector(NSApplication.hideOtherApplications(_:)), keyEquivalent: "h")
        others.keyEquivalentModifierMask = [.option, .command]
        menu.addItem(
            withTitle: "Show All", action: #selector(NSApplication.unhideAllApplications(_:)), keyEquivalent: "")
        menu.addItem(.separator())
        menu.addItem(withTitle: "Quit \(name)", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        return menu
    }

    private static func fileMenu() -> NSMenu {
        let menu = NSMenu(title: "File")
        menu.addItem(withTitle: "Close", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        return menu
    }

    private static func editMenu() -> NSMenu {
        let menu = NSMenu(title: "Edit")
        // Always disabled, without an action: a text field keeps no history.
        menu.addItem(withTitle: "Undo", action: nil, keyEquivalent: "z")
        let redo = menu.addItem(withTitle: "Redo", action: nil, keyEquivalent: "z")
        redo.keyEquivalentModifierMask = [.shift, .command]
        menu.addItem(.separator())
        menu.addItem(withTitle: "Cut", action: #selector(HostView.cut(_:)), keyEquivalent: "x")
        menu.addItem(withTitle: "Copy", action: #selector(HostView.copy(_:)), keyEquivalent: "c")
        menu.addItem(withTitle: "Paste", action: #selector(HostView.paste(_:)), keyEquivalent: "v")
        menu.addItem(withTitle: "Select All", action: #selector(HostView.selectAll(_:)), keyEquivalent: "a")
        return menu
    }

    private static func viewMenu() -> NSMenu {
        let menu = NSMenu(title: "View")
        menu.addItem(withTitle: "Back", action: #selector(HostView.goBack(_:)), keyEquivalent: "[")
        menu.addItem(.separator())
        // One title for both states, since the host does not know whether the sidebar shows.
        let sidebar = menu.addItem(
            withTitle: "Show/Hide Sidebar", action: #selector(HostView.toggleSidebar(_:)), keyEquivalent: "s")
        sidebar.keyEquivalentModifierMask = [.control, .command]
        // AppKit changes the title to "Exit Full Screen".
        let fullScreen = menu.addItem(
            withTitle: "Enter Full Screen", action: #selector(NSWindow.toggleFullScreen(_:)), keyEquivalent: "f")
        fullScreen.keyEquivalentModifierMask = [.control, .command]
        return menu
    }

    private static func windowMenu() -> NSMenu {
        let menu = NSMenu(title: "Window")
        menu.addItem(
            withTitle: "Minimize", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        menu.addItem(withTitle: "Zoom", action: #selector(NSWindow.performZoom(_:)), keyEquivalent: "")
        menu.addItem(.separator())
        menu.addItem(
            withTitle: "Bring All to Front", action: #selector(NSApplication.arrangeInFront(_:)), keyEquivalent: "")
        return menu
    }
}
#endif
