#if os(macOS)
import AppKit

/// The menu bar of a native Mac app: the app menu, File, Edit, View, Window and Help. It is made in code,
/// as the shell has no nib. An app that wants another one sets `NSApplication.mainMenu` after
/// `HostApp.run` made this one (in `applicationWillFinishLaunching`).
///
/// No item has a target, so AppKit finds it along the responder chain: first the key window's, then
/// the main window's. So the Edit items, the sidebar's and Back reach the host view
/// (`MenuActions.swift`) also while another window of the app is key (the About panel), and the view
/// refuses them then. The rest are `NSWindow`'s and `NSApplication`'s own: Close closes the About
/// panel while it is the key window, and else the app's window, which ends the app. Each item asks
/// whoever answers it whether it is enabled, when its menu opens and when its key is pressed.
///
/// **A key that the menu and the app both know** is the menu's: AppKit offers a Command key to the
/// menu before the view's `keyDown`, and an item that matches stops it there, enabled or not. So
/// Command-C reaches a field once, through the item, and a Command-C whose item is disabled reaches
/// nothing. AppKit matches the keys by the layout in use (an AZERTY Command-A is the key that types
/// "a", and a layout that is not Latin gives its Latin letters while Command is held).
///
/// Undo and Redo are always disabled: a text field keeps no history.
enum MainMenu {
    /// Makes the menu bar for the app called `appName` and gives it to `application`.
    @MainActor
    static func install(in application: NSApplication, appName: String) {
        let main = NSMenu()
        add(appMenu(appName), to: main)
        add(fileMenu(), to: main)
        add(editMenu(), to: main)
        add(viewMenu(), to: main)
        let window = windowMenu()
        add(window, to: main)
        // AppKit puts its search of the menus' items in the Help menu.
        let help = NSMenu(title: "Help")
        add(help, to: main)
        application.mainMenu = main
        application.windowsMenu = window
        application.helpMenu = help
        // One window, so no tabs: without this AppKit adds their items to View and Window.
        NSWindow.allowsAutomaticWindowTabbing = false
    }

    private static func add(_ menu: NSMenu, to main: NSMenu) {
        let item = NSMenuItem(title: menu.title, action: nil, keyEquivalent: "")
        item.submenu = menu
        main.addItem(item)
    }

    /// The system shows the bundle's name as this menu's title.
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
        // An item with no action is disabled.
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
        // One title for both: the host does not know whether the app's sidebar shows.
        let sidebar = menu.addItem(
            withTitle: "Show/Hide Sidebar", action: #selector(HostView.toggleSidebar(_:)), keyEquivalent: "s")
        sidebar.keyEquivalentModifierMask = [.control, .command]
        // The window turns the title to "Exit Full Screen" while it is in it.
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
