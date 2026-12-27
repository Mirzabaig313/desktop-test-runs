# Desktop capabilities: a checklist against seven desktop frameworks

Date: 2026-11-15. Every reference was checked against its own documentation or source on this date (section 7). This page lists what desktop applications expect from a UI framework and which of seven reference frameworks provides each capability. It does not say what this framework has or plans for desktop.

## 1. Purpose and how to read it

**What this is.** A checklist of desktop capabilities, one row each, grouped by area, with a cell per reference framework saying who provides the capability. It is the input for the desktop parity map that the roadmap schedules before the first desktop work (R-DESK-5). The maintainer decided on 2026-11-15 ([D-SCOPE-13](decisions.md#d-scope-13)) that Flutter is the parity reference for phones only, that desktop parity is measured against desktop frameworks, and that the aim on desktop is a batteries-included widget kit.

**What this is not.** It is not this framework's desktop status or plan: the Mac host is built, and the Linux and Windows hosts are built but for accessibility ([`status.md`](status.md#platforms)). The last column, "In the framework on 2026-11-15", only points at a platform-neutral piece that existed on that day, when Android was the one platform (see the note at the head of section 3).

**Cell values**, used strictly:

| Value | Meaning |
| --- | --- |
| **B** | Built in: part of the framework or its first-party libraries. A first-party library that is sold separately is not B (Avalonia Pro components are P). |
| **P** | Available through a widely used package, community toolkit or third-party tool. The row's note names it where it matters. |
| **OS** | Left to the operating system: the app calls the platform API itself (for example a Win32 or WinRT call from WinUI 3). |
| **OS (web)** | Electron only: the web platform in Chromium provides it (HTML, CSS, DOM APIs), not Electron's own API. Electron's own main-process API (`Menu`, `Tray`, `dialog` and others) counts as B. |
| **N** | Not provided. For WPF and WinUI 3 a macOS-only or Linux-only row is N, since both run on Windows only. |
| **?** | Not confirmed from the documentation or source read for this page. No cell says B without a page, class or control name behind it. |

**Version scope.** GPUI cells come from the `gpui` crate and its platform crates on the `main` branch of the Zed repository on 2026-11-15; the latest release on crates.io is 0.2.2 (2026-10-16), and some items may be newer than that release. Flutter cells count what works on its desktop targets: a Flutter widget that exists only for Android or iOS is not B here. Avalonia cells count the open-source framework; Avalonia Pro components are P.

**The seven are different in kind.** Compare cells with this in mind:

- **Qt** (Qt Widgets and Qt Quick) is a C++ toolkit with native-style widgets on each desktop OS and a large set of add-on modules (printing, multimedia, web engine, serial ports, Bluetooth and more).
- **GPUI** is a Rust GPU framework built for one product, the Zed editor. Its `gpui` crate gives primitives (elements, layout, text, input, windows, platform services); most controls live in Zed's own crates (`ui`, `editor`, `workspace`) or in the community gpui-kit, not in `gpui`.
- **Flutter** is a cross-platform toolkit that draws its own widgets (Material and Cupertino). Desktop is one of six targets; much desktop integration is in packages.
- **Electron** is a browser runtime: Chromium plus Node.js. Most widgets are HTML and CSS; Electron's own API covers windows, menus, tray, dialogs and OS services.
- **WPF** and **WinUI 3** are Windows-only .NET (and, for WinUI 3, C++) toolkits with XAML. WPF is the older one; WinUI 3 ships in the Windows App SDK.
- **Avalonia UI** is a cross-platform .NET toolkit with XAML that draws its own controls (through Skia).

A count of B cells therefore measures what each framework ships itself, not what an app built on it can reach: Electron reaches most widgets through the web platform, GPUI through Zed's crates or gpui-kit, Flutter through packages.

## 2. The references at a glance

Sizes and memory: no reference's official documentation fetched for this page states a figure for a minimal app, so that column says "not stated" throughout. Figures from blogs are not used.

| Framework | Version and date checked | Language | How it draws | Desktop platforms | Licence | Widget set delivered as | Minimal app size and memory | Known for |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Qt | 6.12.0 (doc.qt.io, checked 2026-11-15) | C++; QML for Qt Quick | Qt Quick: own scene graph through RHI (Direct3D 11 default on Windows, Metal on macOS, OpenGL elsewhere; Vulkan and Direct3D 12 available). Qt Widgets: drawn by Qt with native-style `QStyle`s | Windows, macOS, Linux (also mobile and embedded) | LGPLv3, GPLv3 (some modules GPLv3 only) or commercial | Built in (Qt Widgets, Qt Quick Controls) plus add-on modules | not stated | The widest built-in feature set; native-style widgets; model/view |
| GPUI | crate 0.2.2 (2026-10-16); repository `main` checked 2026-11-15 | Rust | Own GPU renderer: Metal on macOS, Direct3D 11 with DirectComposition on Windows, `wgpu` (Vulkan, GLES) on Linux | macOS, Windows, Linux (Wayland, X11); `gpui_ios` and `gpui_web` crates exist in the repository | Apache-2.0 | Primitives only (`div`, `uniform_list`, `list`, `img`, `svg`, `canvas`); controls in Zed's crates or the community gpui-kit | not stated | The Zed editor; hybrid immediate and retained mode |
| Flutter | 3.50.0 (checked 2026-11-15) | Dart | Own renderer (Impeller; the default on desktop since 3.47, per `flutter-parity.md`) | Windows 10 and 11; macOS 12 to 27; Debian 10 to 13, Ubuntu 20.04 to 24.04 (x64, Arm64) | BSD-3-Clause | Built in (widgets, Material, Cupertino) plus packages on pub.dev | not stated | One codebase for phones, web and desktop |
| Electron | 45.3.3 (2026-11-15), Chromium 156, Node.js 24.22.3 | JavaScript or TypeScript; HTML and CSS | Chromium web engine | Windows, macOS, Linux | MIT | The web platform (HTML, CSS) plus Electron's native API; web component libraries | not stated | Desktop apps from web code |
| WPF | .NET 11.0.0 (2026-11-10); .NET 10 LTS 10.0.15 | C#, Visual Basic; XAML | Own vector renderer on DirectX | Windows only | MIT (`dotnet/wpf`) | Built in | not stated | Data binding, templates, documents on Windows |
| Avalonia UI | 12.1.6 (GitHub release, "09 Nov"); docs checked 2026-11-15 | C#, F#; XAML | Own renderer through Skia (OpenGL, Vulkan, Metal backends in the source tree) | Windows 10 22H2 and later, macOS 14 and later, Linux (also iOS, Android, WebAssembly) | MIT; Avalonia Pro components paid | Built in plus Avalonia Pro (paid) | not stated | WPF-style XAML across platforms |
| WinUI 3 | Windows App SDK 2.6.5 (2026-11-02) | C#, C++; XAML | Not stated on the pages fetched | Windows only (backward compatible to Windows 10 1809) | not confirmed on the pages fetched | Built in plus the Windows Community Toolkit | not stated | The current Fluent controls for Windows apps |

## 3. The checklist

348 capabilities in 18 areas. Columns: capability; what it means; the seven references (Qt, GPUI, Flutter, Electron, WPF, Avalonia, WinUI 3); **In the framework on 2026-11-15**; a note with class or control names.

**About the "In the framework on 2026-11-15" column.** It is a pointer, not a desktop status: it says whether a platform-neutral piece existed in the framework on that day (yes, partial, no) that a desktop host would reuse, taken from [`flutter-parity.md`](flutter-parity.md), [`architecture.md`](architecture.md), `reference/*.md` and the names in `public-api/*.txt`. "Planned" items are named where a plan exists (R… roadmap items, P3 the second widget group, BL the backlog).

### 3.1 Windows and application shell

Window and application-level services. WPF and WinUI 3 run on Windows only, so a macOS-only row is N for them.

| Capability | What it means | Qt | GPUI | Flutter | Electron | WPF | Avalonia | WinUI 3 | In the framework on 2026-11-15 | Note |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Top-level window | An app window with a title, a frame and content | B | B | B | B | B | B | B | partial: the Android host draws into one activity window | Qt `QMainWindow`, `QWindow`, QML `ApplicationWindow`; GPUI `open_window`, `WindowOptions`; Electron `BrowserWindow`, `BaseWindow`; WPF and Avalonia `Window`; WinUI `Window`, `AppWindow` |
| Multiple windows | Several top-level windows in one process | B | B | P | B | B | B | B | partial: a second `App` inside the first works; no host has several windows | GPUI example `move_entity_between_windows.rs`. Flutter 3.50 stable has no public multi-window API (`RegularWindowController` is on the main channel behind a flag); package `desktop_multi_window` runs one engine per window |
| Owned windows | A window tied to an owner: stays above it, minimises with it | B | ? | ? | B | B | B | B | no | Qt parent widget with `Qt::Window` or `Qt::Tool`; Electron `parent` option; WPF `Window.Owner`; Avalonia `Show(owner)`; WinUI sets the owner through Win32 interop (documented on the windowing page) |
| Modal windows | A separate window that blocks its owner until closed | B | ? | N | B | B | B | B | partial: an in-window modal `dialog` with a focus trap | Qt `QDialog::exec`, `setWindowModality`; Electron `modal: true`; WPF and Avalonia `ShowDialog`; WinUI `OverlappedPresenter.IsModal`. Flutter dialogs are overlays inside the one window |
| Minimise, maximise, restore | Window state set from code and read back | B | B | P | B | B | B | B | no | GPUI `minimize`, `zoom`, `is_maximized`; Flutter package `window_manager`; WPF and Avalonia `WindowState`; WinUI `OverlappedPresenter.Maximize`, `Minimize`, `Restore` |
| Full screen | Window covers the screen without frame | B | B | P | B | N | B | B | no | Qt `showFullScreen`; GPUI `toggle_fullscreen`; Electron `setFullScreen`, `setKiosk`; WPF `WindowState` has Normal, Minimized and Maximized only; Avalonia `WindowState.FullScreen`; WinUI `FullScreenPresenter` |
| Window size and position persistence | Geometry saved and restored across launches | B | B | P | B | N | N | N | no | Qt `saveGeometry`, `restoreGeometry`, `QMainWindow::saveState`; GPUI `native_window_state`, `restore_native_window_state`; Electron `windowStatePersistence` option; Flutter `window_manager` reads and sets bounds, storage is the app's |
| Custom title bar | App content drawn in the title-bar area, system buttons kept | B | B | P | B | B | B | B | no | Qt frameless hint plus `startSystemMove`, `startSystemResize`; GPUI `TitlebarOptions`, `WindowDecorations`, `start_window_move`, `show_window_menu`; Electron `titleBarStyle`, `setTitleBarOverlay`; WPF `WindowChrome`; Avalonia `ExtendClientAreaToDecorationsHint`; WinUI `ExtendsContentIntoTitleBar`, `AppWindowTitleBar`, `TitleBar` |
| Frameless windows | A window with no system frame | B | B | P | B | B | B | B | no | Electron `frame: false`; WPF `WindowStyle.None`; Avalonia `SystemDecorations.None`; WinUI `OverlappedPresenter.SetBorderAndTitleBar` |
| Transparent windows | Per-pixel transparent window background | B | B | P | B | B | B | ? | no | Qt `WA_TranslucentBackground`; GPUI `WindowBackgroundAppearance::Transparent`; WPF `AllowsTransparency`; Avalonia `TransparencyLevelHint` |
| Backdrop materials | Mica, Acrylic, macOS vibrancy behind the window | ? | B | P | B | ? | B | B | no | GPUI `WindowBackgroundAppearance::Blurred`, `MicaBackdrop`, `MicaAltBackdrop`; Flutter package `flutter_acrylic`; Electron `setVibrancy` (macOS), `setBackgroundMaterial` (Windows 11 22H2+); Avalonia `WindowTransparencyLevel` Mica and AcrylicBlur; WinUI `MicaBackdrop`, `DesktopAcrylicBackdrop` |
| Per-monitor DPI | Content scaled to each monitor's scale factor | B | B | B | B | B | B | B | partial: `Env::scale` from the host; one display | WPF device-independent pixel is 1/96 inch (WPF overview) |
| Mixed-DPI moves | Relayout when the window moves to a monitor with another scale | B | ? | ? | B | B | B | B | partial: scale is a signal; no host sends a change on a move | WPF `DpiChanged`; Avalonia `ScalingChanged`; WinUI `XamlRoot.RasterizationScale` |
| Monitor list and placement | Enumerate displays, place a window on one | B | B | ? | B | P | B | B | no | Qt `QScreen`; GPUI `displays`, `PlatformDisplay`, example `window_positioning.rs`; Electron `screen`; WPF uses WinForms `Screen` through interop; Avalonia `Screens`; WinUI `DisplayArea` |
| Always on top | Window stays above other windows | B | ? | P | B | B | B | B | no | Qt `WindowStaysOnTopHint`; Electron `setAlwaysOnTop` (not on Wayland); WPF and Avalonia `Topmost`; WinUI `IsAlwaysOnTop`, `CompactOverlayPresenter` |
| Taskbar or dock badge | A count or overlay on the app icon | B | ? | P | B | B | ? | ? | no | Qt `QGuiApplication::setBadgeNumber`; Electron `setBadgeCount`, `setOverlayIcon`; WPF `TaskbarItemInfo.Overlay` |
| Taskbar progress | Progress shown on the taskbar or dock icon | N | ? | P | B | B | ? | OS | no | Qt 5's `QWinTaskbarProgress` (QtWinExtras) is not in Qt 6; Electron `setProgressBar`; WPF `TaskbarItemInfo.ProgressValue`; WinUI through `ITaskbarList3` interop |
| Jump lists (Windows) | Tasks and recent items on the taskbar icon's menu | N | B | P | B | B | ? | OS | no | GPUI `update_jump_list`; Electron `setJumpList`, `setUserTasks`; WPF `JumpList`; WinUI through the WinRT `JumpList` API |
| Dock menu (macOS) | Items on the dock icon's menu | B | B | ? | B | N | B | N | no | Qt `QMenu::setAsDockMenu`; GPUI `set_dock_menu`; Electron `app.dock.setMenu`; Avalonia `NativeDock` |
| System tray or menu-bar extra | An icon with a menu in the tray or menu bar | B | N | P | B | P | B | OS | no | Qt `QSystemTrayIcon`; not in GPUI's platform trait on 2026-11-15; Flutter `tray_manager`; Electron `Tray`; WPF through WinForms `NotifyIcon` or community packages; Avalonia `TrayIcon`; WinUI through `Shell_NotifyIcon` |
| System notifications | OS notification centre entries | B | B | P | B | P | ? | B | no (R5 plans local notifications on Android) | Qt `QSystemTrayIcon::showMessage` only; GPUI `show_system_notification`, example `system_notifications.rs`; Flutter `flutter_local_notifications`; Electron `Notification`; WinUI `AppNotificationManager` |
| Single instance | A second launch hands its arguments to the running instance | P | ? | P | B | N | ? | B | no | Qt has no class in Qt 6 (community `SingleApplication`); Electron `requestSingleInstanceLock`, `second-instance`; WinUI `AppInstance.FindOrRegisterForKey` |
| Open documents from the file manager | File-open requests delivered to the app | B | B | ? | B | OS | B | B | no | Qt `QFileOpenEvent`; GPUI `on_open_urls`; Electron `open-file` (macOS), arguments on Windows; WPF command-line arguments; Avalonia `UrlOpenedEventArgs`; WinUI rich activation |
| Custom URL schemes | Register and receive app links | ? | B | P | B | OS | B | B | no | GPUI `register_url_scheme`; Electron `setAsDefaultProtocolClient`, `open-url`; Flutter `protocol_handler`; WinUI rich activation (protocol) |
| Open and save dialogs | Native file pickers | B | B | P | B | B | B | B | no (Not planned in the phone map) | Folder pickers too. Qt `QFileDialog`, QML `FileDialog`, `getExistingDirectory`; GPUI `prompt_for_paths`, `prompt_for_new_path`; Flutter `file_selector` (first-party package); Electron `dialog.showOpenDialog`; WPF `OpenFileDialog`, `SaveFileDialog`, `OpenFolderDialog`; Avalonia `StorageProvider`; WinUI `FileOpenPicker`, `FolderPicker` |
| Colour dialog | System or framework colour chooser dialog | B | N | P | OS (web) | N | N | N | no | Qt `QColorDialog`, QML `ColorDialog`; Electron uses `<input type=color>`; picker controls are in the widget kit rows |
| Font dialog | Font chooser dialog | B | N | N | N | N | N | N | no | Qt `QFontDialog`, QML `FontDialog` |
| Message boxes | A standard alert with buttons | B | B | B | B | B | P | B | partial: `dialog` (in-window) | Qt `QMessageBox`, `MessageDialog`; GPUI `prompt`, `PromptLevel`; Flutter `AlertDialog` (in-window); Electron `dialog.showMessageBox`; WPF `MessageBox`; Avalonia community `MessageBox.Avalonia`; WinUI `ContentDialog` |
| Splash screen | A window shown while the app starts | B | N | ? | N | B | ? | N | no | Qt `QSplashScreen`; WPF `SplashScreen` |
| Application lifecycle events | Activate, deactivate, reopen, quit | B | B | B | B | B | B | B | partial: `Env::foreground` | GPUI `on_quit`, `on_app_lifecycle`, `on_reopen`; Flutter `AppLifecycleListener`; WPF `Application.Activated`, `Exit`; Avalonia `IClassicDesktopStyleApplicationLifetime`; WinUI `AppLifecycle` |
| Close request with veto | The app may cancel a window close | B | B | P | B | B | B | B | no | Qt `closeEvent`; GPUI `on_should_close`; Electron `close` event; WPF and Avalonia `Closing`; WinUI `AppWindow.Closing` |
| Session end | Logout or shutdown notice | B | ? | ? | B | B | ? | ? | no | Qt `commitDataRequest`; Electron `powerMonitor` `shutdown`, `session-end` (Windows); WPF `SessionEnding` |

### 3.2 Menus and commands

| Capability | What it means | Qt | GPUI | Flutter | Electron | WPF | Avalonia | WinUI 3 | In the framework on 2026-11-15 | Note |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Menu bar inside the window | A classic menu bar on Windows and Linux | B | ? | B | B | B | B | B | no | Qt `QMenuBar`, QML `MenuBar`; Zed draws its own in its `title_bar` crate; Flutter Material `MenuBar`; Electron `Menu.setApplicationMenu`; WPF `Menu`; Avalonia `Menu`; WinUI `MenuBar` |
| macOS global menu | The app menu in the system menu bar | B | B | B | B | N | B | N | no | Qt `QMenuBar` maps to it; GPUI `set_menus`, example `set_menus.rs`; Flutter `PlatformMenuBar` (macOS out of the box); Avalonia `NativeMenu` |
| Context menus | Right-click menus | B | P | B | B | B | B | B | partial: the text field's own Cut/Copy/Paste menu | Qt `QMenu`, QML `ContextMenu`; GPUI: Zed's `ui` crate and gpui-kit `menu`; Flutter `MenuAnchor`; Electron `Menu.popup`; WPF and Avalonia `ContextMenu`; WinUI `MenuFlyout` |
| Check and radio menu items | Menu items with checked state | B | ? | B | B | B | B | B | no | Flutter `CheckboxMenuButton`, `RadioMenuButton`; Electron `type: 'checkbox'`; WPF `IsCheckable`; Avalonia `MenuItemToggleType`; WinUI `ToggleMenuFlyoutItem`, `RadioMenuFlyoutItem` |
| Menu roles | About, Preferences, Quit placed where each OS expects | B | B | B | B | N | ? | N | no | Qt `QAction::MenuRole`; GPUI `OsAction`; Flutter `PlatformProvidedMenuItem`; Electron `role` |
| Keyboard shortcuts and accelerators | App-defined key bindings | B | B | B | B | B | B | B | partial: fixed keys only | Qt `QShortcut`, `QKeySequence`; GPUI `KeyBinding`, `Keymap`; Flutter `Shortcuts`, `CallbackShortcuts`; Electron menu `accelerator`; WPF `KeyBinding`; Avalonia `KeyBinding`, `HotkeyManager`; WinUI `KeyboardAccelerator` |
| Platform-standard shortcuts | Ctrl on Windows and Linux, Cmd on macOS, from one definition | B | B | B | B | B | B | B | partial: Ctrl shortcuts in fields | Qt `QKeySequence::StandardKey`; GPUI `secondary` modifier; Flutter `DefaultTextEditingShortcuts`; Electron `CommandOrControl`; Avalonia `PlatformHotkeyConfiguration`. WPF and WinUI target Windows only |
| Command or action system | Commands with enabled and checked state shared by menus, toolbars and keys | B | B | B | B | B | B | B | no | Qt `QAction`; GPUI `Action`, `actions!`, `on_validate_app_menu_command`; Flutter `Actions`, `Intent`; Electron `MenuItem.enabled`; WPF `ICommand`, `RoutedCommand`, `CommandBinding`; Avalonia `ICommand`; WinUI `XamlUICommand`, `StandardUICommand` |
| Standard edit commands | Cut, copy, paste, undo, select all routed to the focused control | B | B | B | B | B | B | B | partial: text fields only | GPUI `OsAction`; Flutter text-editing intents; Electron menu roles `cut`, `copy`, `paste`; WPF `ApplicationCommands`; WinUI `StandardUICommand` |
| Toolbars | Rows of tool buttons | B | P | N | OS (web) | B | B | B | no | Qt `QToolBar`, QML `ToolBar`; gpui-kit `toolbar`; Flutter `AppBar` actions are the nearest; WPF `ToolBar`, `ToolBarTray`; Avalonia `CommandBar`; WinUI `CommandBar` |
| Ribbon | Office-style tabbed command ribbon | N | N | N | N | B | ? | ? | no | WPF `System.Windows.Controls.Ribbon` |
| Command palette | Searchable list of all commands | N | P | N | N | N | N | N | no | Zed's `command_palette` crate is Zed's; gpui-kit `command` |
| Recent files | Recent documents in menus or the OS | N | B | N | B | B | ? | OS | no | GPUI `add_recent_document`; Electron `addRecentDocument`; WPF `JumpList.AddToRecentCategory` |
| Access keys in menus | Alt plus a letter opens a menu item | B | ? | ? | B | B | B | B | no | Qt `&` in text; Electron `&` in labels (Windows, Linux); WPF and Avalonia `_` access keys; WinUI `AccessKey` |

### 3.3 Layout and panels

| Capability | What it means | Qt | GPUI | Flutter | Electron | WPF | Avalonia | WinUI 3 | In the framework on 2026-11-15 | Note |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Stack layout | Children in a row or column | B | B | B | OS (web) | B | B | B | yes: `row`, `column` | Qt `QHBoxLayout`, `QVBoxLayout`, `RowLayout`, `ColumnLayout`; GPUI `div` flex; WPF, Avalonia, WinUI `StackPanel` |
| Flexbox | Grow, shrink, basis, justify, align | ? | B | B | OS (web) | N | B | N | yes: `LayoutStyle` (a flexbox subset) | GPUI uses Taffy (`taffy.rs`); Avalonia `FlexPanel` (in the source tree) |
| Grid layout | Rows and columns with spans | B | B | P | OS (web) | B | B | B | no: wrapping rows only | Qt `QGridLayout`, `GridLayout`; GPUI CSS grid, example `grid_layout.rs`; Flutter `flutter_layout_grid`; WPF, Avalonia, WinUI `Grid` |
| Form layout | Label and field pairs aligned per platform | B | N | N | OS (web) | N | N | N | no | Qt `QFormLayout`. WinUI documents forms as a pattern, not a control |
| Wrap layout | Items flow to the next line | B | B | B | OS (web) | B | B | P | yes: `FlexWrap::Wrap` on rows | Qt Quick `Flow`; Flutter `Wrap`; WPF, Avalonia `WrapPanel`; WinUI: Windows Community Toolkit `WrapPanel` |
| Absolute positioning | Children at fixed coordinates or pinned edges | B | B | B | OS (web) | B | B | B | yes: `Position::Absolute` | Flutter `Stack`, `Positioned`; WPF, Avalonia, WinUI `Canvas` |
| Dock panel | Children docked to the edges, one fills the rest | N | N | N | OS (web) | B | B | P | no | WPF, Avalonia `DockPanel`; WinUI: Windows Community Toolkit `DockPanel` |
| Relative layout | Children placed relative to siblings | B | N | N | OS (web) | N | B | B | no | Qt Quick anchors; Avalonia, WinUI `RelativePanel` |
| Splitters | A draggable divider between panes | B | P | P | N | B | B | P | no | Qt `QSplitter`, QML `SplitView`; gpui-kit `resizable`; Flutter `multi_split_view`; WPF, Avalonia `GridSplitter`; WinUI: Windows Community Toolkit `GridSplitter` |
| Docking | Dockable, floatable tool panels | B | P | ? | N | P | P | ? | no | Qt `QDockWidget`; gpui-kit `dock` (Zed's `workspace` crate has its own docks); WPF `AvalonDock`; Avalonia community `Dock` |
| Floating tool windows | Small owned windows that float above the main window | B | ? | N | B | B | B | B | no | Qt `Qt::Tool`, floating `QDockWidget`; WinUI `OverlappedPresenter.CreateForToolWindow` |
| Tabbed documents | Documents as tabs in one window | B | P | B | OS (web) | B | B | B | no (P3 plans tabs) | Qt `QTabWidget`, `TabBar`; gpui-kit `tab`; Flutter `TabBar`, `TabBarView`; WPF, Avalonia `TabControl`; WinUI `TabView` |
| Tear-off tabs | Drag a tab out into a new window | N | ? | N | N | N | N | B | no | WinUI `TabView` tab tear-out (`TabTearOutWindowRequested`) |
| MDI | Child windows inside a parent window | B | N | N | N | N | N | N | no | Qt `QMdiArea`, `QMdiSubWindow` |
| Scroll area | A scrollable viewport | B | B | B | OS (web) | B | B | B | yes: `scroll_view` | Qt `QScrollArea`, `ScrollView`, `Flickable`; GPUI overflow scroll, example `scrollable.rs`; WPF, Avalonia `ScrollViewer`; WinUI `ScrollViewer`, `ScrollView` |
| Pan and zoom container | Content zoomed with pinch or Ctrl+wheel | B | ? | B | OS (web) | N | ? | B | no | Qt Quick `PinchHandler`; Flutter `InteractiveViewer`; WinUI `ScrollViewer` zoom |
| Stacked pages | Several pages, one visible | B | N | B | OS (web) | N | B | B | partial: `navigator` | Qt `QStackedWidget`, `StackLayout`; Flutter `IndexedStack`; Avalonia `TransitioningContentControl`; WinUI `Frame` |
| Collapsible side pane | A pane that slides in or collapses | B | P | B | N | N | B | B | no | Qt Quick `Drawer`; Flutter `Drawer`, `NavigationRail`; Avalonia, WinUI `SplitView` |
| Responsive layout | Layout switches with available size | B | B | B | OS (web) | N | B | B | partial: `BuildCx::frame_signal` | Qt Quick `LayoutItemProxy`; GPUI `container_query.rs`; Flutter `LayoutBuilder`, `MediaQuery`; Avalonia container queries; WinUI `AdaptiveTrigger` |
| DPI-independent units | Sizes in logical units | B | B | B | OS (web) | B | B | B | yes: dp | GPUI `px`, `rems`; WPF 1/96 inch; WinUI effective pixels |
| Custom layout containers | App-defined layout algorithms | B | B | B | OS (web) | B | B | B | partial: `framebind_layout::Measure` for leaves only | Qt `QLayout` subclass; GPUI `Element`; Flutter `CustomMultiChildLayout`; WPF, Avalonia, WinUI `Panel` overrides |
| Baseline alignment | Align text baselines across a row | B | ? | B | OS (web) | ? | ? | ? | no | Qt `Qt::AlignBaseline`; Flutter `CrossAxisAlignment.baseline` |

### 3.4 Input

| Capability | What it means | Qt | GPUI | Flutter | Electron | WPF | Avalonia | WinUI 3 | In the framework on 2026-11-15 | Note |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Mouse buttons | Left, right and middle buttons | B | B | B | OS (web) | B | B | B | partial: `PointerKind::Mouse` recognised; clicks act as touches | GPUI `MouseButton`; Flutter `kPrimaryButton`, `onSecondaryTap` |
| Hover, enter, leave | Pointer over an element without a press | B | B | B | OS (web) | B | B | B | no (R-DESK-1) | Qt `enterEvent`, `HoverHandler`; GPUI `on_hover`, `.hover()`; Flutter `MouseRegion`; WPF `MouseEnter`; Avalonia, WinUI `PointerEntered` |
| System cursors | Arrow, hand, I-beam, resize and others | B | B | B | OS (web) | B | B | B | no (R-DESK-1) | Qt `Qt::CursorShape`; GPUI `CursorStyle`; Flutter `SystemMouseCursors`; WPF `Cursors`; Avalonia `StandardCursorType`; WinUI `InputSystemCursor` |
| Custom cursor images | A cursor from an image | B | ? | ? | OS (web) | B | B | ? | no | Qt `QCursor(QPixmap)`; Electron CSS `cursor: url()` |
| Mouse wheel | Wheel scrolling | B | B | B | OS (web) | B | B | B | no (R-DESK-1) | GPUI `ScrollWheelEvent`; Flutter `PointerScrollEvent`; Avalonia, WinUI `PointerWheelChanged` |
| Precise trackpad scrolling | Pixel deltas from trackpads | B | B | B | OS (web) | ? | ? | B | no | Qt `QWheelEvent::pixelDelta`; GPUI `ScrollDelta::Pixels`; Flutter `PointerPanZoomUpdateEvent` |
| Trackpad pinch | Two-finger pinch on a trackpad | B | B | B | OS (web) | ? | B | B | no | Qt `QNativeGestureEvent`, `PinchHandler`; GPUI `PinchEvent`; Flutter `ScaleGestureRecognizer`; Avalonia `PinchGestureRecognizer`; WinUI manipulation events |
| Touch on desktop | Touch screens on laptops and tablets | B | B | B | OS (web) | B | B | B | yes: one-finger gestures (tap, pan, long press) | Qt `QTouchEvent`; GPUI `TouchEvent`, `gestures.rs` |
| Multi-touch | Several touch points at once | B | ? | B | OS (web) | B | B | B | no: the first pointer only |  |
| Pen and tablet | Pen kind, pressure, tilt | B | ? | B | OS (web) | B | B | B | partial: the host reports a pen, app handlers cannot tell | Qt `QTabletEvent`; Flutter `PointerDeviceKind.stylus`; Electron Pointer Events; WPF `Stylus`; Avalonia `PointerPoint.Properties.Pressure`; WinUI `PointerPointProperties`. GPUI has `MousePressureEvent` (macOS Force Touch, example `mouse_pressure.rs`) |
| Keyboard focus | One focused element receives keys | B | B | B | OS (web) | B | B | B | yes: `Env::focus` | GPUI `FocusHandle`; Flutter `FocusNode` |
| Tab order | Tab and Shift+Tab traversal with a set order | B | B | B | OS (web) | B | B | B | partial: tree order only | Qt `setTabOrder`; GPUI `tab_stop`, `tab_index`, example `tab_stop.rs`; Flutter `FocusTraversalGroup`, `FocusTraversalOrder`; Electron `tabindex`; WPF, Avalonia `KeyboardNavigation`; WinUI `TabFocusNavigation` |
| Arrow-key navigation in groups | Arrows move focus inside lists and groups | B | ? | B | OS (web) | B | B | B | partial: arrows always move the focus | Flutter `DirectionalFocusIntent`; WPF `KeyboardNavigation.DirectionalNavigation`; WinUI `XYFocusKeyboardNavigation` |
| Focus visuals for keyboard users | A focus ring shown only after keyboard use | B | B | B | OS (web) | B | B | B | yes: `Semantics.focus_ring` | Qt `QFocusFrame`; GPUI example `focus_visible.rs`; Flutter `FocusHighlightMode`; Electron `:focus-visible`; WPF `FocusVisualStyle`; Avalonia `:focus-visible`; WinUI `UseSystemFocusVisuals` |
| Access keys on controls | Alt plus a letter moves to a control | B | ? | ? | OS (web) | B | B | B | no | Qt `&` and `QLabel::setBuddy`; Electron `accesskey` attribute; WPF, Avalonia `AccessText`, `Label.Target`; WinUI `AccessKey`, key tips |
| Keyboard layout awareness | Shortcuts follow the active layout; physical keys available | B | B | B | OS (web) | B | B | B | partial: `Key::Char` | GPUI `keyboard_layout`, `keyboard_mapper`, `on_keyboard_layout_change`; Flutter `LogicalKeyboardKey`, `PhysicalKeyboardKey`; Avalonia `PhysicalKey` |
| IME on Windows | Text Services Framework and IMM input | B | B | B | OS (web) | B | B | B | partial: the editing model (`EditBuffer`, `ImeEdit`) is platform-neutral | GPUI depends on `Win32_UI_Input_Ime` (`gpui_windows`) |
| IME on macOS | `NSTextInputClient` marked text | B | B | B | OS (web) | N | B | N | partial: as above | GPUI `InputHandler`, `replace_and_mark_text_in_range` |
| IME on Linux | IBus, Fcitx, Wayland text input | B | ? | ? | OS (web) | N | ? | N | partial: as above |  |
| IME candidate window placement | The IME window follows the caret | B | B | B | OS (web) | B | B | B | partial: caret geometry (`TextLayout::caret`) | GPUI `compute_ime_candidate_bounds`, `update_ime_position` |
| Dead keys and compose | Accented characters from key sequences | B | ? | ? | OS (web) | B | ? | B | partial: dead keys composed on Android, not seen on a device |  |
| Drag and drop inside the app | Drag data between elements | B | B | B | OS (web) | B | B | B | no | Qt `QDrag`, `DragHandler`, `DropArea`; GPUI `on_drag`, example `drag_drop.rs`; Flutter `Draggable`, `DragTarget`; WPF, Avalonia `DragDrop`; WinUI `CanDrag`, `AllowDrop` |
| Drop from other apps and the file manager | Accept files and data dropped from outside | B | B | P | OS (web) | B | B | B | no | GPUI `ExternalPaths`, `FileDropEvent`; Flutter `desktop_drop`, `super_drag_and_drop`; Electron `webUtils.getPathForFile` |
| Drag out to other apps | Start a drag that leaves the window | B | B | P | B | B | B | B | no | GPUI `start_external_drag`; Flutter `super_drag_and_drop`; Electron `webContents.startDrag` |
| Clipboard text | Copy and paste plain text | B | B | B | B | B | B | OS | partial: `clipboard_copy`, `clipboard_paste` through the Android host | Qt `QClipboard`; Electron `clipboard`; WPF `Clipboard`; Avalonia `IClipboard`; WinUI uses the WinRT `Clipboard` |
| Clipboard rich formats | HTML and RTF on the clipboard | B | ? | P | B | B | B | OS | no | Qt `QMimeData`; Flutter `super_clipboard`; Electron `clipboard.readHTML`, `readRTF` |
| Clipboard images | Images on the clipboard | B | B | P | B | B | ? | OS | no | GPUI `ClipboardItem` image entries; Electron `clipboard.readImage`; WPF `Clipboard.SetImage` |
| Clipboard files | File lists on the clipboard | B | ? | P | ? | B | B | OS | no | WPF `SetFileDropList` |
| Primary selection (Linux) | Middle-click paste of selected text | B | B | ? | B | N | ? | N | no | Qt `QClipboard::Selection`; GPUI `read_from_primary`, `write_to_primary`; Electron clipboard type `selection` |
| Mouse text selection | Drag, double-click word, triple-click line | B | P | B | OS (web) | B | B | B | partial: fields only, with touch handles | gpui-kit `selectable_text`; Flutter `SelectionArea`, `SelectableText` |
| Keyboard scrolling | Page Up, Page Down, Home, End scroll | B | ? | B | OS (web) | B | B | B | partial: accessibility page scroll; Home and End keys exist | Flutter `ScrollIntent` |

### 3.5 The widget kit, basic

One row per common control. For GPUI, P means gpui-kit (`longbridge/gpui-kit`, Apache-2.0, its `component` and `base` crates); Zed's own `ui` crate also has many of these but is Zed's.

| Capability | What it means | Qt | GPUI | Flutter | Electron | WPF | Avalonia | WinUI 3 | In the framework on 2026-11-15 | Note |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Label | Static text | B | B | B | OS (web) | B | B | B | yes: `text` | Qt `QLabel`; GPUI text in `div`, `StyledText`; WPF `Label`, `TextBlock`; WinUI `TextBlock` |
| Push button | A button that runs an action | B | P | B | OS (web) | B | B | B | yes: `button` | gpui-kit `button` |
| Toggle button | A button that stays pressed | B | P | B | N | B | B | B | partial: `Button::selected` | Qt checkable `QPushButton`; gpui-kit `toggle`; Flutter `ToggleButtons`; WPF, Avalonia, WinUI `ToggleButton` |
| Split button | A main action plus a menu arrow | B | ? | N | N | N | B | B | no | Qt `QToolButton` `MenuButtonPopup`; Avalonia, WinUI `SplitButton` |
| Drop-down button | A button that opens a menu | B | ? | B | N | N | B | B | no (P3 plans a menu) | Qt `QToolButton` `InstantPopup`; Flutter `MenuAnchor`, `PopupMenuButton`; Avalonia, WinUI `DropDownButton` |
| Hyperlink | A link that opens a URL or runs an action | B | P | P | OS (web) | B | B | B | no | Qt `QLabel` links, `QCommandLinkButton`; gpui-kit `link`; Flutter `Link` (package `url_launcher`); WPF `Hyperlink`; Avalonia, WinUI `HyperlinkButton` |
| Check box | On or off | B | P | B | OS (web) | B | B | B | no (P3) | gpui-kit `checkbox` |
| Tri-state check box | On, off, mixed | B | ? | B | OS (web) | B | B | B | no | Qt `setTristate`; Flutter `tristate`; Electron `indeterminate`; WPF, Avalonia, WinUI `IsThreeState` |
| Radio button | One of a set | B | P | B | OS (web) | B | B | B | no (P3) | gpui-kit `radio`; WinUI `RadioButtons` |
| Switch | On/off toggle switch | B | P | B | N | N | B | B | no (P3) | QML `Switch`; gpui-kit `switch`; Avalonia, WinUI `ToggleSwitch` |
| Slider | Pick a value on a track | B | P | B | OS (web) | B | B | B | no (R2) | Qt `QSlider`, `Slider`; gpui-kit `slider`; Electron `<input type=range>` |
| Range slider | Pick a range with two thumbs | B | ? | B | N | N | ? | N | no | QML `RangeSlider`; Flutter `RangeSlider` |
| Spin box and numeric input | A number field with steps | B | P | N | OS (web) | P | B | B | no | Qt `QSpinBox`, `QDoubleSpinBox`, QML `SpinBox`; gpui-kit `number_input`; Electron `<input type=number>`; WPF: Extended WPF Toolkit `IntegerUpDown`; Avalonia `NumericUpDown`; WinUI `NumberBox` |
| Text field | Single-line text input | B | P | B | OS (web) | B | B | B | yes: `text_field` | GPUI has `InputHandler` and example `input.rs`; gpui-kit `input`; Zed's `ui_input` |
| Multi-line text area | Multi-line plain text input | B | P | B | OS (web) | B | B | B | yes: `InputKind::Multiline` | Qt `QPlainTextEdit`, QML `TextArea`; WPF `TextBox.AcceptsReturn` |
| Password field | Masked text input | B | ? | B | OS (web) | B | B | B | yes: `secret_field` | Qt `QLineEdit::Password`; Flutter `obscureText`; WPF, WinUI `PasswordBox`; Avalonia `PasswordChar` |
| Masked input | Input that follows a pattern | B | N | P | N | P | B | N | no | Qt `QLineEdit::setInputMask`; Flutter `mask_text_input_formatter`; WPF: Extended WPF Toolkit `MaskedTextBox`; Avalonia `MaskedTextBox` |
| Search field | A text field for search with clear and submit | B | ? | B | OS (web) | N | N | B | no (P3) | QML `SearchField`; Flutter `SearchBar`, `SearchAnchor`; Electron `<input type=search>`; WinUI `AutoSuggestBox` |
| Combo box | Pick one from a drop-down list | B | P | B | OS (web) | B | B | B | no (P3) | Qt `QComboBox`; gpui-kit `select`; Flutter `DropdownMenu`; Electron `<select>` |
| Editable combo box | A drop-down list with free text | B | P | B | OS (web) | B | ? | B | no | Qt `setEditable`; gpui-kit `combobox`; Electron `<datalist>`; WPF, WinUI `IsEditable` |
| Auto-complete | Suggestions while typing | B | ? | B | OS (web) | N | B | B | no | Qt `QCompleter`; Flutter `Autocomplete`; Avalonia `AutoCompleteBox`; WinUI `AutoSuggestBox` |
| List box | A simple selectable list | B | P | B | OS (web) | B | B | B | partial: `virtual_list` without selection | Qt `QListWidget`; gpui-kit `list`; Flutter `ListView` with `ListTile`; Electron `<select multiple>`; WinUI `ListView` |
| Date picker | Pick a date | B | P | B | OS (web) | B | B | B | no (R2) | Qt `QDateEdit` with calendar popup; gpui-kit `date_picker`; Flutter `showDatePicker`; Avalonia `DatePicker`, `CalendarDatePicker`; WinUI `CalendarDatePicker`, `DatePicker` |
| Time picker | Pick a time | B | P | B | OS (web) | N | B | B | no (R2) | Qt `QTimeEdit`; gpui-kit `time_field`; Flutter `showTimePicker`; Avalonia, WinUI `TimePicker` |
| Calendar | A month view to pick dates | B | P | B | N | B | B | B | no | Qt `QCalendarWidget`; gpui-kit `calendar`; Flutter `CalendarDatePicker`; WPF, Avalonia `Calendar`; WinUI `CalendarView` |
| Colour picker | Pick a colour | B | P | P | OS (web) | P | B | B | no | Qt `QColorDialog`; gpui-kit `color_picker`; Flutter `flutter_colorpicker`; WPF: Extended WPF Toolkit `ColorPicker`; Avalonia `Avalonia.Controls.ColorPicker`; WinUI `ColorPicker` |
| Progress bar | Determinate progress | B | P | B | OS (web) | B | B | B | yes: `progress_bar` | gpui-kit `progress`; Electron `<progress>` |
| Busy indicator | Indeterminate activity | B | P | B | N | B | B | B | yes: `spinner` | QML `BusyIndicator`; gpui-kit `spinner`; Flutter `CircularProgressIndicator`; WPF, Avalonia `ProgressBar.IsIndeterminate`; WinUI `ProgressRing` |
| Group box | A titled frame around controls | B | P | N | OS (web) | B | B | N | no | Qt `QGroupBox`, QML `GroupBox`; gpui-kit `group_box`; Electron `<fieldset>`; WPF, Avalonia `GroupBox` |
| Expander | A header that shows or hides content | B | P | B | OS (web) | B | B | B | no | Qt `QToolBox`; gpui-kit `collapsible`, `accordion`; Flutter `ExpansionTile`; Electron `<details>`; WPF, Avalonia, WinUI `Expander` |
| Tabs | Pages switched by tab headers | B | P | B | N | B | B | B | no (P3) | Qt `QTabWidget`, `TabBar`; gpui-kit `tab`; Flutter `TabBar`; WPF, Avalonia `TabControl`; WinUI `TabView`, `SelectorBar`, `Pivot` |
| Segmented control | A row of exclusive options | N | P | B | N | N | N | B | partial: `Button::selected` | gpui-kit `toggle_group`; Flutter `SegmentedButton`; WinUI `SelectorBar` |
| Tooltip | A label shown on hover | B | B | B | OS (web) | B | B | B | no | Qt `QToolTip`, QML `ToolTip`; GPUI `.tooltip()` (`AnyTooltip`); Flutter `Tooltip`; Electron `title` attribute; WinUI `ToolTipService` |
| Status bar | A bar along the bottom of a window | B | P | N | N | B | N | N | no | Qt `QStatusBar`; gpui-kit `status_bar`; WPF `StatusBar` |
| Separator | A thin line between items | B | P | B | OS (web) | B | B | B | yes: `divider` | Qt `MenuSeparator`, `ToolSeparator`; gpui-kit `separator`; Flutter `Divider`; Electron `<hr>`; WinUI `MenuFlyoutSeparator`, `AppBarSeparator` |
| Scroll bar | A draggable scroll thumb | B | P | B | OS (web) | B | B | B | no | gpui-kit `scrollbar`; GPUI example `data_table.rs` draws one with `canvas`; Flutter `Scrollbar` |
| Badge | A count or dot on another element | N | P | B | N | N | N | B | no | gpui-kit `badge`; Flutter `Badge`; WinUI `InfoBadge` |
| Info bar | An inline status message | N | P | B | N | N | P | B | no | gpui-kit `alert`; Flutter `MaterialBanner`; Avalonia community FluentAvalonia `InfoBar`; WinUI `InfoBar` |
| Rating | Star rating input | N | P | N | N | N | N | B | no | gpui-kit `rating`; WinUI `RatingControl` |
| Tags or chips | Compact labels and choices | N | P | B | N | N | N | N | no (P3) | gpui-kit `tag`; Flutter `Chip`, `InputChip`, `FilterChip` |
| Avatar | A person's picture or initials | N | P | B | N | N | N | B | no | gpui-kit `avatar`; Flutter `CircleAvatar`; WinUI `PersonPicture` |
| Image control | Shows a picture | B | B | B | OS (web) | B | B | B | no (R1) | Qt `QLabel` pixmap, QML `Image`; GPUI `img`; WPF, Avalonia, WinUI `Image` |
| Icon control | Shows an icon from a set or a path | B | B | B | N | N | B | B | yes: `icon` | Qt `QIcon`; GPUI `svg`; Flutter `Icon`; Avalonia `PathIcon`; WinUI `FontIcon`, `SymbolIcon`, `PathIcon` |

### 3.6 The widget kit, data and structure

| Capability | What it means | Qt | GPUI | Flutter | Electron | WPF | Avalonia | WinUI 3 | In the framework on 2026-11-15 | Note |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Virtualised list | Only visible rows are built | B | B | B | P | B | B | B | yes: `virtual_list` (fixed row height) | Qt `QListView`, QML `ListView`; GPUI `uniform_list`, `list`; Flutter `ListView.builder`; Electron: web list libraries; WPF `VirtualizingStackPanel`; Avalonia `ListBox`; WinUI `ListView`, `ItemsView` |
| Variable-height virtualised rows | Rows of different heights in a virtual list | B | B | B | P | B | B | B | no (planned in BL docs) | GPUI `list` measures rows |
| Grid or icon view | Tiles in rows and columns | B | ? | B | OS (web) | B | B | B | partial: wrapping rows, not virtualised | Qt `QListView::IconMode`, QML `GridView`; Flutter `GridView.builder`; WinUI `GridView` |
| Tree view | Expandable hierarchy | B | P | B | P | B | B | B | no | Qt `QTreeView`, QML `TreeView`; gpui-kit `tree`, GPUI example `tree.rs` built from primitives; Flutter `TreeSliver`; WPF, Avalonia, WinUI `TreeView` |
| Lazy tree loading | Children loaded on expand | B | ? | ? | P | B | P | B | no | Qt `canFetchMore`, `fetchMore`; Avalonia `TreeDataGrid` (Avalonia Pro); WinUI `HasUnrealizedChildren` |
| Table or data grid | Rows and columns of data | B | P | B | P | B | B | ? | no | Qt `QTableView`, QML `TableView`; gpui-kit `table`, GPUI example `data_table.rs` built from `uniform_list`; Flutter `DataTable` (not virtualised) and first-party package `two_dimensional_scrollables`; Electron: web grids; WPF `DataGrid`; Avalonia `TableView` (docs list, not tagged Pro); WinUI `TableView` in experimental releases only |
| Sortable columns | Click a header to sort | B | P | B | P | B | ? | ? | no | Qt `QSortFilterProxyModel`, header clicks; Flutter `DataTable.sortColumnIndex` |
| Resizable columns | Drag column edges | B | ? | P | P | B | ? | ? | no | Qt `QHeaderView`; Flutter `two_dimensional_scrollables` |
| Reorderable columns | Drag columns to reorder | B | ? | ? | P | B | ? | ? | no | Qt `setSectionsMovable`; WPF `CanUserReorderColumns` |
| Frozen columns and rows | Columns or rows that do not scroll | N | ? | P | P | B | ? | ? | no | Flutter `two_dimensional_scrollables` pinned rows and columns; WPF `FrozenColumnCount` |
| Cell editing | Edit values in place in a grid | B | ? | N | P | B | ? | ? | no | Qt item delegates; WPF `DataGrid` editing |
| Row virtualisation for large tables | 100,000 rows without building them all | B | B | P | P | B | ? | ? | partial: `virtual_list` measured with 10,000 rows | Qt model/view; GPUI `uniform_list` (the table is app or package code); Flutter `two_dimensional_scrollables`; WPF row virtualisation |
| Row grouping | Rows grouped under headers | N | N | N | P | B | ? | ? | no | WPF `CollectionView` grouping |
| Tree table | A tree with columns | B | ? | ? | P | ? | P | ? | no | Qt `QTreeView` with columns; Avalonia `TreeDataGrid` (Avalonia Pro) |
| Property grid | Edit an object's properties in a two-column list | N | N | N | N | P | ? | N | no | WPF: Extended WPF Toolkit `PropertyGrid` |
| Model/view separation | Views read from a model interface | B | N | N | N | B | B | B | partial: `virtual_list(len, row)` builder | Qt `QAbstractItemModel`; WPF, Avalonia, WinUI `ItemsSource`, `ICollectionView`. GPUI and Flutter build rows from callbacks |
| Data binding | Declarative property bindings to a data source | B | N | N | P | B | B | B | partial: signal bindings (`bind_layout`, `bind_visual`), no binding language | QML property bindings, `QDataWidgetMapper`; WPF `Binding`; Avalonia compiled bindings; WinUI `x:Bind`. GPUI views re-render from entities; Flutter rebuilds from state; Electron through web frameworks |
| Selection models | Single, multiple and extended selection | B | N | N | OS (web) | B | B | B | no | Qt `QItemSelectionModel`; WPF, WinUI `SelectionMode`; Avalonia `SelectionModel` |
| Drag to reorder | Reorder items by dragging | B | ? | B | P | N | ? | B | no | Qt `InternalMove`; Flutter `ReorderableListView`; WinUI `CanReorderItems` |
| Filtering and sorting proxies | Filtered or sorted views over one model | B | N | N | N | B | ? | P | no | Qt `QSortFilterProxyModel`; WPF `CollectionViewSource`; WinUI: Windows Community Toolkit `AdvancedCollectionView` |
| Breadcrumb | Path of locations | N | P | N | N | N | N | B | no | gpui-kit `breadcrumb`; WinUI `BreadcrumbBar` |
| Navigation sidebar | Top-level destinations in a side pane | B | P | B | N | N | ? | B | no | QML `Drawer`; gpui-kit `sidebar`; Flutter `NavigationRail`, `NavigationDrawer`; WinUI `NavigationView` |
| Pagination | Page numbers for long collections | N | P | B | N | N | B | B | no | gpui-kit `pagination`; Flutter `PaginatedDataTable`; Avalonia, WinUI `PipsPager` |
| Carousel or flip view | One item at a time, swiped or flipped | B | P | B | N | N | B | B | no | QML `SwipeView`, `PathView`; gpui-kit `carousel`; Flutter `CarouselView`, `PageView`; Avalonia `Carousel`; WinUI `FlipView` |

### 3.7 Dialogs and overlays

| Capability | What it means | Qt | GPUI | Flutter | Electron | WPF | Avalonia | WinUI 3 | In the framework on 2026-11-15 | Note |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Modal dialog | A dialog that blocks the rest of the UI | B | B | B | B | B | B | B | yes: `dialog` | Qt `QDialog`, QML `Dialog`; GPUI `prompt`; Flutter `showDialog`; Electron `dialog.showMessageBox` and the web `<dialog>`; WPF, Avalonia `ShowDialog`; WinUI `ContentDialog` |
| Modeless dialog | A dialog that leaves the window usable | B | B | N | B | B | B | B | no | Qt `QDialog::show`; GPUI a second window; Flutter has one window on stable |
| Sheets (macOS) | A dialog attached to the window's title bar | B | ? | N | B | N | ? | N | no | Qt window-modal dialogs on macOS; Electron `modal` windows on macOS |
| Popovers and flyouts | Anchored overlays | B | B | B | OS (web) | B | B | B | partial: `BuildCx::set_on_top`; overlay layer planned | QML `Popup`; GPUI `anchored`, `deferred`, example `popover.rs`; Flutter `MenuAnchor`, `OverlayPortal`; Electron `popover` attribute; WPF `Popup`; Avalonia `Flyout`; WinUI `Flyout` |
| Overlay layer | A window-level layer above all content | B | B | B | OS (web) | B | B | B | partial: planned (BL 2.5 UI) | QML `Overlay`; GPUI `deferred`; Flutter `Overlay`; WPF `AdornerLayer`; Avalonia `OverlayLayer`; WinUI `Popup` |
| Light dismiss | A click outside closes the overlay | B | B | B | OS (web) | B | B | B | yes: `Dialog::dismissible` | Flutter `barrierDismissible`; WPF `Popup.StaysOpen`; Avalonia `IsLightDismissEnabled`; WinUI `IsLightDismissEnabled` |
| Toasts and in-app notifications | A short message that fades | N | P | B | N | N | B | N | yes: `snackbar_host` | gpui-kit `notification`, `toast`; Flutter `SnackBar`; Avalonia `WindowNotificationManager` |
| Teaching tips | A callout pointing at a control | N | N | N | N | N | N | B | no | WinUI `TeachingTip` |
| Wizard | A multi-page guided dialog | B | N | B | N | N | N | N | no | Qt `QWizard`; Flutter `Stepper` |
| Inline validation | Error messages next to fields | B | N | B | OS (web) | B | B | N | partial: `on_change`; no error slot | Qt `QValidator` (display is app code); Flutter `Form`, `TextFormField.validator`, `errorText`; Electron constraint validation; WPF `Validation.ErrorTemplate`, `INotifyDataErrorInfo`; Avalonia `DataValidationErrors` |
| Dialog button order per platform | OK and Cancel ordered as each OS expects | B | ? | ? | B | N | ? | N | no | Qt `QDialogButtonBox`; Electron native message boxes |
| Default and cancel buttons | Enter and Escape act on the dialog | B | ? | ? | B | B | B | B | partial: dismissible dialogs | Electron `defaultId`, `cancelId`; WPF, Avalonia `IsDefault`, `IsCancel`; WinUI `ContentDialog.DefaultButton` |
| Input dialog | Ask the user for one value | B | N | N | N | N | N | N | no | Qt `QInputDialog` |

### 3.8 Text and documents

| Capability | What it means | Qt | GPUI | Flutter | Electron | WPF | Avalonia | WinUI 3 | In the framework on 2026-11-15 | Note |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Rich text display | Mixed styles in one paragraph | B | B | B | OS (web) | B | B | B | no | Qt `QTextDocument`, QML `Text.RichText`; GPUI `StyledText`; Flutter `Text.rich`; WPF `FlowDocument`, `TextBlock.Inlines`; Avalonia `TextBlock.Inlines`; WinUI `RichTextBlock` |
| Rich text editing | Edit styled text | B | ? | P | OS (web) | B | P | B | no | Qt `QTextEdit`; Flutter `flutter_quill`, `super_editor`; Electron `contenteditable`; WPF `RichTextBox`; Avalonia `RichTextEditor` (Avalonia Pro); WinUI `RichEditBox` |
| Code editor component | An editor for source code | N | P | P | P | P | P | ? | no | Qt `QPlainTextEdit` plus `QSyntaxHighlighter` is the base; Zed's `editor` crate is Zed's; gpui-kit `input` code editor; Flutter `flutter_code_editor`; Electron Monaco, CodeMirror; WPF `AvalonEdit`; Avalonia `AvaloniaEdit` |
| Syntax highlighting | Styled ranges for code | B | B | N | P | P | P | N | no | Qt `QSyntaxHighlighter`; GPUI `HighlightStyle`, `combine_highlights` (grammars are in Zed's `language` crate); Electron highlight.js; AvalonEdit, AvaloniaEdit |
| Markdown rendering | Show Markdown as formatted text | B | P | P | P | P | P | P | no | Qt `QTextDocument::setMarkdown`, QML `Text.MarkdownText`; Zed's `markdown` crate, gpui-kit `text`; Flutter `flutter_markdown_plus`; Electron `marked`; WPF `Markdig.Wpf`; Avalonia `Markdown` (Avalonia Pro); WinUI Windows Community Toolkit `MarkdownTextBlock` |
| HTML rendering | Show an HTML subset without a browser | B | P | P | OS (web) | N | N | N | no | Qt `QTextBrowser`; gpui-kit (HTML rendering named on its page); Flutter `flutter_widget_from_html` |
| Text shaping | Complex scripts and ligatures | B | B | B | OS (web) | B | B | B | yes: shaping with fallback | Avalonia uses HarfBuzz (source tree); WinUI DirectWrite |
| Bidirectional text | Arabic and Hebrew mixed with Latin | B | ? | B | OS (web) | B | B | B | partial: shaped, laid out left to right |  |
| Font fallback | Missing glyphs from other fonts | B | B | B | OS (web) | B | B | B | yes: `FontCollection` from `fonts.xml` | WPF overview: international font support and fallback |
| Font selection | Family, weight, style per text | B | B | B | OS (web) | B | B | B | partial: weight only, system fonts | Qt `QFont`; GPUI `font()` |
| App-bundled fonts | Fonts shipped with the app | B | B | B | OS (web) | B | B | B | partial: `Font::from_bytes`; decided against app choice (D-TEXT-01) | Qt `QFontDatabase::addApplicationFont`; GPUI `add_fonts`; Electron `@font-face` |
| OpenType features | Ligatures, tabular numbers, stylistic sets | B | B | B | OS (web) | B | B | ? | no | Qt `QFont::setFeature`; GPUI `FontFeatures`; Flutter `FontFeature`; WPF `Typography` properties; Avalonia `FontFeatures` |
| Variable font axes | Weight and other axes set by the app | B | ? | B | OS (web) | ? | ? | ? | partial: `wght` only | Qt `QFont::setVariableAxis`; Flutter `FontVariation` |
| Font rendering options | Subpixel anti-aliasing, hinting, gamma | B | B | ? | OS (web) | B | B | ? | no: grey and colour glyphs only | Qt `QFont::HintingPreference`; GPUI `is_subpixel_rendering_supported`, `Subpixel`, `Grayscale` modes; WPF `TextOptions.TextRenderingMode`; Avalonia `TextRenderingMode` |
| Colour emoji | Colour font glyphs | B | B | B | OS (web) | ? | B | B | yes: COLRv1, CBDT, sbix |  |
| Line breaking | Unicode line breaking, CJK | B | ? | B | OS (web) | B | B | B | partial: UAX #14; no dictionary breaking |  |
| Selectable static text | Select and copy labels | B | P | B | OS (web) | N | B | B | no | Qt `setTextInteractionFlags`; gpui-kit `selectable_text`; Flutter `SelectableText`; Avalonia `SelectableTextBlock`; WinUI `IsTextSelectionEnabled` |
| Spell checking | Misspellings marked while typing | N | N | N | B | B | N | B | no | Electron spellchecker (`session`); WPF `SpellCheck.IsEnabled`; WinUI `IsSpellCheckEnabled`. Flutter's `SpellCheckConfiguration` is for Android and iOS |
| Find in text | Search within displayed text | B | N | N | B | N | N | N | no | Qt `QTextDocument::find` (no dialog); Electron `webContents.findInPage`; Zed's `search` crate is Zed's |
| Undo and redo framework | An app-wide undo stack | B | N | B | OS (web) | N | N | N | no | Qt `QUndoStack`, `QUndoView`; Flutter `UndoHistory`, `UndoHistoryController`; Electron `execCommand` for editable text. WPF, Avalonia and WinUI text controls have their own undo only |
| Undo in text fields | Ctrl+Z in a text input | B | P | B | OS (web) | B | B | B | no: `EditBuffer` has no undo | gpui-kit `undo_history` |
| Printing | Send content to a printer | B | N | P | B | B | N | OS | no | Qt Print Support (`QPrinter`, `QPrintDialog`); Flutter `printing`; Electron `webContents.print`; WPF `PrintDialog`; WinUI through the WinRT `PrintManager` |
| Print preview | Show pages before printing | B | N | P | N | B | N | OS | no | Qt `QPrintPreviewDialog`; Flutter `printing`; WPF `DocumentViewer`; WinUI through the Windows print dialog |
| PDF output | Write a PDF | B | N | P | B | N | N | N | no | Qt `QPdfWriter`; Flutter `pdf`; Electron `webContents.printToPDF`; WPF writes XPS |
| PDF viewing | Show a PDF in the app | B | N | ? | OS (web) | N | P | ? | no | Qt PDF (`QPdfView`); Electron uses Chromium's viewer; Avalonia `PdfViewer` (Avalonia Pro) |

### 3.9 Graphics and media

| Capability | What it means | Qt | GPUI | Flutter | Electron | WPF | Avalonia | WinUI 3 | In the framework on 2026-11-15 | Note |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 2D paths | Lines, curves, arcs, fill rules | B | B | B | OS (web) | B | B | B | no (planned) | Qt `QPainterPath`, QML `Shape`; GPUI `PathBuilder`; Flutter `Path`; WPF, Avalonia `PathGeometry`; WinUI `Path` |
| Gradients | Linear and radial gradients | B | B | B | OS (web) | B | B | B | no (planned, R-CORE-13) | GPUI `linear_gradient`, example `gradient.rs` |
| Rotate and scale transforms | Transforms beyond translation | B | ? | B | OS (web) | B | B | B | partial: translation only |  |
| Blend modes | Multiply, screen and other modes | B | ? | B | OS (web) | N | B | ? | no | Qt `QPainter::CompositionMode`; Flutter `BlendMode`; Avalonia `BitmapBlendingMode` |
| Clipping | Clip to rectangles, rounded shapes, paths | B | B | B | OS (web) | B | B | B | partial: axis-aligned clips only |  |
| Custom painting | Draw from code into an element | B | B | B | OS (web) | B | B | P | yes: `Painter` | Qt `QPainter`, QML `Canvas`; GPUI `canvas`; Flutter `CustomPaint`; WPF `OnRender`; Avalonia `Render`; WinUI: Win2D `CanvasControl` (Microsoft package) |
| Charts | Line, bar and pie charts | B | P | P | P | P | P | P | no | Qt Graphs (GPLv3 or commercial; Qt Charts is deprecated); gpui-kit `chart`, `plot`; Flutter `fl_chart`; Electron Chart.js; WPF LiveCharts; Avalonia `Charts` (Avalonia Pro); WinUI `Chart` in experimental releases only, LiveCharts |
| Raster images | PNG and JPEG display | B | B | B | OS (web) | B | B | B | no (R1) |  |
| SVG | Scalable vector images | B | B | P | OS (web) | P | P | B | partial: icons compiled from SVG paths | Qt SVG; GPUI `svg`, `img`; Flutter `flutter_svg`; WPF SharpVectors; Avalonia community `Avalonia.Svg`; WinUI `SvgImageSource` |
| Animated images | GIF and animated WebP | B | B | B | OS (web) | P | ? | B | no | Qt `QMovie`, `AnimatedImage`; GPUI example `gif_viewer.rs`; WPF `WpfAnimatedGif`; WinUI `BitmapImage` |
| Icon set included | A ready icon library | B | P | B | N | N | N | B | partial: 40 Lucide icons | Qt `QIcon::ThemeIcon`; gpui-kit icons (Zed's `IconName` is Zed's); Flutter `Icons`; WinUI `Symbol`, Segoe Fluent Icons |
| Animations and transitions | Property animations, transitions | B | B | B | OS (web) | B | B | B | yes: `spring`, `tween` | Qt `QPropertyAnimation`, `Behavior`; GPUI `Animation`, `with_animation`; WPF `Storyboard`; Avalonia `Transitions`; WinUI `Storyboard`, implicit animations |
| Spring animations | Physics-based motion | B | B | B | N | N | B | B | yes: `SpringConfig` | QML `SpringAnimation`; GPUI `spring.rs`; Flutter `SpringSimulation`; Avalonia `SpringEasing`; WinUI `SpringNaturalMotionAnimation` |
| Blur | Blur a layer or what is behind | B | ? | B | OS (web) | B | B | B | no (R-CORE-27) | Qt `MultiEffect`, `QGraphicsBlurEffect`; Flutter `ImageFiltered`, `BackdropFilter`; WPF, Avalonia `BlurEffect`; WinUI `AcrylicBrush` |
| Drop shadows | Shadows under elements | B | B | B | OS (web) | B | B | B | yes: `Visual::shadow` | GPUI example `shadow.rs`; WPF `DropShadowEffect`; Avalonia `BoxShadow`; WinUI `ThemeShadow` |
| Custom shaders | App shader code | B | N | B | OS (web) | B | ? | ? | no | QML `ShaderEffect`, Qt Shader Tools; Flutter `FragmentProgram`; Electron WebGL; WPF `ShaderEffect` |
| 3D content | 3D scenes in the UI | B | N | N | OS (web) | B | N | N | no | Qt Quick 3D (GPLv3 or commercial); Electron WebGL, WebGPU; WPF `Viewport3D` |
| GPU surface embedding | Render own GPU content into an element | B | B | ? | OS (web) | B | B | B | no | Qt `QQuickRhiItem`, `QOpenGLWidget`; GPUI `surface` (macOS `CVPixelBuffer`); WPF `D3DImage`; Avalonia `OpenGlControlBase`; WinUI `SwapChainPanel` |
| Video playback | Play video in the UI | B | N | P | OS (web) | B | P | B | no (R4) | Qt Multimedia; Flutter `video_player` (macOS), `media_kit`; WPF `MediaElement`; Avalonia `MediaPlayer` (Avalonia Pro); WinUI `MediaPlayerElement` |
| Audio playback | Play sound | B | N | P | OS (web) | B | N | B | no | Qt Multimedia; Flutter `audioplayers`; WPF `MediaPlayer`, `SoundPlayerAction`; WinUI `MediaPlayerElement` |
| Camera | Camera preview and capture | B | N | P | OS (web) | N | N | OS | no (R5, Android) | Qt `QCamera`; Flutter `camera` (desktop implementations vary); Electron `getUserMedia`; WinUI through WinRT `MediaCapture` |
| Web view | A browser view inside the app | B | P | P | B | P | ? | B | no (R4) | Qt WebEngine, Qt WebView; gpui-kit `webview` crate; Flutter `webview_flutter` (macOS), community packages elsewhere; Electron `WebContentsView`, `<webview>`; WPF `Microsoft.Web.WebView2`; Avalonia `WebView` (the controls page does not tag it Pro, other Avalonia pages list it in paid tiers); WinUI `WebView2` |
| Native child windows | Host foreign controls or windows | B | ? | ? | N | B | B | ? | no (R4 plans native views) | Qt `createWindowContainer`, `QWindow::fromWinId`; WPF `HwndHost`, `WindowsFormsHost`; Avalonia `NativeControlHost` |

### 3.10 Theming and look

| Capability | What it means | Qt | GPUI | Flutter | Electron | WPF | Avalonia | WinUI 3 | In the framework on 2026-11-15 | Note |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Native look per OS | Controls look like each OS's own | B | N | N | OS (web) | B | N | B | no | Qt `QStyle` (Windows, macOS, Fusion) and Qt Quick Controls styles macOS and Windows; Flutter draws Material and Cupertino; Electron form controls drawn by Chromium; WPF Aero2; WinUI Fluent (Windows only) |
| One look on every OS | The same look everywhere | B | B | B | OS (web) | B | B | B | yes: one theme | Qt Fusion, Basic, Material, Universal styles |
| Light and dark from the system | Follow the OS appearance | B | B | B | B | B | B | B | yes: `Env::system_dark` | Qt `QStyleHints::colorScheme`; GPUI `WindowAppearance`, `on_appearance_changed`; Flutter `platformBrightness`; Electron `nativeTheme`; WPF `ThemeMode` (.NET 9 and later); Avalonia `ThemeVariant`; WinUI `RequestedTheme` |
| System accent colour | The OS accent colour | B | ? | P | B | ? | ? | B | no | Qt `QPalette::Accent`; Flutter `system_theme`; Electron `systemPreferences.getAccentColor`; WinUI `SystemAccentColor` |
| High contrast | Follow the OS high-contrast mode | ? | ? | ? | B | B | ? | B | no | Electron `nativeTheme.shouldUseHighContrastColors`; WPF `SystemParameters.HighContrast`; WinUI high-contrast theme dictionaries |
| Stylesheets | Selector-based style rules | B | N | N | OS (web) | N | B | N | no | Qt Style Sheets; Electron CSS; Avalonia styles use CSS-like selectors |
| Styles and resources | Named styles and shared resources | N | N | B | OS (web) | B | B | B | partial: fixed theme tokens | Flutter `ThemeData` and component themes; WPF `Style`, `ResourceDictionary`; Avalonia `ControlTheme`; WinUI `Style`, `ResourceDictionary` |
| Control templates | Replace a control's visuals, keep its behaviour | B | N | N | OS (web) | B | B | B | no | Qt Quick Controls customisation (`background`, `contentItem`); WPF, Avalonia, WinUI `ControlTemplate` |
| Subtree themes | A different theme for part of the UI | N | N | B | OS (web) | B | B | B | no | Flutter `Theme`; WPF resources; Avalonia `ThemeVariantScope`; WinUI `RequestedTheme` per element |
| Fluent design kit | Microsoft Fluent look | B | N | N | P | B | B | B | no | Qt Quick `FluentWinUI3` style; Electron Fluent UI web components; WPF Fluent theme (.NET 9 and later); Avalonia `FluentTheme`; WinUI |
| Material design kit | Google Material look | B | N | B | P | P | P | N | no | Qt Quick `Material` style; Flutter Material; Electron MUI; WPF `MaterialDesignInXAML`; Avalonia `Material.Avalonia` |
| macOS look kit | macOS-style controls | B | N | P | N | N | N | N | no | Qt `macOS` style; Flutter `macos_ui` |
| Density or compact mode | Tighter spacing for pointer input | N | N | B | N | N | B | ? | no | Flutter `VisualDensity`; Avalonia `FluentTheme` `DensityStyle` |

### 3.11 Accessibility

| Capability | What it means | Qt | GPUI | Flutter | Electron | WPF | Avalonia | WinUI 3 | In the framework on 2026-11-15 | Note |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Windows UI Automation | Screen readers on Windows (Narrator, NVDA, JAWS) | B | B | ? | OS (web) | B | B | B | partial: the AccessKit tree is platform-neutral; no Windows adapter | Qt uses UI Automation on Windows; GPUI `accesskit_windows` (`gpui_windows`); Electron through Chromium; WPF, WinUI `AutomationPeer`; Avalonia automation peers. Flutter's accessibility pages list desktop screen readers for web only |
| macOS accessibility | VoiceOver on macOS | B | B | ? | OS (web) | N | ? | N | partial: as above, no macOS adapter | Qt uses Apple's accessibility framework; GPUI `accesskit_macos` (`gpui_macos`) |
| Linux AT-SPI | Orca on Linux | B | B | ? | OS (web) | N | B | N | partial: as above, no AT-SPI adapter | Qt AT-SPI over D-Bus; GPUI `accesskit_unix` (`gpui_linux`); Avalonia `Avalonia.FreeDesktop.AtSpi` |
| Names and roles for custom controls | Accessibility metadata on any element | B | B | B | OS (web) | B | B | B | yes: `Semantics`, `BuildCx::bind_semantics` | Qt `QAccessibleInterface`, QML `Accessible`; GPUI `role`, `aria_label` (example `a11y.rs`); Flutter `Semantics`; Electron ARIA; WPF, Avalonia, WinUI `AutomationProperties` |
| Accessibility actions | Screen-reader actions such as increment | B | B | B | OS (web) | B | B | B | yes: `BuildCx::accessibility_action` | GPUI `on_a11y_action`, `AccessibleAction::Increment` |
| Announcements and live regions | Speak a change | B | ? | B | OS (web) | B | ? | B | yes: `announce`, `Semantics.live` | Qt `QAccessibleAnnouncementEvent`; Flutter `SemanticsService.announce`; Electron `aria-live`; WPF, WinUI `RaiseNotificationEvent` |
| Accessible lists, tables and trees | Row, column and level information | B | B | B | OS (web) | B | ? | B | partial: list size and position | GPUI `aria_position_in_set`, `aria_size_of_set`, `aria_level` |
| Accessible text | Caret and selection exposed to screen readers | B | ? | ? | OS (web) | B | ? | B | partial: text runs per line for fields | Qt `QAccessibleTextInterface`; WPF, WinUI `TextPattern` |
| Keyboard-only operation | Every built-in control works without a pointer | B | ? | B | OS (web) | B | B | B | partial: Tab, arrows, Enter, Space |  |
| OS text size | Follow the OS text-size setting | ? | ? | ? | ? | ? | ? | B | yes: `Env::font_scale` (Android) | WinUI follows the Windows text-size setting |
| Reduced motion | Follow the OS reduce-motion setting | ? | P | B | OS (web) | ? | ? | OS | partial: `Env::reduce_motion` on Android, read by the dialog (D-IOS-12 for iOS) | gpui-kit `reduce_motion`; Flutter `MediaQuery.disableAnimations`; Electron `prefers-reduced-motion`; WinUI through `UISettings.AnimationsEnabled` |
| Accessibility checks in tests | Automated accessibility rules | N | N | B | OS (web) | OS | ? | OS | partial: tree checked with `accesskit_consumer` | Flutter `meetsGuideline`; Electron Chrome DevTools; Windows Accessibility Insights |

### 3.12 Internationalisation

For the three .NET toolkits, B in this area can mean the .NET base library rather than the UI toolkit; the note says so.

| Capability | What it means | Qt | GPUI | Flutter | Electron | WPF | Avalonia | WinUI 3 | In the framework on 2026-11-15 | Note |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Translation system and tools | Message catalogues, extraction and editor | B | N | B | P | B | B | B | no | Qt `QTranslator`, `lupdate`, `lrelease`, Qt Linguist; Flutter `gen-l10n`, ARB; Electron `i18next`; WPF and Avalonia .NET `.resx`; WinUI MRT Core `.resw`, `x:Uid` |
| Plurals | Per-locale plural rules | B | N | B | OS (web) | N | N | N | no | Qt `tr()` with `%n`; Flutter ARB with ICU syntax; Electron `Intl.PluralRules` |
| Date, number and currency formats | Locale-aware formatting | B | N | P | OS (web) | B | B | B | no | Qt `QLocale`; Flutter `intl` (Dart team package); Electron `Intl`; .NET `CultureInfo` |
| Right-to-left mirroring | Layout mirrored for RTL locales | B | P | B | OS (web) | B | B | B | no | Qt `layoutDirection`; gpui-kit `layout_direction`; Flutter `Directionality`; Electron `dir=rtl`; WPF, Avalonia, WinUI `FlowDirection` |
| Locale switch at run time | Change language without restart | B | N | B | N | ? | ? | ? | no | Qt `installTranslator` and `LanguageChange`; Flutter `Localizations.override` |
| System locale and languages | Read the OS locale and preferred languages | B | ? | B | B | B | B | B | partial: the locale picks the CJK face | Qt `QLocale::uiLanguages`; Flutter `PlatformDispatcher.locales`; Electron `getLocale`, `getPreferredSystemLanguages`; .NET `CultureInfo.CurrentUICulture` |
| Localised framework strings | Built-in dialogs and menus translated | B | N | B | OS | ? | ? | B | no (R-CORE-17) | Qt ships translations for its own strings; Flutter `GlobalMaterialLocalizations`; Electron native dialogs use OS strings |
| Calendar systems | Non-Gregorian calendars | B | N | N | OS (web) | B | B | B | no | Qt `QCalendar`; .NET calendars; WinUI `CalendarView.CalendarIdentifier` |
| Locale-aware sorting | Collation | B | N | N | OS (web) | B | B | B | no | Qt `QCollator`; Electron `Intl.Collator`; .NET `CompareInfo` |

### 3.13 Application services

| Capability | What it means | Qt | GPUI | Flutter | Electron | WPF | Avalonia | WinUI 3 | In the framework on 2026-11-15 | Note |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Settings storage | Small persistent preferences | B | N | P | P | ? | N | OS | no | Qt `QSettings`; Flutter `shared_preferences` (first-party package); Electron `electron-store`; WinUI `ApplicationData.LocalSettings` (packaged apps) |
| File system access | Read and write files | B | B | B | B | B | B | B | yes: Rust `std::fs` | GPUI through the Rust standard library; Flutter `dart:io`; Electron Node `fs`; .NET `System.IO` |
| File watching | Notice file changes | B | P | B | B | B | B | B | no (the Rust `notify` crate exists) | Qt `QFileSystemWatcher`; GPUI apps use crates (Zed's `fs` crate is Zed's); Flutter `FileSystemEntity.watch`; Electron Node `fs.watch`; .NET `FileSystemWatcher` |
| HTTP client | HTTP requests | B | P | B | B | B | B | B | no: the app's own | Qt `QNetworkAccessManager`; GPUI apps use crates (Zed's `http_client` is Zed's); Flutter `HttpClient`; Electron `net`; .NET `HttpClient` |
| WebSocket | WebSocket client | B | P | B | OS (web) | B | B | B | no | Qt WebSockets; Flutter `WebSocket`; .NET `ClientWebSocket` |
| Local database | Embedded SQL storage | B | P | P | P | P | P | P | no | Qt SQL; Rust `rusqlite` (Zed's `sqlez` is Zed's); Flutter `drift`; Electron `better-sqlite3`; .NET `Microsoft.Data.Sqlite` |
| Background work and UI-thread hand-off | Run work off the UI thread and post results back | B | B | B | B | B | B | B | partial: Rust threads and `BlockingChannel`; a core-to-UI channel is planned | Qt `QThread`, `QtConcurrent`, queued signals; GPUI `background_executor`, `foreground_executor`; Flutter `Isolate`, `compute`; Electron `utilityProcess`; WPF `Dispatcher`; Avalonia `Dispatcher.UIThread`; WinUI `DispatcherQueue` |
| Async integrated with the event loop | Await on the UI thread | B | B | B | B | B | B | B | no: no async runtime (D-REUSE-03) | Qt `QFuture` continuations; GPUI executor integrated with the platform event loop (README) |
| Timers | One-shot and repeating timers | B | B | B | OS (web) | B | B | B | yes: `after`, `ticker` | Qt `QTimer`; WPF, Avalonia `DispatcherTimer`; WinUI `DispatcherQueueTimer` |
| Inter-process communication | Talk to other processes | B | N | P | B | B | B | B | no | Qt `QLocalSocket`, Qt Remote Objects, Qt D-Bus; Electron `MessagePortMain`, `utilityProcess`; .NET named pipes |
| Child processes | Start and talk to processes | B | B | B | B | B | B | B | yes: Rust `std::process` | Qt `QProcess`; Flutter `Process`; Electron Node `child_process`; .NET `Process` |
| OS credential storage | Keychain, Credential Manager, Secret Service | P | B | P | B | P | N | OS | no (secure storage planned on Android) | Qt community `QtKeychain`; GPUI `read_credentials`, `write_credentials`, `delete_credentials`; Flutter `flutter_secure_storage`; Electron `safeStorage`; WinUI through WinRT `PasswordVault` |
| Auto-update | Download and install new versions | B | N | P | B | B | P | OS | no | Qt Installer Framework maintenance tool; Zed's `auto_update` crate is Zed's; Flutter `auto_updater`; Electron `autoUpdater` (macOS, Windows); WPF ClickOnce; Avalonia `Velopack`; WinUI MSIX App Installer updates |
| Crash reporting | Collect crash dumps | N | N | P | B | N | N | N | no | Flutter `sentry_flutter`; Electron `crashReporter` |
| Logging | Framework log facility | B | P | B | P | P | ? | P | partial: warning kinds and counts only (D-SEC-01) | Qt `QLoggingCategory`; Rust `log`; Flutter `dart:developer` `log`; Electron `electron-log`; .NET `Microsoft.Extensions.Logging` |
| App plugins | Load extensions into the app | B | N | N | N | B | B | B | no | Qt `QPluginLoader`; .NET assembly loading. Zed's extension system is Zed's |
| Scripting | Script the app at run time | B | N | N | B | N | N | N | no | Qt `QJSEngine`, QML; Electron apps are JavaScript |

### 3.14 Platform integration

| Capability | What it means | Qt | GPUI | Flutter | Electron | WPF | Avalonia | WinUI 3 | In the framework on 2026-11-15 | Note |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Native API access | Call OS APIs directly | B | B | B | B | B | B | B | yes: Rust calls C; a typed channel to Kotlin | Qt C++ and Objective-C++; GPUI Rust FFI (`objc2`, `windows` crates); Flutter `dart:ffi`; Electron Node native modules; .NET P/Invoke; WinUI also C++/WinRT |
| Open URLs and files with the default app | Hand a URL or file to the OS | B | B | P | B | B | B | OS | no (planned plugin on Android) | Qt `QDesktopServices::openUrl`; GPUI `open_url`, `open_with_system`; Flutter `url_launcher` (first-party package); Electron `shell.openExternal`; .NET `Process.Start`; Avalonia `Launcher`; WinUI `Windows.System.Launcher` |
| Reveal in file manager | Show a file in Finder or Explorer | N | B | N | B | OS | ? | OS | no | GPUI `reveal_path`; Electron `shell.showItemInFolder` |
| Share | System share sheet | N | N | P | B | N | N | OS | no (planned on Android) | Flutter `share_plus`; Electron `ShareMenu` (macOS); WinUI `DataTransferManager` |
| OS search indexing | Content searchable from the OS | N | N | N | N | N | N | B | no | WinUI: App Content Search (Windows App SDK, Limited Access Feature) |
| OS widgets | Desktop or panel widgets | N | N | N | N | N | N | B | no | Windows Widgets through the Windows App SDK |
| Touch Bar | macOS Touch Bar items | N | N | N | B | N | N | N | no | Electron `TouchBar` (experimental) |
| Power and sleep events | Suspend, resume, power mode | ? | B | P | B | B | ? | B | partial: `Env::power_saving` | GPUI `on_system_sleep`, `on_system_wake`, `power_mode`, `thermal_state`; Electron `powerMonitor`; WPF `SystemEvents.PowerModeChanged`; WinUI power management (app lifecycle) |
| Prevent sleep | Keep the display or system awake | N | B | P | B | OS | ? | OS | no | GPUI `prevent_idle_sleep`, `prevent_app_nap`; Flutter `wakelock_plus`; Electron `powerSaveBlocker` |
| Network status | Online and offline events | B | N | P | B | B | B | B | no | Qt `QNetworkInformation`; Flutter `connectivity_plus`; Electron `net.online`; .NET `NetworkChange` |
| Printer list | Enumerate printers | B | N | P | B | B | N | OS | no | Qt `QPrinterInfo`; Electron `getPrintersAsync`; WPF `PrintQueue` |
| Bluetooth | Bluetooth devices | B | N | P | OS (web) | OS | N | OS | no | Qt Bluetooth; Flutter `flutter_blue_plus`; Electron Web Bluetooth |
| USB and serial | Serial ports and USB devices | B | N | P | OS (web) | P | P | P | no | Qt Serial Port; Flutter `libserialport`; Electron Web Serial, WebUSB; .NET `System.IO.Ports` package |
| Screen capture | Capture the screen or a window | B | B | P | B | N | N | OS | no | Qt `QScreenCapture`; GPUI `ScreenCaptureSource`; Electron `desktopCapturer`; Windows `Windows.Graphics.Capture` |
| Global hotkeys | Shortcuts that work while the app is in the background | P | ? | P | B | OS | N | OS | no | Qt community `QHotkey`; Flutter `hotkey_manager`; Electron `globalShortcut`; Windows `RegisterHotKey` |
| Autostart at login | Launch when the user logs in | N | ? | P | B | OS | N | OS | no | Flutter `launch_at_startup`; Electron `setLoginItemSettings`; WinUI `StartupTask` (packaged) |
| Push notifications | Server-sent notifications | N | N | P | B | N | N | B | no | Flutter `firebase_messaging`; Electron `pushNotifications` (macOS); WinUI `PushNotificationManager` |
| In-app purchase | Store purchases | N | N | P | B | OS | N | OS | no | Flutter `in_app_purchase`; Electron `inAppPurchase` (Mac App Store); Windows `Windows.Services.Store` |
| Biometric prompt | Touch ID or Windows Hello | N | N | P | B | OS | N | OS | no (planned on Android) | Flutter `local_auth`; Electron `systemPreferences.promptTouchID` (macOS); Windows `UserConsentVerifier` |

### 3.15 Packaging and distribution

Cells say who provides the tool: B a first-party tool or documented path, P a third-party tool, OS the platform's own tools.

| Capability | What it means | Qt | GPUI | Flutter | Electron | WPF | Avalonia | WinUI 3 | In the framework on 2026-11-15 | Note |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| MSIX | Windows app package | ? | N | P | ? | B | ? | B | no | Flutter `msix` package; WPF Windows Application Packaging Project; WinUI single-project MSIX |
| EXE installer | A Windows setup program | B | N | P | B | B | P | P | no | Qt Installer Framework; Electron Forge Squirrel maker; WPF ClickOnce; Avalonia `Velopack` |
| MSI | Windows Installer package | P | P | P | B | P | P | P | no | Electron Forge WiX maker; others use WiX Toolset |
| macOS app bundle and DMG | A `.app` in a disk image | B | P | B | B | N | ? | N | no | Qt `macdeployqt` (`-dmg`); Rust `cargo-bundle`; `flutter build macos` makes the `.app`; Electron Forge DMG maker |
| macOS PKG | A macOS installer package | ? | P | P | B | N | ? | N | no | Electron Forge pkg maker |
| AppImage | A portable Linux image | P | P | P | P | N | P | N | no | linuxdeploy, electron-builder |
| deb and rpm | Linux distribution packages | ? | P | P | B | N | P | N | no | Electron Forge deb and rpm makers; Rust `cargo-deb` |
| Flatpak | Sandboxed Linux package | P | P | P | B | N | P | N | no | Electron Forge Flatpak maker |
| Snap | Snap Store package | P | P | B | B | N | P | N | no | Flutter documents Snap Store release; Electron `snapcraft` guide |
| Code signing and notarisation | Signed binaries, Apple notarisation | B | OS | OS | B | OS | OS | OS | no (debug signing only on Android) | Qt `macdeployqt -codesign`; Electron Forge `osxSign`, `osxNotarize`; others use the OS tools |
| Microsoft Store | Publish to the Microsoft Store | ? | N | P | B | B | ? | B | no | Electron Windows Store guide; Flutter `msix` package |
| Mac App Store | Publish to the Mac App Store | B | N | B | B | N | ? | N | no | Electron Mac App Store submission guide; Flutter macOS release docs |
| Delta updates | Download only what changed | ? | N | N | B | N | P | OS | no | Electron Squirrel.Windows delta packages; Avalonia `Velopack`; MSIX differential updates |
| Self-contained deployment | No separate runtime install needed | B | B | B | B | B | B | B | yes: one native library | Qt `windeployqt`; GPUI one binary; Flutter bundles its engine; Electron bundles Chromium and Node; .NET self-contained publish; Windows App SDK self-contained mode |
| Sandboxing | App Sandbox, AppContainer | OS | OS | OS | B | OS | OS | OS | no | Electron renderer sandbox and Mac App Store builds; others use the OS mechanisms |
| ARM64 builds | Native Arm64 on desktop | B | B | B | B | B | B | B | yes: `arm64-v8a` on Android | Flutter Windows, macOS, Linux Arm64; Electron Windows on Arm guide; Avalonia ARM64 |

### 3.16 Tooling and developer experience

| Capability | What it means | Qt | GPUI | Flutter | Electron | WPF | Avalonia | WinUI 3 | In the framework on 2026-11-15 | Note |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Visual designer | Drag-and-drop UI design | B | N | N | N | B | B | N | no | Qt Widgets Designer, Qt Design Studio; Visual Studio WPF XAML designer; Avalonia XAML previewer |
| Live preview | See UI changes without running the app | B | N | ? | N | B | B | B | no | QML Preview, Qt Design Studio; Avalonia previewer; WinUI XAML Live Preview |
| Hot reload | Change code in a running app | B | B | B | P | B | P | B | no | QML Preview reload; GPUI `hot-reload` feature (uses `subsecond`); Flutter hot reload on desktop; Electron through Vite and similar; .NET Hot Reload and XAML Hot Reload; Avalonia community `HotAvalonia` |
| UI inspector | Inspect the element tree at run time | P | B | B | B | B | B | B | no | Qt: KDAB GammaRay; GPUI `inspector` feature; Flutter DevTools; Chromium DevTools; Visual Studio Live Visual Tree; Avalonia DevTools (F12) |
| Performance profiler | Frame and CPU timing | B | B | B | B | B | ? | B | partial: a `frames=` log line | Qt Creator QML Profiler; GPUI `profiler` feature; Flutter DevTools; Chromium DevTools; Visual Studio |
| Memory profiler | Heap and allocation views | P | ? | B | B | B | ? | B | partial: `measure.sh`, allocation-count tests | Qt: Heaptrack; GPUI `leak-detection` feature; Flutter DevTools; Chromium DevTools; Visual Studio |
| Debug overlay | Layout bounds, repaint regions | B | B | B | B | ? | ? | B | partial: `Env::show_frame_stats` | Qt `QSG_VISUALIZE`; GPUI `debug_overlay.rs`; Flutter `debugPaintSizeEnabled`; Chromium paint flashing; WinUI `EnableRedrawRegions` |
| Headless UI tests | Drive the UI in-process in tests | B | B | B | P | N | B | N | yes: `App` driven in tests | Qt Test, Qt Quick Test; GPUI `#[gpui::test]`, `TestAppContext`; Flutter `testWidgets`; Electron Playwright; Avalonia `Avalonia.Headless` |
| Out-of-process UI automation | Drive the built app from outside | P | ? | B | P | OS | P | OS | no | Qt: Squish (commercial); Flutter `integration_test`, `flutter_driver`; Electron Playwright; Windows UI Automation and WinAppDriver; Avalonia: Appium |
| Project templates and CLI | Create a project with one command | B | P | B | B | B | B | B | no: manual steps | Qt Creator wizards; community `create-gpui-app`; `flutter create`; `create-electron-app`; `dotnet new wpf`, Avalonia templates, WinUI templates |
| IDE support | Framework-aware IDE plugins | B | N | B | N | B | B | B | no | Qt Creator and Qt VS Code extension; Flutter VS Code and Android Studio plugins; Visual Studio; Avalonia Rider and VS extensions |
| Documentation and samples | Official docs and examples | B | B | B | B | B | B | B | yes: local docs, references, gallery | GPUI examples and in-code guides (`_accessibility.rs`, `_ownership_and_data_flow.rs`); WinUI 3 Gallery |
| Declarative UI language | A markup language for UI | B | N | N | OS (web) | B | B | B | no: Rust code | QML; Electron HTML; XAML, AXAML |

### 3.17 Performance model

Only what the fetched documentation states; no benchmark figures. Rows without a documented statement are ?.

| Capability | What it means | Qt | GPUI | Flutter | Electron | WPF | Avalonia | WinUI 3 | In the framework on 2026-11-15 | Note |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| GPU-accelerated rendering | Drawing on the GPU | B | B | B | B | B | B | B | yes: Vulkan | Qt Quick through RHI (Qt Widgets draw with the raster engine by default); WPF overview: hardware acceleration |
| Metal on macOS | Apple's GPU API | B | B | B | B | N | B | N | no: Vulkan only; Metal planned for iOS | Qt RHI default on macOS; GPUI `objc2-metal`; Electron through Chromium; Avalonia `Avalonia.Metal` |
| Direct3D on Windows | Microsoft's GPU API | B | B | ? | B | B | ? | B | no | Qt RHI default Direct3D 11, also 12; GPUI Direct3D 11 and DirectComposition (`gpui_windows`); WPF DirectX |
| Vulkan | Khronos GPU API | B | B | ? | ? | N | B | N | yes | Qt RHI; GPUI through `wgpu` on Linux (`gpui_wgpu`); Avalonia `Avalonia.Vulkan` |
| OpenGL | OpenGL or OpenGL ES backend | B | B | B | B | N | B | N | no (not scheduled since 2026-11-19, D-RENDER-05: Vulkan 1.1 is required) | Qt RHI default outside Windows and macOS; GPUI `wgpu` GLES; Avalonia OpenGL on Linux |
| Software rendering | CPU fallback | B | ? | ? | ? | ? | B | ? | no | Qt Widgets raster engine; Avalonia framebuffer software rendering on Linux |
| Render thread | Rendering off the UI thread | B | ? | ? | B | ? | ? | ? | yes: a render thread | Qt Quick scene graph renders on a separate thread on most platforms; Electron Chromium compositor |
| Frame scheduling on vsync | Frames paced to the display | ? | B | ? | OS (web) | ? | ? | ? | yes | GPUI `on_request_frame`, `refresh_interval`; Electron `requestAnimationFrame` |
| No frames at rest | Idle apps draw nothing | ? | ? | ? | ? | ? | ? | ? | yes: tested | No reference states its idle cost in the pages fetched |
| Retained element tree | UI objects kept between frames | B | N | B | OS (web) | B | B | B | yes: built once, bindings rerun | GPUI calls `render` each frame (README: hybrid immediate and retained mode) |
| Glyph atlas on the GPU | Text drawn from cached glyph textures | ? | B | ? | ? | ? | ? | ? | yes | GPUI `sprite_atlas`, `rasterize_glyph` |
| Ahead-of-time compiled UI code | No interpreter or JIT at run time | B | B | B | N | ? | B | B | yes: native Rust | Qt C++ and the QML compiler (`qmlsc`, GPLv3 or commercial); GPUI Rust; Flutter AOT release builds; Electron runs JavaScript in V8; Avalonia and WinUI support Native AOT |
| Single UI thread | UI objects owned by one thread | B | B | B | B | B | B | B | yes | GPUI main thread and foreground executor; WPF `Dispatcher`; Avalonia `Dispatcher.UIThread`; WinUI `DispatcherQueue` |
| Documented minimal-app size or memory | A vendor-stated figure | N | N | N | N | N | N | N | yes: measured (about 4.84 MB per phone, debug baselines for memory) | No reference states one in the pages fetched |

### 3.18 Project and ecosystem

Cells: B means the project provides or documents it; P means third parties provide it.

| Capability | What it means | Qt | GPUI | Flutter | Electron | WPF | Avalonia | WinUI 3 | In the framework on 2026-11-15 | Note |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Stable 1.0 or later API | Semantic versioning past 1.0 | B | N | B | B | B | B | B | no: not released | GPUI 0.2.2; README: pre-1.0, breaking changes common |
| Open-source licence | Source available under an open licence | B | B | B | B | B | B | ? | yes: `MIT OR Apache-2.0` planned (D-OSS-01) | Qt LGPLv3 and GPLv3; GPUI Apache-2.0; Flutter BSD-3-Clause; Electron MIT; WPF MIT (`dotnet/wpf`); Avalonia MIT |
| Commercial licence or paid tier | A paid licence from the vendor | B | N | N | N | N | B | N | no | Qt commercial licence; Avalonia Pro (paid components) |
| Long-term support releases | Versions supported for years | ? | N | N | N | B | ? | B | no | WPF follows .NET LTS (.NET 10 to 2028-11-14); Windows App SDK Current and Maintenance releases |
| Documented release cadence | A published schedule | ? | N | ? | B | B | ? | B | no | Electron: a major every 8 weeks, latest three supported; .NET yearly in November; Windows App SDK stable at most every six months |
| Vendor support contracts | Paid support from the maker | B | N | N | N | B | B | B | no | Qt Group; Microsoft support; Avalonia commercial support |
| Third-party component vendors | Commercial control suites | P | P | P | P | P | P | P | no | Qt: KDAB (KDDockWidgets); GPUI: gpui-kit (community); Flutter: Syncfusion; Electron: web grid vendors; WPF: Telerik, DevExpress, Syncfusion; Avalonia: Actipro; WinUI: Syncfusion, Telerik |
| Notable applications named by the project | Products the project itself cites | ? | B | B | ? | ? | ? | ? | partial: the gallery | GPUI: Zed; Flutter desktop docs name Wonderous, Flokk, Photo Search |

## 4. What "batteries-included" means on desktop

Computed by a script from the tables in section 3 (348 rows). B counts only B cells; P, OS, OS (web), N and ? do not count.

### 4.1 The baseline: built in by at least five of the seven

152 of 348 capabilities are built in by five or more references. This is the set a desktop widget kit is expected to ship. Where Electron's cell is OS (web), the web platform supplies the capability to Electron apps although Electron does not count toward the five.

- **Windows and application shell** (18): Top-level window; Multiple windows; Owned windows; Modal windows; Minimise, maximise, restore; Full screen; Custom title bar; Frameless windows; Transparent windows; Per-monitor DPI; Mixed-DPI moves; Monitor list and placement; Always on top; Open documents from the file manager; Open and save dialogs; Message boxes; Application lifecycle events; Close request with veto.
- **Menus and commands** (9): Menu bar inside the window; macOS global menu; Context menus; Check and radio menu items; Keyboard shortcuts and accelerators; Platform-standard shortcuts; Command or action system; Standard edit commands; Access keys in menus.
- **Layout and panels** (10): Stack layout; Grid layout; Wrap layout; Absolute positioning; Floating tool windows; Tabbed documents; Scroll area; Responsive layout; DPI-independent units; Custom layout containers.
- **Input** (21): Mouse buttons; Hover, enter, leave; System cursors; Mouse wheel; Trackpad pinch; Touch on desktop; Multi-touch; Pen and tablet; Keyboard focus; Tab order; Arrow-key navigation in groups; Focus visuals for keyboard users; Keyboard layout awareness; IME on Windows; IME candidate window placement; Drag and drop inside the app; Drop from other apps and the file manager; Drag out to other apps; Clipboard text; Mouse text selection; Keyboard scrolling.
- **The widget kit, basic** (23): Label; Push button; Toggle button; Check box; Tri-state check box; Radio button; Slider; Text field; Multi-line text area; Password field; Combo box; List box; Date picker; Calendar; Progress bar; Busy indicator; Expander; Tabs; Tooltip; Separator; Scroll bar; Image control; Icon control.
- **The widget kit, data and structure** (4): Virtualised list; Variable-height virtualised rows; Grid or icon view; Tree view.
- **Dialogs and overlays** (6): Modal dialog; Modeless dialog; Popovers and flyouts; Overlay layer; Light dismiss; Default and cancel buttons.
- **Text and documents** (10): Rich text display; Text shaping; Bidirectional text; Font fallback; Font selection; App-bundled fonts; OpenType features; Colour emoji; Line breaking; Undo in text fields.
- **Graphics and media** (11): 2D paths; Gradients; Rotate and scale transforms; Clipping; Custom painting; Raster images; Animations and transitions; Spring animations; Blur; Drop shadows; GPU surface embedding.
- **Theming and look** (2): One look on every OS; Light and dark from the system.
- **Accessibility** (5): Windows UI Automation; Names and roles for custom controls; Accessibility actions; Accessible lists, tables and trees; Keyboard-only operation.
- **Internationalisation** (3): Translation system and tools; Right-to-left mirroring; System locale and languages.
- **Application services** (9): File system access; File watching; HTTP client; WebSocket; Background work and UI-thread hand-off; Async integrated with the event loop; Timers; Inter-process communication; Child processes.
- **Platform integration** (3): Native API access; Open URLs and files with the default app; Network status.
- **Packaging and distribution** (2): Self-contained deployment; ARM64 builds.
- **Tooling and developer experience** (7): Hot reload; UI inspector; Performance profiler; Debug overlay; Project templates and CLI; IDE support; Documentation and samples.
- **Performance model** (7): GPU-accelerated rendering; Metal on macOS; Direct3D on Windows; OpenGL; Retained element tree; Ahead-of-time compiled UI code; Single UI thread.
- **Project and ecosystem** (2): Stable 1.0 or later API; Open-source licence.

### 4.2 Specialities: built in by only one or two

94 capabilities. The framework or frameworks that build each in are in brackets. Some rows land here because the other cells are **?**, not N; this is most visible in the performance model, where few vendors document the fact.

- **Windows and application shell** (5): Taskbar progress (Electron, WPF); Single instance (Electron, WinUI 3); Colour dialog (Qt); Font dialog (Qt); Splash screen (Qt, WPF).
- **Menus and commands** (1): Ribbon (WPF).
- **Layout and panels** (6): Form layout (Qt); Dock panel (WPF, Avalonia); Docking (Qt); Tear-off tabs (WinUI 3); MDI (Qt); Baseline alignment (Qt, Flutter).
- **Input** (1): IME on Linux (Qt).
- **The widget kit, basic** (9): Range slider (Qt, Flutter); Masked input (Qt, Avalonia); Segmented control (Flutter, WinUI 3); Status bar (Qt, WPF); Badge (Flutter, WinUI 3); Info bar (Flutter, WinUI 3); Rating (WinUI 3); Tags or chips (Flutter); Avatar (Flutter, WinUI 3).
- **The widget kit, data and structure** (8): Resizable columns (Qt, WPF); Reorderable columns (Qt, WPF); Frozen columns and rows (WPF); Cell editing (Qt, WPF); Row grouping (WPF); Tree table (Qt); Filtering and sorting proxies (Qt, WPF); Breadcrumb (WinUI 3).
- **Dialogs and overlays** (6): Sheets (macOS) (Qt, Electron); Toasts and in-app notifications (Flutter, Avalonia); Teaching tips (WinUI 3); Wizard (Qt, Flutter); Dialog button order per platform (Qt, Electron); Input dialog (Qt).
- **Text and documents** (9): Syntax highlighting (Qt, GPUI); Markdown rendering (Qt); HTML rendering (Qt); Variable font axes (Qt, Flutter); Find in text (Qt, Electron); Undo and redo framework (Qt, Flutter); Print preview (Qt, WPF); PDF output (Qt, Electron); PDF viewing (Qt).
- **Graphics and media** (3): Charts (Qt); 3D content (Qt, WPF); Camera (Qt).
- **Theming and look** (4): Stylesheets (Qt, Avalonia); Material design kit (Qt, Flutter); macOS look kit (Qt); Density or compact mode (Flutter, Avalonia).
- **Accessibility** (4): macOS accessibility (Qt, GPUI); OS text size (WinUI 3); Reduced motion (Flutter); Accessibility checks in tests (Flutter).
- **Internationalisation** (2): Plurals (Qt, Flutter); Locale switch at run time (Qt, Flutter).
- **Application services** (6): Settings storage (Qt); Local database (Qt); OS credential storage (GPUI, Electron); Crash reporting (Electron); Logging (Qt, Flutter); Scripting (Qt, Electron).
- **Platform integration** (13): Reveal in file manager (GPUI, Electron); Share (Electron); OS search indexing (WinUI 3); OS widgets (WinUI 3); Touch Bar (Electron); Prevent sleep (GPUI, Electron); Bluetooth (Qt); USB and serial (Qt); Global hotkeys (Electron); Autostart at login (Electron); Push notifications (Electron, WinUI 3); In-app purchase (Electron); Biometric prompt (Electron).
- **Packaging and distribution** (9): MSIX (WPF, WinUI 3); MSI (Electron); macOS PKG (Electron); deb and rpm (Electron); Flatpak (Electron); Snap (Flutter, Electron); Code signing and notarisation (Qt, Electron); Delta updates (Electron); Sandboxing (Electron).
- **Tooling and developer experience** (1): Out-of-process UI automation (Flutter).
- **Performance model** (4): Software rendering (Qt, Avalonia); Render thread (Qt, Electron); Frame scheduling on vsync (GPUI); Glyph atlas on the GPU (GPUI).
- **Project and ecosystem** (3): Commercial licence or paid tier (Qt, Avalonia); Long-term support releases (WPF, WinUI 3); Notable applications named by the project (GPUI, Flutter).

### 4.3 Built in by none

7 capabilities that every reference leaves to packages, the OS, the web platform, or nobody (or where no B cell could be confirmed: the two "no frames at rest" and "minimal-app size" rows are here because no vendor documents them).

- **Menus and commands** (1): Command palette.
- **The widget kit, data and structure** (1): Property grid.
- **Text and documents** (1): Code editor component.
- **Packaging and distribution** (1): AppImage.
- **Performance model** (2): No frames at rest; Documented minimal-app size or memory.
- **Project and ecosystem** (1): Third-party component vendors.

### 4.4 Counts per reference

| Reference | B | P | OS or OS (web) | N | ? |
| --- | --- | --- | --- | --- | --- |
| Qt | 280 | 11 | 1 | 38 | 18 |
| GPUI | 127 | 71 | 2 | 83 | 65 |
| Flutter | 179 | 77 | 2 | 52 | 38 |
| Electron | 115 | 30 | 140 | 55 | 8 |
| WPF | 208 | 22 | 13 | 84 | 21 |
| Avalonia | 203 | 27 | 2 | 49 | 67 |
| WinUI 3 | 216 | 13 | 31 | 55 | 33 |

Across all cells: 1328 B, 251 P, 52 OS, 139 OS (web), 416 N, 250 ?.

## 5. What the references do that a phone framework has no concept of

Observations from the tables, for the later desktop parity map; not a plan. Each item is a concept a phone framework, this one included, has no model for today, and which the core would need before a desktop widget kit could exist on top of it.

1. **Several top-level windows per app**, with owners, modality between windows, tool windows, and state (minimise, maximise, full screen) driven from code (3.1). Today one `App` draws into one activity window.
2. **Window chrome as app content**: custom title bars, frameless windows, transparency and backdrop materials (3.1).
3. **Screens as a list**: several monitors, per-monitor scale changes while a window moves, placement on a chosen monitor (3.1).
4. **Application-level OS integration**: tray icons, dock and taskbar badges, menus and progress, jump lists, file-open and URL activation, single instance (3.1, 3.14).
5. **Menus as a system**: a menu bar inside the window, the macOS global menu with OS roles, context menus opened by a right click, submenus, checked items (3.2).
6. **Commands**: one action object with enabled and checked state, shared by menus, toolbars and app-defined keyboard shortcuts with platform-standard modifiers (3.2, 3.4).
7. **A mouse as a first-class pointer**: hover, enter and leave, cursor shapes, right and middle buttons, wheel and precise trackpad scrolling, trackpad pinch, pointer capture (3.4). Today a mouse click acts as a touch.
8. **Keyboard-first navigation**: tab order, arrow navigation in groups, access keys, focus visuals only after keyboard use (3.4).
9. **Data between apps**: drag and drop with other apps and the file manager, rich and file clipboard formats, the Linux primary selection (3.4).
10. **Dense data controls**: tables with sortable, resizable, reorderable and frozen columns, cell editing and row virtualisation, tree views with lazy loading, tree tables, selection models, model/view separation (3.6).
11. **Workspace layout**: splitters, docking and floating tool panels, tabbed documents, tear-off tabs, MDI (3.3).
12. **Desktop dialogs**: modeless dialogs, macOS sheets, native file and folder pickers, platform button order, default and cancel buttons (3.1, 3.7).
13. **Hover-only UI**: tooltips, status bars, toolbars with overflow (3.5, 3.2).
14. **Documents**: rich text editing, an app-wide undo stack, find, printing and print preview, PDF output (3.8).
15. **Native look options**: native-style controls per OS, system accent colour, high contrast, density (3.10).
16. **Desktop screen-reader bridges**: UI Automation, macOS accessibility, AT-SPI; the AccessKit tree here is platform-neutral, the adapters are not built (3.11).
17. **Desktop distribution**: installers per OS (MSIX, MSI, DMG, PKG, AppImage, deb, rpm, Flatpak, Snap), signing and notarisation, store submission, auto-update and delta updates (3.15).
18. **Desktop tooling**: a UI inspector, live preview or hot reload, out-of-process UI automation (3.16).

## 6. How this document will be used

The desktop parity map (roadmap item R-DESK-5, written before the first desktop work) takes these rows and adds this framework's status and plan per row, as [`flutter-parity.md`](flutter-parity.md) does for phones. Until that map exists, nothing on this page is a commitment, a status or a priority. The order of desktop work is in [`roadmap.md`](roadmap.md) (track G: R-DESK-5, then R-DESK-1 desktop input, R-DESK-2 the macOS host, R-DESK-3 Windows and Linux hosts, R-DESK-4 desktop screen-reader adapters). The decisions behind it are in [`decisions.md`](decisions.md): D-SCOPE-13 (Flutter is the phone reference; desktop is measured against desktop frameworks), D-DESKTOP-01 (macOS first, then Windows and Linux, after iOS), D-DESKTOP-02 (desktop input designed in from day one) and D-DESKTOP-03 (the desktop HTTP transport).

When the map is written, recheck every **?** cell and every version in section 2: all were checked on 2026-11-15 and will age.

## 7. Sources

All pages and files were fetched on 2026-11-15.

**Qt**
- https://doc.qt.io/qt-6/ (version 6.12, module list)
- https://doc.qt.io/qt-6/widget-classes.html (Qt Widgets classes by group)
- https://doc.qt.io/qt-6/qtquickcontrols-index.html (Qt Quick Controls types, 6.12.0)
- https://doc.qt.io/qt-6/qtquickcontrols-styles.html (styles)
- https://doc.qt.io/qt-6/qtmodules.html (add-on modules)
- https://doc.qt.io/qt-6/licensing.html (licences, GPLv3-only modules)
- https://doc.qt.io/qt-6/qtquick-visualcanvas-scenegraph-renderer.html (RHI backends, render thread)
- https://doc.qt.io/qt-6/accessible.html and https://doc.qt.io/qt-6/accessible-qwidget.html (accessibility)
- Search results on doc.qt.io for the platform accessibility backends (UI Automation, Apple accessibility, AT-SPI), including https://doc.qt.io/qt-6/qaccessible.html, https://doc.qt.io/qt-6/whatsnew611.html, https://doc.qt.io/qt-6/whatsnew612.html

**GPUI**
- https://github.com/zed-industries/zed/tree/main/crates/gpui (README)
- https://github.com/zed-industries/zed/tree/main/crates/gpui/examples (example list)
- `crates/gpui/Cargo.toml`, `crates/gpui/src/platform.rs`, `src/interactive.rs`, `src/gestures.rs`, `src/_accessibility.rs`, `src/hot_reload.rs`, `src/inspector.rs`, `examples/a11y.rs`, `examples/data_table.rs` on `main`
- `crates/gpui_windows/Cargo.toml`, `crates/gpui_linux/Cargo.toml`, `crates/gpui_wgpu/Cargo.toml`, `crates/gpui_macos/Cargo.toml` on `main`; the repository's `crates/` listing
- https://docs.rs/gpui/latest/gpui/ (crate 0.2.2, 2026-10-16)
- https://www.gpui.rs/
- gpui-kit: https://github.com/longbridge/gpui-component (now `longbridge/gpui-kit`) and its `crates/component/src`, `crates/base/src` listings

**Flutter**
- https://docs.flutter.dev/platform-integration/desktop
- https://docs.flutter.dev/release/release-notes (3.50.0)
- https://docs.flutter.dev/reference/supported-platforms
- https://docs.flutter.dev/ui/adaptive-responsive/input
- https://api.flutter.dev/flutter/widgets/PlatformMenuBar-class.html
- https://docs.flutter.dev/ui/accessibility and https://docs.flutter.dev/ui/accessibility/assistive-technologies
- Web search on the multi-window API status (secondary sources only; the cell says P because stable 3.50 exposes no public API)
- Phone-side Flutter facts are those of [`flutter-parity.md`](flutter-parity.md) §7

**Electron**
- https://releases.electronjs.org/ (45.3.3, Chromium 156, Node.js 24.22.3)
- https://www.electronjs.org/docs/latest/api/app
- https://www.electronjs.org/docs/latest/api/browser-window
- https://www.electronjs.org/docs/latest/tutorial/window-state-persistence
- https://www.electronjs.org/docs/latest/tutorial/electron-timelines
- https://www.electronjs.org/docs/latest/
- The `docs/api` and `docs/tutorial` listings of https://github.com/electron/electron (module and guide names)

**WPF**
- https://learn.microsoft.com/en-us/dotnet/desktop/wpf/controls/controls-by-category
- https://learn.microsoft.com/en-us/dotnet/desktop/wpf/overview/
- https://dotnet.microsoft.com/en-us/platform/support/policy/dotnet-core (.NET versions)

**Avalonia UI**
- https://docs.avaloniaui.net/controls and https://docs.avaloniaui.net/docs/reference/controls/ (controls, Avalonia Pro tags)
- https://docs.avaloniaui.net/docs/overview/supported-platforms
- https://github.com/AvaloniaUI/Avalonia/releases (12.1.6)
- The `src/` and `src/Avalonia.Controls/` listings of https://github.com/AvaloniaUI/Avalonia
- Web search on Avalonia Accelerate and Avalonia Pro components (secondary sources)

**WinUI 3**
- https://learn.microsoft.com/en-us/windows/apps/design/controls/ (controls index)
- https://learn.microsoft.com/en-us/windows/apps/windows-app-sdk/stable-channel (release channels, 2.6.5)
- https://learn.microsoft.com/en-us/windows/apps/windows-app-sdk/windowing/windowing-overview (AppWindow, presenters, modal windows)

**This framework**
- [`flutter-parity.md`](flutter-parity.md), [`architecture.md`](architecture.md), [`roadmap.md`](roadmap.md), [`decisions.md`](decisions.md), `reference/*.md`, `public-api/*.txt`

**Names from general knowledge.** Where a note names a class, control or package that is not on a page listed above (for example `QUndoStack`, `QPrinter`, `QSystemTrayIcon`, `WindowChrome`, the WinUI `TabView` tear-out event, and package names on pub.dev, npm and NuGet), the name comes from general knowledge of that framework's API, not from a page fetched for this document. Recheck those cells when the parity map is written.

### "?" cells per framework

| Reference | ? cells | of rows |
| --- | --- | --- |
| Qt | 18 | 348 |
| GPUI | 65 | 348 |
| Flutter | 38 | 348 |
| Electron | 8 | 348 |
| WPF | 21 | 348 |
| Avalonia | 67 | 348 |
| WinUI 3 | 33 | 348 |
| **All** | **250** | **2436 cells** |
