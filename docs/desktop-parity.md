# Parity with desktop frameworks: the desktop map

Date: 2026-12-11. The code was checked at commit `10d807f7` of the repository: `docs/public-api/*.txt` and the crates as committed there. The documents were read as they stood on 2026-12-11. The reference cells of [`desktop-capabilities.md`](desktop-capabilities.md) are as of 2026-11-15 and were not checked again for this map.

This is roadmap item R-DESK-5: the desktop parity map that [D-SCOPE-13](decisions.md#d-scope-13) asks for before the first desktop work. It takes the 348 rows of [`desktop-capabilities.md`](desktop-capabilities.md) section 3, in the same 18 areas, the same order and with the same capability names, and adds this framework's status, where the work belongs, which desktop OS it concerns, and the evidence. It does what [`flutter-parity.md`](flutter-parity.md) does for phones. What the references build is not copied here: the B column counts how many of the seven references (Qt, GPUI, Flutter, Electron, WPF, Avalonia UI, WinUI 3) build the capability in, and the capabilities page has the cells and the class names.

**Why now.** On 2026-12-11 the maintainer started the Windows and Linux desktop hosts (R-DESK-3) beside the 0.1.0 release, before iOS and macOS ([D-DESKTOP-04](decisions.md#d-desktop-04)). The next document after this map is the spec for those two hosts. Section 6 lists the rows that spec takes as its scope and the questions each raises.

## 1. How to read this

### Status words

The words of [`flutter-parity.md`](flutter-parity.md) §1, with one rule added for desktop:

| Status | Meaning |
| --- | --- |
| **Done** | In the code, with tests, on the platforms the row concerns. The first check (2026-12-11) had Android and the Apple host for iPhone and Mac Catalyst alone. |
| **Partial** | Some of it is in the code. The row says what is missing. |
| **Planned** | Named in the roadmap, a spec, a decision or the backlog. The row cites the item. "Planned" says nothing about when, unless the cited item does. Proposed roadmap items count as named. |
| **Not planned** | Either decided against (the row cites the decision), or no document mentions it ("no document mentions it"). |
| **Not applicable** | A concept this design replaces. The row says with what. |

**The desktop rule.** The Windows and Linux hosts (`framebind-windows`, `framebind-linux`) are in the code and lack accessibility: [`status.md`](status.md), "Platforms", says what each has. The map was written before them, so a W/L row whose note names neither is as of 2026-12-11. A row marked **W/L** in the Host column needs something of the platform that only a Windows or Linux host can give (a window, input, the IME, the clipboard, an accessibility adapter, fonts, DPI, monitors, packaging and the like), so it belongs to the scope of the host spec. Such a row is at most Partial until both hosts carry it, even where the platform-neutral half is built and tested and an existing host already feeds it; its note says what exists and what the host must wire. A row with no W/L mark is judged on the code alone: a platform-neutral piece that is tested on Android or Apple is Done, and runs on a desktop host that drives `App` as the host contract asks.

### The other columns

| Column | Meaning |
| --- | --- |
| **B** | How many of the seven references build the capability in (B cells in [`desktop-capabilities.md`](desktop-capabilities.md) section 3, as of 2026-11-15). 5 or more is the baseline of its section 4.1. |
| **Where** | Where the work belongs: core (`framebind-core`, `framebind-layout`, `framebind-text`, `framebind-render`), widgets (`framebind-widgets`), a look package (`framebind-look-glass` and future ones), the shared host (`framebind-host`), a platform host (Windows, Linux, macOS), a plugin or package, the app, tooling, or the project (licence, releases, support). Where a row could go to the host or to a plugin, it says "host or plugin" and section 6 lists it as a question. These placements are this map's reading, for the maintainer to confirm, not decisions. |
| **OS** | The desktop OS the capability concerns: all, Windows, Linux, macOS, or a pair. |
| **Host** | **W/L**: the row belongs to the scope of the Windows and Linux host spec (section 6), which decides for each whether its first version covers it. **macOS host**: it belongs to the macOS host (R-DESK-2) and is not part of the Windows and Linux scope. **no**: no host work, or "host or plugin" still open. A macOS-only row that is not host work (the macOS look kit, a look package) is **no**. |
| **Evidence and plan** | A crate path, a public name from `docs/public-api/*.txt`, a roadmap item or a decision. |

### Short names for the documents cited

| Short name | Document and place |
| --- | --- |
| R-… | An item of [`roadmap.md`](roadmap.md) (R-CORE, R-OFF, R-DX, R-PKG, R-OSS, R-IOS, R-DESK) |
| D-… | An entry in [`decisions.md`](decisions.md) |
| HC §n | [`host-contract.md`](host-contract.md) section n |
| Surface port | Part of the first public release plan (`2026-12-11-first-public-release`): R-OSS-3 part 1, the Android surface constructor moved out of `VulkanBackend` behind a per-platform surface port, the base of the desktop surfaces (D-DESKTOP-04). Built on 2026-12-11 ([D-RENDER-26](decisions.md#d-render-26): `VulkanBackend::new` with the `PlatformSurface` port), not run on a device |
| Font crates move | The move to new font crates in the same release (`2026-12-11-font-crates-move`; R-OSS-4) |
| Phone map | [`flutter-parity.md`](flutter-parity.md) |

### Security duties

The 348 rows have no security area: the references do not list security defaults as desktop capabilities. A Windows or Linux host still carries every security duty of HC §13 and §14 (the masked frame and wipe on moving to the background, screenshot and switcher protection as far as the platform allows, the page lock for secret buffers, the clipboard's sensitive copy with expiry, secure entry for secrets, no user text in logs). Section 6 names them for the host spec; this map has no rows for them.

### Rows the phone map defers here

[`flutter-parity.md`](flutter-parity.md) marks 18 rows "desktop: deferred to the desktop parity map" or "desktop part: deferred". They are measured here through the matching rows of section 3, among them: mouse hover and cursors (Hover, enter, leave; System cursors), mouse buttons and right click (Mouse buttons), the wheel and trackpad (Mouse wheel; Precise trackpad scrolling), keyboard shortcuts (Keyboard shortcuts and accelerators), `DataTable` and `PaginatedDataTable` (Table or data grid; Pagination), drag and drop between windows (Drop from other apps and the file manager; Drag out to other apps), and multiple windows (Multiple windows).

## 2. Summary by area

Counted by a script from section 3 on 2026-12-11, and again on 2026-12-26. "W/L" counts the rows the Windows and Linux hosts must provide; "macOS host" the rows that belong to R-DESK-2. Counted again on 2026-12-26 after the new list widgets: Variable-height virtualised rows from Planned to Done, Grid or icon view from Partial to Done, Grid layout from Planned to Partial. No other row was checked that day.

| Area | Capabilities | Done | Partial | Planned | Not planned | Not applicable | W/L | macOS host |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Windows and application shell | 32 | 0 | 10 | 2 | 20 | 0 | 22 | 1 |
| Menus and commands | 14 | 1 | 6 | 0 | 7 | 0 | 1 | 2 |
| Layout and panels | 22 | 8 | 5 | 1 | 7 | 1 | 2 | 0 |
| Input | 31 | 3 | 16 | 3 | 9 | 0 | 21 | 1 |
| The widget kit, basic | 43 | 15 | 5 | 15 | 8 | 0 | 0 | 0 |
| The widget kit, data and structure | 24 | 3 | 4 | 3 | 14 | 0 | 0 | 0 |
| Dialogs and overlays | 13 | 4 | 3 | 1 | 5 | 0 | 1 | 1 |
| Text and documents | 25 | 2 | 5 | 3 | 15 | 0 | 1 | 0 |
| Graphics and media | 23 | 4 | 4 | 11 | 4 | 0 | 3 | 0 |
| Theming and look | 13 | 2 | 5 | 1 | 5 | 0 | 3 | 0 |
| Accessibility | 12 | 3 | 7 | 2 | 0 | 0 | 4 | 1 |
| Internationalisation | 9 | 0 | 2 | 5 | 2 | 0 | 1 | 0 |
| Application services | 17 | 5 | 0 | 2 | 10 | 0 | 0 | 0 |
| Platform integration | 19 | 2 | 1 | 5 | 11 | 0 | 1 | 1 |
| Packaging and distribution | 16 | 0 | 4 | 0 | 12 | 0 | 12 | 3 |
| Tooling and developer experience | 13 | 2 | 3 | 5 | 2 | 1 | 0 | 0 |
| Performance model | 14 | 8 | 3 | 2 | 1 | 0 | 3 | 1 |
| Project and ecosystem | 8 | 1 | 1 | 1 | 5 | 0 | 0 | 0 |
| **Total** | **348** | **63** | **84** | **62** | **137** | **2** | **75** | **11** |

Of the 348 rows, 63 are Done, 84 Partial, 62 Planned, 137 Not planned and 2 Not applicable. Of the 152 baseline rows (B of 5 or more), 47 are Done, 48 Partial, 29 Planned, 28 Not planned and 0 Not applicable. 75 rows are marked for the Windows and Linux hosts and 11 for the macOS host. These are counts of rows, not of effort.

## 3. The map

### 3.1 Windows and application shell

Today one `App` draws into one window: an activity window on Android, a `UIWindowScene` window on iPhone and Mac Catalyst. The window itself, its state and its chrome belong to the platform host.

| Capability | B | Status | Where | OS | Host | Evidence and plan |
| --- | --- | --- | --- | --- | --- | --- |
| Top-level window | 7 | **Partial** | platform host, shared host | all | W/L | The surface slot and render thread in `framebind-host` (`surface`, `render_thread`) are platform-neutral; Mac Catalyst shows the gallery in a resizable Mac window. No Windows or Linux window: R-DESK-3, D-DESKTOP-04; one surface per window, HC §2 |
| Multiple windows | 6 | **Partial** | core, platform host | all | W/L | A second `App` inside the first works (D-DESKTOP-02, 2d-3); no host opens several windows. Roadmap §6.7 leaves multiple windows to this map and the desktop specs |
| Owned windows | 5 | **Not planned** | platform host | all | W/L | No document mentions it; needs multiple windows first |
| Modal windows | 5 | **Partial** | widgets, platform host | all | W/L | `dialog` is a modal inside the window with a focus trap (`Semantics.modal`); no separate modal window |
| Minimise, maximise, restore | 6 | **Not planned** | platform host | all | W/L | No app-facing API; the system frame does it on Mac Catalyst. No document mentions app control of window state |
| Full screen | 5 | **Not planned** | platform host | all | W/L | No document mentions it |
| Window size and position persistence | 3 | **Not planned** | platform host, app | all | W/L | No document mentions it; the host reads and sets the geometry, the app stores it |
| Custom title bar | 6 | **Not planned** | platform host, widgets | all | W/L | `Env::safe_area` carries the Mac Catalyst title bar's inset (`framebind_host_insets`), so content sits below it; nothing draws into the title bar. No document mentions it |
| Frameless windows | 6 | **Not planned** | platform host | all | W/L | No document mentions it |
| Transparent windows | 5 | **Not planned** | platform host, core | all | W/L | The page colour fills the surface (`framebind_host_page_color`); no document mentions a transparent window |
| Backdrop materials | 4 | **Not planned** | platform host, look package | Windows, macOS | W/L | The widgets draw `framebind-look-glass`'s `GlassTokens` as `Visual::glass`; the renderer's own glass is drawn on Metal and on Vulkan (R-IOS-12). No document mentions OS backdrops (Mica, Acrylic, vibrancy) |
| Per-monitor DPI | 7 | **Partial** | shared host, platform host | all | W/L | `Env::scale` from `App::set_viewport`; Android and Apple send the window's scale (`framebind_host_config`). Windows and Linux per-monitor scale: R-DESK-3 |
| Mixed-DPI moves | 5 | **Partial** | platform host | all | W/L | A new scale through `App::set_viewport` lays the tree out again; whether Mac Catalyst sends one on a move between monitors of different scale was not checked |
| Monitor list and placement | 5 | **Not planned** | platform host | all | W/L | No document mentions it |
| Always on top | 5 | **Not planned** | platform host | all | W/L | No document mentions it |
| Taskbar or dock badge | 3 | **Not planned** | host or plugin | all | no | No document mentions it |
| Taskbar progress | 2 | **Not planned** | host or plugin | Windows, macOS | no | No document mentions it |
| Jump lists (Windows) | 3 | **Not planned** | host or plugin | Windows | no | No document mentions it |
| Dock menu (macOS) | 4 | **Not planned** | macOS host | macOS | macOS host | No document mentions it |
| System tray or menu-bar extra | 3 | **Not planned** | host or plugin | all | no | No document mentions it |
| System notifications | 4 | **Partial** | plugin | all | no | Android: the Live Updates plugin (`framebind-plugin-live-update`) posts a platform notification. On the desktop it shows a live status only: a notification on the Mac (`framebind-plugin-live-update-apple`) and, through the desktop portal, on Linux, and on Windows an icon in the notification area with the taskbar's progress, no toast (`framebind-plugin-live-update-desktop`). R-OFF-3 plans local notifications on phones. No general desktop notification |
| Single instance | 2 | **Not planned** | platform host | all | W/L | No document mentions it |
| Open documents from the file manager | 5 | **Planned** | core, platform host | all | W/L | R-CORE-19's incoming-intent hook is the phone form; no document names file activation on desktop |
| Custom URL schemes | 4 | **Planned** | package, platform host | all | W/L | R-CORE-19 (incoming-intent hook), R-OFF-17 (routing and deep links package, proposed), both for phones; scheme registration on desktop is not named |
| Open and save dialogs | 6 | **Partial** | plugin | all | no | The file picker plugin (`framebind-plugin-file-picker`, R-OFF-4) opens one file, at most 32 MiB, in the system's own dialog: `NSOpenPanel` on the Mac, the desktop portal's on Linux, the common item dialog on Windows. No save dialog, no folder and no choice of several files |
| Colour dialog | 1 | **Not planned** | plugin or package | all | no | No document mentions it |
| Font dialog | 1 | **Not planned** | plugin or package | all | no | No document mentions it |
| Message boxes | 6 | **Partial** | widgets | all | no | `dialog` with `Dialog::button` (up to three actions) inside the window; no OS message box |
| Splash screen | 2 | **Not planned** | platform host | all | W/L | No document mentions it; the page colour shows before the first frame on Apple |
| Application lifecycle events | 7 | **Partial** | core, platform host | all | W/L | `Env::foreground` from both hosts (`framebind_host_foreground` on Apple); R-CORE-26 plans inactive and hidden states. No quit or reopen event |
| Close request with veto | 6 | **Not planned** | core, platform host | all | W/L | `BuildCx::on_back` and `App::back` handle Back, not a window close. No document mentions it |
| Session end | 3 | **Partial** | platform host | all | W/L | On Windows a log-off, a shutdown or a restart closes the plugins, with a bounded wait for their platform halves (`WM_ENDSESSION`, `crates/framebind-windows/src/window/state.rs`). An app is not told and cannot refuse or save |

### 3.2 Menus and commands

| Capability | B | Status | Where | OS | Host | Evidence and plan |
| --- | --- | --- | --- | --- | --- | --- |
| Menu bar inside the window | 6 | **Not planned** | widgets | Windows, Linux | no | No menu widget; R-CORE-11 plans a menu or dropdown, not a menu bar |
| macOS global menu | 5 | **Partial** | macOS host | macOS | macOS host | The menu bar of the native Mac shell (`macOS/MainMenu.swift`): the app menu, File, Edit, View, Window, Help, enabled from Rust's answer (HC §6). Fixed: an app adds its own items in Swift, not from Rust |
| Context menus | 6 | **Partial** | widgets, core | all | no | The text field's own menu (`MenuAction` Cut, Copy, Paste, Select All; `framebind-widgets/src/field/menu.rs`); `BuildCx::on_context_key`. R-CORE-31 proposes a long-press context menu, R-CORE-4 the overlay layer it needs. A right click opens the field's menu at the pointer, and an app's element answers one with `BuildCx::on_secondary_click_at`. **Known difference:** a right click on a word selects it, as a Mac does; Windows and Linux put the caret there and select nothing. No widget switches on the platform |
| Check and radio menu items | 6 | **Not planned** | widgets | all | no | No document mentions checked menu items |
| Menu roles | 4 | **Partial** | macOS host | macOS | macOS host | The standard items of the Mac's menu bar (About, Hide, Quit, Close, Cut, Copy, Paste, Select All, Full Screen, Minimize, Zoom) act as AppKit's do; no role an app sets from Rust |
| Keyboard shortcuts and accelerators | 7 | **Done** | core | all | no | `BuildCx::on_shortcut` (a key with exact `Modifiers`, while the element is shown and not behind a modal); a desktop host delivers keys through `App::key_event` (HC §6) |
| Platform-standard shortcuts | 7 | **Partial** | core, platform host | all | W/L | Fields use Ctrl (`key_command`); the Apple host maps Command+A, C, X, V and Command+arrows to the field commands (`framebind-apple/src/keys`). `on_shortcut` takes exact modifiers: no "Ctrl or Command" modifier |
| Command or action system | 7 | **Not planned** | core | all | no | No document mentions it |
| Standard edit commands | 7 | **Partial** | core, widgets | all | no | `MenuAction` in fields (`clipboard_copy`, `clipboard_cut`, `clipboard_paste`, select all); the Mac's Edit menu and its keys run them, or an app's own shortcut of Control and the letter with no field focused; no undo (the Mac's Undo and Redo are always disabled) |
| Toolbars | 4 | **Partial** | widgets | all | no | `top_bar` with `TopBar::icon_button` (a capped number), `icon_button` in a `row`; no toolbar with overflow |
| Ribbon | 1 | **Not planned** | package | Windows | no | No document mentions it |
| Command palette | 0 | **Not planned** | package or app | all | no | No document mentions it |
| Recent files | 3 | **Not planned** | host or plugin | all | no | No document mentions it |
| Access keys in menus | 5 | **Not planned** | widgets | Windows, Linux | no | No document mentions it |

### 3.3 Layout and panels

| Capability | B | Status | Where | OS | Host | Evidence and plan |
| --- | --- | --- | --- | --- | --- | --- |
| Stack layout | 6 | **Done** | core, widgets | all | no | `row`, `column`, `LayoutStyle.direction` |
| Flexbox | 3 | **Done** | core | all | no | `framebind-layout`: `LayoutStyle` grow, shrink, basis, `Justify`, `Align`, `FlexWrap` (a flexbox subset) |
| Grid layout | 5 | **Partial** | widgets | all | no | `grid` (equal columns, each row as tall as its tallest cell) and the lazy `virtual_grid`; no spans and no columns of different widths. Was Planned until 2026-12-26 |
| Form layout | 1 | **Partial** | widgets | all | no | `labelled` (a caption above a field), `list_row`; no aligned label and field columns |
| Wrap layout | 5 | **Done** | core | all | no | `FlexWrap::Wrap` on rows; a column wrap is R-CORE-14 |
| Absolute positioning | 6 | **Done** | core | all | no | `Position::Absolute`, `LayoutStyle.inset` |
| Dock panel | 2 | **Not applicable** | core | all | no | Replaced by flexbox: a row or column with one growing child |
| Relative layout | 3 | **Not planned** | core | all | no | No document mentions it |
| Splitters | 3 | **Not planned** | widgets | all | no | `Cursor::ResizeHorizontal` and `ResizeVertical` exist; no splitter widget, no document mentions one |
| Docking | 1 | **Not planned** | package | all | no | No document mentions it |
| Floating tool windows | 5 | **Not planned** | platform host | all | W/L | Needs owned windows; no document mentions it |
| Tabbed documents | 5 | **Partial** | widgets | all | no | `tab_bar` (a bottom bar of at most `MAX_TABS`) with a screen stack per tab in the gallery; no document tab strip |
| Tear-off tabs | 1 | **Not planned** | widgets, platform host | all | W/L | Needs multiple windows; no document mentions it |
| MDI | 1 | **Not planned** | package | all | no | No document mentions it |
| Scroll area | 6 | **Done** | widgets | all | no | `scroll_view` (`ScrollView::horizontal`), with wheel and trackpad input through `BuildCx::on_scroll_input` |
| Pan and zoom container | 3 | **Not planned** | core, widgets | all | no | Only the first pointer counts (multi-touch is R-CORE-20); no document mentions a zoom container |
| Stacked pages | 4 | **Done** | widgets | all | no | `navigator` (a screen stack), `show_when` |
| Collapsible side pane | 4 | **Partial** | widgets | all | no | `sidebar` with a `SidebarPane` and `sidebar_button`: a pane of rows that hides and shows at once, and that a window under 640 dp hides and shows over the content; its width is the look's, with no divider to drag. Drawer and navigation rail in R-OFF-12 and R-OFF-18 (roadmap §4.7 row 3.7, proposed) |
| Responsive layout | 5 | **Done** | core | all | no | `Env::window_size` (built 2026-12-09, R-CORE-26), `BuildCx::frame_signal` |
| DPI-independent units | 6 | **Done** | core | all | no | Layout in dp; `Env::scale` maps to pixels |
| Custom layout containers | 6 | **Partial** | core | all | no | `framebind_layout::Measure` for leaves only; R-CORE-30 proposes a custom layout delegate |
| Baseline alignment | 2 | **Planned** | core | all | no | R-CORE-30 (proposed) |

### 3.4 Input

The platform-neutral half of desktop input is in `framebind-core` and tested: hover (`App::hover`), cursors (`App::cursor`), wheel and trackpad scrolling (`App::scroll_input`), keys (`App::key_event`) and the IME (`App::ime_edit`). The Apple host feeds them on Mac Catalyst. A Windows or Linux host must deliver each of them (HC §5 to §8).

| Capability | B | Status | Where | OS | Host | Evidence and plan |
| --- | --- | --- | --- | --- | --- | --- |
| Mouse buttons | 6 | **Planned** | core, platform host | all | W/L | `PointerKind::Mouse` is recognised and a click acts as a touch; the secondary click reaches `BuildCx::on_secondary_click_at` from the Mac and Linux hosts and the back button goes back on Linux; the rest is R-DESK-1 (D-DESKTOP-02) |
| Hover, enter, leave | 6 | **Partial** | core, widgets, platform host | all | W/L | `App::hover`, `App::hover_end`, `BuildCx::on_hover_change` (tested); the Apple host sends hover (`framebind_host_hover`, `PointerInput.swift`); Android sends hover to accessibility only. No built-in widget shows a hover state (0 widget files call `on_hover_change`) |
| System cursors | 6 | **Partial** | core, widgets, platform host | all | W/L | `Cursor` (Default, Pointer, Text, NotAllowed, ResizeHorizontal, ResizeVertical), `BuildCx::set_cursor`, `App::cursor`; the Apple host draws them (`framebind_host_cursor`). No built-in widget sets one (0 widget files call `set_cursor`) |
| Custom cursor images | 3 | **Not planned** | core, platform host | all | W/L | No document mentions it |
| Mouse wheel | 6 | **Partial** | core, platform host | all | W/L | `App::scroll_input`, `ScrollInput`, `ScrollInputPhase::Step`, `BuildCx::on_scroll_input`; `scroll_view` takes steps; the Apple host sends them (`framebind_host_scroll`). R-DESK-1 |
| Precise trackpad scrolling | 4 | **Partial** | core, platform host | all | W/L | `ScrollInputPhase::Begin`, `Update`, `End` in px, a trackpad scroll held by the view it starts on; the Apple, Linux and Windows hosts send them (Windows through DirectManipulation, not tried on a real touchpad) |
| Trackpad pinch | 5 | **Not planned** | core, platform host | all | W/L | R-CORE-20 proposes multi-touch scale for touch screens; no document mentions trackpad pinch |
| Touch on desktop | 6 | **Partial** | core, platform host | Windows, Linux | W/L | One-finger gestures (tap, double tap, long press, pan) from `PointerEvent::touch`; a Windows or Linux host must send touch points (HC §5) |
| Multi-touch | 5 | **Planned** | core | all | no | R-CORE-20 (proposed); only the first pointer counts today |
| Pen and tablet | 5 | **Partial** | core, platform host | all | W/L | The Android and Apple hosts report `PointerKind::Pen` (`framebind-apple/src/touch/mod.rs`); no handler passes the kind on (R-CORE-20); no pressure or tilt |
| Keyboard focus | 6 | **Done** | core | all | no | `Env::focus`, `FocusHandle`, `BuildCx::bind_focus_handle` |
| Tab order | 6 | **Partial** | core | all | no | Tab and Shift+Tab in tree order, confined to a shown modal; `BuildCx::set_focus_group` makes a group one stop. No custom order |
| Arrow-key navigation in groups | 5 | **Done** | core | all | no | `BuildCx::set_focus_group`: arrows move inside the group and stop at its ends |
| Focus visuals for keyboard users | 6 | **Done** | core | all | no | `Semantics.focus_ring`, `Visual::focus_ring`; the ring shows after keyboard use |
| Access keys on controls | 4 | **Not planned** | core, widgets | Windows, Linux | no | No document mentions it |
| Keyboard layout awareness | 6 | **Partial** | core, platform host | all | W/L | `Key::Char` is the layout's character; no physical key codes, no layout-change event |
| IME on Windows | 6 | **Partial** | platform host | Windows | W/L | The editing model is platform-neutral (`EditBuffer`, `ImeEdit`, `App::ime_edit`, `ImeSelection`); Android's IME and Apple's `UITextInput` (`framebind-apple/src/ime`) are built on it. Windows: R-DESK-3 |
| IME on macOS | 4 | **Partial** | macOS host | macOS | macOS host | Mac Catalyst types through `UITextInput` (`KeyInputView.swift`, `TextPositions.swift`); an AppKit text input client is R-DESK-2 |
| IME on Linux | 1 | **Partial** | platform host | Linux | W/L | As IME on Windows; Linux: R-DESK-3 |
| IME candidate window placement | 6 | **Partial** | core, platform host | all | W/L | `App::ime_rect`, `App::ime_offset_at`, `TextLayout::caret`; the Apple host gives UIKit the caret geometry |
| Dead keys and compose | 3 | **Partial** | platform host | all | W/L | Android composes dead keys (`framebind-android/src/ime`; not seen on a device); on Apple an Option letter goes to the text system |
| Drag and drop inside the app | 6 | **Planned** | package | all | no | Moved to a package on 2026-11-15 (roadmap R-CORE-20 note: drag and drop inside one app, R-OFF-12); `on_long_press_drag` gives moves only |
| Drop from other apps and the file manager | 5 | **Not planned** | platform host | all | W/L | No document mentions it |
| Drag out to other apps | 6 | **Not planned** | platform host | all | W/L | No document mentions it |
| Clipboard text | 6 | **Partial** | core, platform host | all | W/L | `clipboard_copy`, `clipboard_cut`, `clipboard_paste`, `PlatformRequest::Copy`, `Paste`, `ClearClipboard`; the Android, Apple, Linux and Windows hosts carry them out (a sensitive copy is cleared after 60 s; on GNOME it is refused, unless the app accepts what GNOME keeps). On Linux under Wayland alone. HC §8 |
| Clipboard rich formats | 4 | **Not planned** | platform host | all | W/L | No document mentions it |
| Clipboard images | 4 | **Not planned** | platform host | all | W/L | No document mentions it |
| Clipboard files | 3 | **Not planned** | platform host | all | W/L | No document mentions it |
| Primary selection (Linux) | 3 | **Not planned** | platform host | Linux | W/L | No document mentions it |
| Mouse text selection | 5 | **Partial** | widgets, core | all | no | Fields only: selection by touch with handles (`EditBuffer::select_word_at`); a mouse selects as a touch does, with no handles. Mouse buttons are R-DESK-1 |
| Keyboard scrolling | 5 | **Partial** | core, widgets | all | no | `BuildCx::on_scroll_page` serves accessibility; `Key` has Home and End but no Page Up or Page Down |

### 3.5 The widget kit, basic

`framebind-widgets` holds the redesign's basic controls since 2026-12-09 (D-SCOPE-17). Every widget meets the component contract, including the look's `Compact` density.

| Capability | B | Status | Where | OS | Host | Evidence and plan |
| --- | --- | --- | --- | --- | --- | --- |
| Label | 6 | **Done** | widgets | all | no | `text`, `caption` |
| Push button | 5 | **Done** | widgets | all | no | `button` (`ButtonVariant` Filled, Tonal, Plain, Danger), `icon_button` |
| Toggle button | 5 | **Partial** | widgets | all | no | `Button::selected`, `chip` (on or off); no toggle button with a pressed role |
| Split button | 3 | **Not planned** | widgets | all | no | No document mentions it |
| Drop-down button | 4 | **Planned** | widgets | all | no | R-CORE-11 (menu or dropdown), after R-CORE-4 |
| Hyperlink | 4 | **Not planned** | widgets | all | no | R-OFF-2 plans opening a URL; no link widget is named |
| Check box | 5 | **Planned** | widgets | all | no | R-CORE-11; the role in R-CORE-24 |
| Tri-state check box | 5 | **Not planned** | widgets | all | no | No document mentions it |
| Radio button | 5 | **Planned** | widgets | all | no | R-CORE-11; the role in R-CORE-24 |
| Switch | 4 | **Done** | widgets | all | no | `switch`, `switch_row`, `Role::Switch` |
| Slider | 5 | **Planned** | core, widgets | all | no | R-CORE-22 |
| Range slider | 2 | **Planned** | package | all | no | R-OFF-18 (proposed) |
| Spin box and numeric input | 3 | **Partial** | widgets | all | no | `InputKind::Number` (a number keyboard); no stepper buttons |
| Text field | 5 | **Done** | widgets | all | no | `text_field` |
| Multi-line text area | 5 | **Done** | widgets | all | no | `InputKind::Multiline`, `TextField::multiline` |
| Password field | 5 | **Done** | widgets | all | no | `secret_field`, masked and wiped (`InputKind::holds_secret`) |
| Masked input | 2 | **Not planned** | widgets | all | no | No document mentions it |
| Search field | 3 | **Done** | widgets | all | no | `search_field` with a clear button |
| Combo box | 5 | **Planned** | widgets | all | no | R-CORE-11 (menu or dropdown) |
| Editable combo box | 4 | **Not planned** | widgets | all | no | No document mentions it |
| Auto-complete | 4 | **Planned** | package | all | no | R-OFF-18 (proposed) |
| List box | 5 | **Partial** | widgets | all | no | `virtual_list`, `list_row`; no selection model, no list-box role (R-CORE-24) |
| Date picker | 5 | **Planned** | package | all | no | R-OFF-6 |
| Time picker | 4 | **Planned** | package | all | no | R-OFF-6 |
| Calendar | 5 | **Planned** | package | all | no | R-OFF-6 (date and time pickers); a month view is not named apart from it |
| Colour picker | 3 | **Not planned** | package | all | no | No document mentions it |
| Progress bar | 5 | **Done** | widgets | all | no | `progress_bar` |
| Busy indicator | 5 | **Done** | widgets | all | no | `spinner` (stepped, 8 frames a second) |
| Group box | 3 | **Partial** | widgets | all | no | `list_section` (a labelled group of rows), `card`; no framed group of arbitrary controls |
| Expander | 5 | **Planned** | package | all | no | R-OFF-12 (an expansion tile, proposed), with R-CORE-24's expanded state |
| Tabs | 5 | **Partial** | widgets | all | no | `tab_bar` (a bottom bar), `segmented`; R-CORE-11 names tabs; the tab role is R-CORE-24 |
| Segmented control | 2 | **Done** | widgets | all | no | `segmented`, `segment` |
| Tooltip | 6 | **Planned** | package | all | no | R-OFF-18 (proposed); needs hover in widgets and R-CORE-4 |
| Status bar | 2 | **Not planned** | widgets | all | no | No document mentions it |
| Separator | 5 | **Done** | widgets | all | no | `divider` |
| Scroll bar | 5 | **Planned** | widgets | all | no | R-CORE-31 proposes a scroll indicator; a draggable thumb is not named |
| Badge | 2 | **Planned** | package | all | no | R-OFF-12 (a badge, tier 2, proposed) |
| Info bar | 2 | **Done** | widgets | all | no | `notice` with `NoticeTone` Info and Danger and `Notice::button` |
| Rating | 1 | **Not planned** | package | all | no | No document mentions it |
| Tags or chips | 1 | **Done** | widgets | all | no | `chip`, `chip_row` |
| Avatar | 2 | **Done** | widgets | all | no | `avatar` (initials, a check while selected); photos wait on R-CORE-12 |
| Image control | 6 | **Planned** | core, widgets | all | no | R-CORE-12 (tier 1) |
| Icon control | 5 | **Done** | widgets | all | no | `icon`, `icon_button`, `BuildCx::icon` |

### 3.6 The widget kit, data and structure

| Capability | B | Status | Where | OS | Host | Evidence and plan |
| --- | --- | --- | --- | --- | --- | --- |
| Virtualised list | 6 | **Done** | widgets | all | no | `virtual_list` (rows of one height, measured with 10,000 rows; or rows as tall as their content) |
| Variable-height virtualised rows | 6 | **Done** | widgets | all | no | `VirtualList::measured` (R-CORE-14); not measured. Was Planned until 2026-12-26 |
| Grid or icon view | 5 | **Done** | widgets | all | no | `virtual_grid`: tiles in a fixed number of columns or as many as fit, built near the viewport only; the arrows move by row and column; not measured. Was Partial until 2026-12-26 |
| Tree view | 5 | **Not planned** | widgets or package | all | no | No document mentions it |
| Lazy tree loading | 3 | **Not planned** | widgets or package | all | no | No document mentions it |
| Table or data grid | 4 | **Planned** | package | all | no | R-OFF-18 names a table (proposed) |
| Sortable columns | 3 | **Not planned** | package | all | no | No document mentions it |
| Resizable columns | 2 | **Not planned** | package | all | no | No document mentions it |
| Reorderable columns | 2 | **Not planned** | package | all | no | No document mentions it |
| Frozen columns and rows | 1 | **Not planned** | package | all | no | No document mentions it |
| Cell editing | 2 | **Not planned** | package | all | no | No document mentions it |
| Row virtualisation for large tables | 3 | **Partial** | widgets | all | no | `virtual_list` builds only the rows in view (10,000 rows measured); no columns |
| Row grouping | 1 | **Not planned** | package | all | no | No document mentions it for tables |
| Tree table | 1 | **Not planned** | package | all | no | No document mentions it |
| Property grid | 0 | **Not planned** | package | all | no | No document mentions it |
| Model/view separation | 4 | **Partial** | widgets | all | no | `virtual_list(len, row)` builds rows from a length and a builder; no model interface |
| Data binding | 4 | **Partial** | core | all | no | Signals with `BuildCx::bind_layout`, `bind_visual`, `bind_semantics`; no binding language |
| Selection models | 4 | **Not planned** | widgets | all | no | `Semantics.selected` marks a selected element; no selection model, no document mentions one |
| Drag to reorder | 3 | **Planned** | package | all | no | R-OFF-11 (a reorderable list, tier 3, proposed) |
| Filtering and sorting proxies | 2 | **Not planned** | app | all | no | No document mentions it |
| Breadcrumb | 1 | **Not planned** | package | all | no | No document mentions it |
| Navigation sidebar | 3 | **Partial** | widgets | all | no | `sidebar`: one level of rows with icons, beside the content in a window of 640 dp or wider and over it in a narrower one; no sections, no counts, no second level. Navigation rail and drawer: R-OFF-12 and R-OFF-18 (proposed) |
| Pagination | 3 | **Not planned** | package | all | no | No document mentions it |
| Carousel or flip view | 4 | **Planned** | package | all | no | R-OFF-11 (a pager in tier 2, a carousel in tier 3; proposed) |

### 3.7 Dialogs and overlays

| Capability | B | Status | Where | OS | Host | Evidence and plan |
| --- | --- | --- | --- | --- | --- | --- |
| Modal dialog | 7 | **Done** | widgets | all | no | `dialog` (a scrim, a focus trap, `Semantics.modal`), inside the window |
| Modeless dialog | 6 | **Not planned** | widgets, platform host | all | W/L | Needs a second window or the overlay layer; no document mentions it |
| Sheets (macOS) | 2 | **Not planned** | macOS host | macOS | macOS host | No document mentions it |
| Popovers and flyouts | 6 | **Partial** | core, widgets | all | no | `BuildCx::set_on_top`; the window-level overlay layer is R-CORE-4 |
| Overlay layer | 6 | **Partial** | core | all | no | `BuildCx::set_on_top`, and `BuildCx::set_covers_window` for a dialog's scrim over the window; R-CORE-4 plans the window-level layer |
| Light dismiss | 6 | **Done** | widgets | all | no | `Dialog::dismissible` |
| Toasts and in-app notifications | 2 | **Done** | widgets | all | no | `snackbar_host`, `show_snackbar` |
| Teaching tips | 1 | **Not planned** | package | all | no | No document mentions it |
| Wizard | 2 | **Planned** | package | all | no | A stepper in R-OFF-12 and R-OFF-18 (roadmap §4.7 row 3.7, proposed) |
| Inline validation | 4 | **Done** | widgets | all | no | `TextField::error`, `Semantics.error` |
| Dialog button order per platform | 2 | **Not planned** | widgets, look package | all | no | No document mentions it |
| Default and cancel buttons | 5 | **Partial** | widgets | all | no | A dismissible dialog closes on Back; Enter and Space act on the focused button. No default button that Enter reaches from anywhere |
| Input dialog | 1 | **Not planned** | widgets | all | no | No document mentions it |

### 3.8 Text and documents

| Capability | B | Status | Where | OS | Host | Evidence and plan |
| --- | --- | --- | --- | --- | --- | --- |
| Rich text display | 6 | **Planned** | core | all | no | R-CORE-16 (spans), after the font crates move (R-OSS-4) |
| Rich text editing | 3 | **Not planned** | core, package | all | no | No document mentions it |
| Code editor component | 0 | **Not planned** | package | all | no | No document mentions it |
| Syntax highlighting | 2 | **Not planned** | package | all | no | No document mentions it |
| Markdown rendering | 1 | **Not planned** | package | all | no | No document mentions it |
| HTML rendering | 1 | **Not planned** | package | all | no | No document mentions it |
| Text shaping | 6 | **Done** | core | all | no | `framebind-text`: `shape`, `TextPainter`; R-OSS-4 moves shaping to new crates with script itemisation |
| Bidirectional text | 5 | **Planned** | core | all | no | R-CORE-18 (D-LAYOUT-04); today text is shaped and laid out left to right |
| Font fallback | 6 | **Partial** | core, platform host | all | W/L | `FontCollection::from_chain` with `ChainFont`, on Android (from `fonts.xml`) and on Apple (the Apple font chain); a Windows or Linux host must find the system fonts and give a chain (HC §10). A desktop host needs only `from_chain`, `ChainFont` and `FaceName`, which Apple already uses |
| Font selection | 6 | **Partial** | core | all | no | Weight only (`TextStyle::with_weight`), system fonts; an app-chosen family is R-CORE-16 (D-TEXT-08) |
| App-bundled fonts | 6 | **Partial** | core | all | no | `Font::from_bytes` exists; an app-chosen font shipped by the app is planned as an opt-in (D-TEXT-08, R-CORE-16) |
| OpenType features | 5 | **Not planned** | core | all | no | No document mentions it |
| Variable font axes | 2 | **Partial** | core | all | no | `wght` only (`framebind-text/src/weight`); other axes are in R-CORE-16's text extras |
| Font rendering options | 4 | **Not planned** | core | all | no | Grey and colour glyphs only; no subpixel anti-aliasing or hinting choice, no document mentions one |
| Colour emoji | 5 | **Done** | core | all | no | COLRv0 and COLRv1 (`framebind-text/src/colr`), CBDT, sbix |
| Line breaking | 5 | **Partial** | core | all | no | UAX #14; no dictionary breaking (Thai line breaking is in R-CORE-16's text extras) |
| Selectable static text | 4 | **Planned** | core, widgets | all | no | R-CORE-16 |
| Spell checking | 3 | **Not planned** | host or plugin | all | no | No document mentions it |
| Find in text | 2 | **Not planned** | widgets or package | all | no | No document mentions it |
| Undo and redo framework | 2 | **Not planned** | core or package | all | no | No document mentions it |
| Undo in text fields | 5 | **Not planned** | core | all | no | `EditBuffer` has no undo; no document mentions one |
| Printing | 3 | **Not planned** | plugin | all | no | No document mentions it |
| Print preview | 2 | **Not planned** | plugin | all | no | No document mentions it |
| PDF output | 2 | **Not planned** | package | all | no | No document mentions it |
| PDF viewing | 1 | **Not planned** | package | all | no | No document mentions it |

### 3.9 Graphics and media

The renderer draws five primitives (quad, shadow, line, grey glyph, colour glyph) on Vulkan and Metal from the same WGSL shaders.

| Capability | B | Status | Where | OS | Host | Evidence and plan |
| --- | --- | --- | --- | --- | --- | --- |
| 2D paths | 6 | **Planned** | core | all | no | R-CORE-13 (arcs and paths, filled and stroked) |
| Gradients | 6 | **Planned** | core | all | no | R-CORE-13 (linear and radial fills in the quad primitive) |
| Rotate and scale transforms | 5 | **Partial** | core | all | no | `Transform::scale`, `scale_about`, `translate` with `BuildCx::bind_transform`; rotation is R-CORE-13 |
| Blend modes | 3 | **Planned** | core | all | no | Source-over only; R-CORE-27 (offscreen layers and effects, proposed) names blend modes |
| Clipping | 6 | **Partial** | core | all | no | Axis-aligned clips (`Visual::clip`, `Painter::with_clip`); no rounded or path clip; rounded clips for pictures come with R-CORE-12 |
| Custom painting | 5 | **Done** | core | all | no | `BuildCx::canvas`, `Painter` |
| Charts | 1 | **Not planned** | package | all | no | R-CORE-13's "done when" draws a pie chart in an example; no chart package is named |
| Raster images | 6 | **Planned** | core, platform host | all | W/L | R-CORE-12, with the platform's decoders by default (D-RENDER-11): the host does the decoding; the decoder experiment inside R-CORE-12 covers platforms without one |
| SVG | 3 | **Partial** | core, tooling | all | no | Icons are SVG paths compiled into `IconData` (`scripts/gen-icons.ts`); no SVG image at run time; SVG read at run time is R-OFF-20 (proposed) |
| Animated images | 4 | **Planned** | package | all | no | R-OFF-20 (GIF and animated WebP, tier 3, proposed), after R-CORE-12 |
| Icon set included | 3 | **Partial** | widgets | all | no | 53 Lucide icons in `framebind_widgets::icons`; more are added by `bun scripts/gen-icons.ts`; R-OFF-12 proposes a larger set |
| Animations and transitions | 6 | **Done** | core | all | no | `tween`, `spring`, `ticker`, `Easing` |
| Spring animations | 5 | **Done** | core | all | no | `SpringConfig`, `spring` |
| Blur | 5 | **Planned** | core | all | no | R-CORE-27 (offscreen layers and effects, proposed) |
| Drop shadows | 6 | **Done** | core | all | no | `Visual::shadow`, `ShadowStyle`, the shadow primitive |
| Custom shaders | 3 | **Planned** | core | all | no | Built-in WGSL shaders only today (D-RENDER-02); R-CORE-27 (proposed) ends with app shaders through a public pipeline |
| 3D content | 2 | **Not planned** | core | all | no | No document mentions it |
| GPU surface embedding | 5 | **Not planned** | core, platform host | all | W/L | No document mentions app GPU content in an element; R-PKG-8 covers native views |
| Video playback | 3 | **Planned** | package | all | no | R-OFF-22 (proposed), on R-PKG-8 |
| Audio playback | 3 | **Not planned** | package | all | no | No document mentions it |
| Camera | 1 | **Planned** | plugin | all | no | R-OFF-3, for phones; no desktop camera is named |
| Web view | 3 | **Planned** | package | all | no | R-OFF-22 (proposed), on R-PKG-8 |
| Native child windows | 3 | **Planned** | core, platform host | all | W/L | R-PKG-8 (embedded native views: a spec and spike, built in phase 5) |

### 3.10 Theming and look

| Capability | B | Status | Where | OS | Host | Evidence and plan |
| --- | --- | --- | --- | --- | --- | --- |
| Native look per OS | 3 | **Partial** | look package | all | no | `GLASS` (`framebind-look-glass`, Apple's values for `Touch` and `Compact`) on Apple, `SOFT` on Android; no Windows or Linux look |
| One look on every OS | 6 | **Done** | widgets | all | no | A `Look` (`set_look`, `ThemeSource`) draws the same on every platform; the gallery's Lab page switches Glass and Soft on both hosts |
| Light and dark from the system | 7 | **Partial** | core, platform host | all | W/L | `Env::system_dark` from both hosts (`framebind_host_config` on Apple); Windows and Linux must read the OS setting |
| System accent colour | 3 | **Not planned** | core, platform host | all | W/L | `Accent` in a `Look` is the app's choice; no document mentions the OS accent |
| High contrast | 3 | **Partial** | core, look package, platform host | all | W/L | `Env::increase_contrast` (set by the Apple host from Increase Contrast; the Glass look's fallback reads it); R-CORE-26 names high contrast. Windows high-contrast themes are not named |
| Stylesheets | 2 | **Not planned** | core | all | no | Theme tokens and Rust code; no document mentions selector-based styles |
| Styles and resources | 4 | **Partial** | widgets | all | no | `Theme`, `ColorRole`, `TypeRole`, `Look`, `set_look`; R-CORE-15 plans custom themes |
| Control templates | 4 | **Not planned** | widgets | all | no | A `Look` adjusts tokens, not a control's tree; no document mentions templates |
| Subtree themes | 4 | **Planned** | widgets | all | no | R-CORE-15 proposes per-widget and subtree overrides |
| Fluent design kit | 4 | **Not planned** | look package | Windows | no | No document mentions it |
| Material design kit | 2 | **Not planned** | look package | all | no | `SOFT` is the framework's own look; no document mentions a Material kit |
| macOS look kit | 1 | **Partial** | look package | macOS | no | `GLASS` with its `Compact` density from the Mac's values; the widgets draw glass: Metal and Vulkan render it (the `glass` feature); a renderer without the pass draws its opaque fallback (R-IOS-12) |
| Density or compact mode | 2 | **Done** | core, widgets | all | no | `Density::Touch` and `Compact`, `Controls::min_target` (44 dp and 24 dp), `App::set_density`; the Apple host sets `Compact` on the Mac idiom |

### 3.11 Accessibility

The accessibility tree is AccessKit's and platform-neutral (`framebind-core/src/accessibility`). Android has an adapter (the patched `accesskit_android`); the Apple host gives UIKit and, on the native Mac, AppKit its elements (`framebind-apple/src/accessibility`). The Windows and Linux adapters are R-DESK-4.

| Capability | B | Status | Where | OS | Host | Evidence and plan |
| --- | --- | --- | --- | --- | --- | --- |
| Windows UI Automation | 5 | **Planned** | platform host | Windows | W/L | R-DESK-4; the tree is ready for an adapter, none exists for Windows |
| macOS accessibility | 2 | **Partial** | macOS host | macOS | macOS host | The native Mac's elements over AppKit (`framebind-apple/src/accessibility/appkit`): roles, values, actions, page scrolls, focus, dialogs, announcements, masked secrets. Not offered: a text field's caret, selection and lines, and the context menu |
| Linux AT-SPI | 3 | **Planned** | platform host | Linux | W/L | R-DESK-4 |
| Names and roles for custom controls | 6 | **Done** | core | all | no | `Semantics`, `BuildCx::bind_semantics`; `Role` has 11 roles, more in R-CORE-24 |
| Accessibility actions | 6 | **Done** | core | all | no | `BuildCx::accessibility_action`, `App::accessibility_action` |
| Announcements and live regions | 4 | **Done** | core | all | no | `announce`, `Urgency`, `Semantics.live` |
| Accessible lists, tables and trees | 5 | **Partial** | core | all | no | `Semantics.position`, `set_size` for lists; no table or tree roles (R-CORE-24) |
| Accessible text | 3 | **Partial** | core | all | no | Text runs per line for fields; caret and selection not exposed in full |
| Keyboard-only operation | 5 | **Partial** | core, widgets | all | no | Tab, arrows, Enter, Space, the context-menu key, and a text field's menu by arrows, Return and Escape; every built-in widget is reachable by keys (component contract) |
| OS text size | 1 | **Partial** | core, platform host | all | W/L | `Env::font_scale` from both hosts; Windows and Linux must read the OS text-size setting |
| Reduced motion | 1 | **Partial** | core, platform host | all | W/L | `Env::reduce_motion` from the Android host, read by the dialog; the Apple host does not send it (D-IOS-12, R-CORE-6) |
| Accessibility checks in tests | 1 | **Partial** | tooling | all | no | `framebind-test` finders over the accessibility tree; tree checks with `accesskit_consumer`; no rule checker |

### 3.12 Internationalisation

| Capability | B | Status | Where | OS | Host | Evidence and plan |
| --- | --- | --- | --- | --- | --- | --- |
| Translation system and tools | 5 | **Planned** | package | all | no | R-OFF-15 (message catalogues, proposed) |
| Plurals | 2 | **Planned** | package | all | no | R-OFF-15 |
| Date, number and currency formats | 4 | **Planned** | package | all | no | R-OFF-15 |
| Right-to-left mirroring | 5 | **Partial** | core | all | no | Start and end names in `Edges` and `Offsets`; mirrored layout is R-CORE-18 (D-LAYOUT-04) |
| Locale switch at run time | 2 | **Planned** | core | all | no | R-CORE-26 (the locale in `Env`, changed without recreation) |
| System locale and languages | 6 | **Partial** | core, platform host | all | W/L | The locale picks the CJK face (`ChainFont.langs` on Apple, `fonts.xml` on Android); no locale in `Env` (R-CORE-26) |
| Localised framework strings | 3 | **Planned** | core | all | no | R-CORE-17 |
| Calendar systems | 4 | **Not planned** | package | all | no | No document mentions it |
| Locale-aware sorting | 4 | **Not planned** | package | all | no | No document mentions it |

### 3.13 Application services

| Capability | B | Status | Where | OS | Host | Evidence and plan |
| --- | --- | --- | --- | --- | --- | --- |
| Settings storage | 1 | **Planned** | package | all | no | R-OFF-4 (preferences, proposed) |
| File system access | 7 | **Done** | app | all | no | Rust's `std::fs`; no framework piece needed |
| File watching | 6 | **Not planned** | app or package | all | no | No document mentions it |
| HTTP client | 6 | **Done** | package | all | no | The HTTPS plugin (`framebind-plugin-https`, R-OFF-5), over `NSURLSession` on the Mac (`framebind-plugin-https-apple`), the system's libcurl on Linux and WinHTTP on Windows (`framebind-plugin-https-desktop`); `https` only. |
| WebSocket | 5 | **Not planned** | package | all | no | No document mentions it |
| Local database | 1 | **Not planned** | app or package | all | no | No document mentions it |
| Background work and UI-thread hand-off | 7 | **Done** | core | all | no | `spawn`, `ui_channel`, `UiSender` (R-CORE-2, built; its native comparison is open) |
| Async integrated with the event loop | 7 | **Not planned** | core | all | no | Decided against: no async runtime (D-REUSE-03) |
| Timers | 6 | **Done** | core | all | no | `after`, `ticker`, `Timer` |
| Inter-process communication | 5 | **Not planned** | app | all | no | No document mentions it |
| Child processes | 7 | **Done** | app | all | no | Rust's `std::process`; no framework piece needed |
| OS credential storage | 2 | **Planned** | plugin | all | no | R-OFF-1 (secure storage and biometrics), for phones; the desktop stores are not named |
| Auto-update | 3 | **Not planned** | tooling or package | all | no | No document mentions it |
| Crash reporting | 1 | **Not planned** | package | all | no | The panic hook logs kinds only; no document mentions crash reports |
| Logging | 2 | **Not planned** | core | all | no | Decided: warning kinds and counts only, no user text (D-SEC-01; phone map B8) |
| App plugins | 4 | **Not planned** | core | all | no | Plugins are crates linked at build time (`framebind_core::plugin`); no document mentions loading at run time |
| Scripting | 2 | **Not planned** | core | all | no | No document mentions it |

### 3.14 Platform integration

| Capability | B | Status | Where | OS | Host | Evidence and plan |
| --- | --- | --- | --- | --- | --- | --- |
| Native API access | 7 | **Done** | app, plugin | all | no | Rust calls C; Rust first for platform access (D-PLUGIN-15); the plugin channel (`Channel`, `BlockingChannel`) where a platform half is needed |
| Open URLs and files with the default app | 5 | **Planned** | plugin | all | no | R-OFF-2 (open URL), for phones |
| Reveal in file manager | 2 | **Not planned** | plugin | all | no | No document mentions it |
| Share | 1 | **Planned** | plugin | all | no | R-OFF-2 (share text), for phones |
| OS search indexing | 1 | **Not planned** | plugin | Windows | no | No document mentions it |
| OS widgets | 1 | **Not planned** | plugin | Windows | no | No document mentions it |
| Touch Bar | 1 | **Not planned** | macOS host | macOS | macOS host | No document mentions it |
| Power and sleep events | 4 | **Partial** | core, platform host | all | W/L | `Env::power_saving` from both hosts (Low Power Mode on Apple); no suspend or resume event |
| Prevent sleep | 2 | **Not planned** | plugin | all | no | No document mentions it |
| Network status | 5 | **Done** | package | all | no | The connectivity plugin (`framebind-plugin-connectivity`, R-OFF-9), once or on each change: Network framework on the Mac, the desktop portal on Linux, the system's hint on Windows. Limits: Linux names no kind of network, and Windows 10 before version 2004 answers "not known" |
| Printer list | 3 | **Not planned** | plugin | all | no | No document mentions it |
| Bluetooth | 1 | **Not planned** | plugin | all | no | No document mentions it |
| USB and serial | 1 | **Not planned** | plugin | all | no | No document mentions it |
| Screen capture | 3 | **Not planned** | plugin | all | no | No document mentions it |
| Global hotkeys | 1 | **Not planned** | host or plugin | all | no | No document mentions it |
| Autostart at login | 1 | **Not planned** | plugin or tooling | all | no | No document mentions it |
| Push notifications | 2 | **Planned** | package | all | no | R-OFF-21 (proposed), for phones |
| In-app purchase | 1 | **Planned** | package | all | no | R-OFF-8 (payments), for phones |
| Biometric prompt | 1 | **Planned** | plugin | all | no | R-OFF-1, for phones; Windows Hello is not named |

### 3.15 Packaging and distribution

Today the build makes an Android APK (`scripts/build-android.sh`) and, on a Mac, the Mac Catalyst `.app`, the iPhone `.ipa` and the simulator `.app` (`scripts/build-apple.sh`). For an app of its own `framebind build` makes these too, and on Linux and Windows a folder with the program and, for a release, a `.tar.gz` or a `.zip` of it, unsigned and with no installer ([D-OSS-22](decisions.md#d-oss-22)); the Windows commands ran on GitHub's Windows Server 2025 machine on 2026-12-27, not yet on a developer's own PC.

| Capability | B | Status | Where | OS | Host | Evidence and plan |
| --- | --- | --- | --- | --- | --- | --- |
| MSIX | 2 | **Not planned** | tooling | Windows | W/L | No document mentions it |
| EXE installer | 3 | **Not planned** | tooling | Windows | W/L | No document mentions it |
| MSI | 1 | **Not planned** | tooling | Windows | W/L | No document mentions it |
| macOS app bundle and DMG | 3 | **Partial** | tooling | macOS | macOS host | `scripts/build-apple.sh catalyst` writes a signed (ad hoc) Mac Catalyst `.app`, and `framebind build mac` a native AppKit one; no DMG |
| macOS PKG | 1 | **Not planned** | tooling | macOS | macOS host | No document mentions it |
| AppImage | 0 | **Not planned** | tooling | Linux | W/L | No document mentions it |
| deb and rpm | 1 | **Not planned** | tooling | Linux | W/L | No document mentions it |
| Flatpak | 1 | **Not planned** | tooling | Linux | W/L | No document mentions it |
| Snap | 2 | **Not planned** | tooling | Linux | W/L | No document mentions it |
| Code signing and notarisation | 2 | **Partial** | tooling | all | W/L | Android debug signing; ad-hoc signing on Apple; no release signing, no notarisation, nothing for Windows or Linux |
| Microsoft Store | 3 | **Not planned** | tooling | Windows | W/L | No document mentions it |
| Mac App Store | 3 | **Not planned** | tooling | macOS | macOS host | No document mentions it |
| Delta updates | 1 | **Not planned** | tooling | all | no | No document mentions it |
| Self-contained deployment | 7 | **Partial** | tooling, platform host | all | W/L | An app is one native library with the framework inside (Android `.so`, Apple static library). On Linux and Windows it is one program, on Windows with Microsoft's C runtime inside; on Linux it needs the glibc it was built with or a newer one |
| Sandboxing | 1 | **Not planned** | tooling, platform host | all | W/L | No document mentions AppContainer, the App Sandbox or the Flatpak sandbox |
| ARM64 builds | 7 | **Partial** | tooling | all | W/L | `aarch64-linux-android`, `aarch64-apple-ios`, `aarch64-apple-ios-macabi`. `framebind build linux` and `build windows` build for the processor of the machine they run on, aarch64 too, which was never run |

### 3.16 Tooling and developer experience

| Capability | B | Status | Where | OS | Host | Evidence and plan |
| --- | --- | --- | --- | --- | --- | --- |
| Visual designer | 3 | **Not planned** | tooling | all | no | No document mentions it |
| Live preview | 4 | **Planned** | tooling | all | no | R-DX-4 notes a desktop preview once a desktop host exists (a views crate in a window, restarted in a second or two) |
| Hot reload | 5 | **Planned** | tooling | all | no | R-DX-4: fast restart first, then a hot-reload attempt after a feasibility spike (D-SCOPE-15) |
| UI inspector | 6 | **Planned** | tooling | all | no | R-DX-3 (an overflow warning first, the inspector later; proposed) |
| Performance profiler | 6 | **Partial** | tooling | all | no | The `frames=` log line, the frame report (`FrameReport`, `RendererConfig::with_frame_report`), the Lab page, `scripts/compare.sh`; no profiler view |
| Memory profiler | 4 | **Partial** | tooling | all | no | `scripts/measure.sh` (Android), `framebind_test::heap` (counting allocator); no heap view |
| Debug overlay | 5 | **Partial** | core | all | no | `Env::show_frame_stats`; no layout bounds or repaint regions on screen |
| Headless UI tests | 4 | **Done** | tooling | all | no | `framebind-test`: `TestApp`, finders over the accessibility tree, taps, drags, wheel steps and trackpad scrolls, a fake clock |
| Out-of-process UI automation | 1 | **Planned** | tooling | all | no | R-DX-6 (an on-device test driver, proposed); on a Mac, `benchmarks/apple-swiftui/tools/ax-dump.swift` reads the gallery's accessibility tree |
| Project templates and CLI | 6 | **Planned** | tooling | all | no | R-PKG-3 (proposed), R-PKG-10 (the SDK) |
| IDE support | 5 | **Not planned** | tooling | all | no | No document mentions it |
| Documentation and samples | 7 | **Done** | tooling | all | no | `docs/` (guides, references, specs), `cargo doc`, the gallery, `examples/widget-pack` |
| Declarative UI language | 4 | **Not applicable** | core | all | no | Replaced by Rust code: views are `View` values built in Rust |

### 3.17 Performance model

| Capability | B | Status | Where | OS | Host | Evidence and plan |
| --- | --- | --- | --- | --- | --- | --- |
| GPU-accelerated rendering | 7 | **Done** | core | all | no | `framebind-render`: Vulkan and Metal backends |
| Metal on macOS | 5 | **Done** | core | macOS | macOS host | `MetalBackend` presents to a `CAMetalLayer` on Mac Catalyst (the Metal scene-set tests run on an Apple M4); the macOS host reuses it (D-DESKTOP-01) |
| Direct3D on Windows | 5 | **Planned** | core, platform host | Windows | W/L | A Direct3D backend beside Vulkan on Windows ([D-DESKTOP-05](decisions.md#d-desktop-05), 2026-12-11, replacing D-DESKTOP-01's Vulkan only); its version and start-up order are questions of the host spec |
| Vulkan | 3 | **Partial** | core, platform host | Windows, Linux | W/L | `VulkanBackend::new` takes any host's `PlatformSurface` ([D-RENDER-26](decisions.md#d-render-26), built 2026-12-11; Android's surface is in `framebind-android`); the Win32, Wayland and X11 surfaces plug into it |
| OpenGL | 5 | **Planned** | core | Windows, Linux | no | R-CORE-23 (OpenGL 3.3 core on Windows and Linux), not scheduled since 2026-11-19 (D-RENDER-05): a machine without Vulkan 1.1 cannot run an app |
| Software rendering | 2 | **Not planned** | core | all | no | The CPU reference renderer (`framebind_render::testing::reference`) draws for tests only; no document mentions a software fallback |
| Render thread | 2 | **Done** | shared host | all | no | `framebind-host/src/render_thread` |
| Frame scheduling on vsync | 1 | **Partial** | platform host | all | W/L | Android's `AChoreographer` (`framebind-android/src/vsync`) and Apple's display link (`FrameDriver.swift`); Windows and Linux need a vsync source (HC §3) |
| No frames at rest | 0 | **Done** | core | all | no | Tested (`the_widgets_ask_for_nothing_at_rest` in `framebind-widgets/src/tests/at_rest.rs`, and the widgets' own at-rest tests); HC §3 asks every host for zero frames and zero CPU at rest, measured on the platform |
| Retained element tree | 5 | **Done** | core | all | no | The tree is built once; bindings rerun on signal changes |
| Glyph atlas on the GPU | 1 | **Done** | core | all | no | `GlyphAtlas`, the grey and colour atlases |
| Ahead-of-time compiled UI code | 5 | **Done** | core | all | no | Native Rust; no interpreter |
| Single UI thread | 7 | **Done** | core | all | no | `App` lives on one thread; `ui_channel` brings values from others |
| Documented minimal-app size or memory | 0 | **Partial** | tooling | all | no | Measured on an Android phone (about 4.84 MB per phone; [`framework.md`](framework.md)); no desktop figure |

### 3.18 Project and ecosystem

| Capability | B | Status | Where | OS | Host | Evidence and plan |
| --- | --- | --- | --- | --- | --- | --- |
| Stable 1.0 or later API | 6 | **Planned** | project | all | no | R-PKG-6 (one version line from 0.1.0, the API stability promise) |
| Open-source licence | 6 | **Done** | project | all | no | `MIT OR Apache-2.0`, `LICENSE-MIT`, `LICENSE-APACHE`, `[workspace.package]` (D-OSS-17) |
| Commercial licence or paid tier | 2 | **Not planned** | project | all | no | No document mentions it |
| Long-term support releases | 2 | **Not planned** | project | all | no | No document mentions it |
| Documented release cadence | 3 | **Not planned** | project | all | no | No document mentions it |
| Vendor support contracts | 4 | **Not planned** | project | all | no | No document mentions it |
| Third-party component vendors | 0 | **Not planned** | project | all | no | No document mentions it |
| Notable applications named by the project | 2 | **Partial** | project | all | no | The gallery; a first app is in progress |

## 4. Where this framework is ahead today

Evidence only. Every measurement below comes from an Android phone (the figures of [`flutter-parity.md`](flutter-parity.md) §4 and [`framework.md`](framework.md)); none comes from a desktop OS: no desktop host was built when this map was written, and none is measured on 2026-12-25 ([`status.md`](status.md#platforms)). A "?" cell in [`desktop-capabilities.md`](desktop-capabilities.md) means a reference was not confirmed there, not that it lacks the capability, so no line here rests on one.

- **No frames at rest, tested.** A frame is asked for only when a signal changes, an animation runs or input arrives (`crates/framebind-widgets/src/tests/at_rest.rs` and the widgets' own at-rest tests), and HC §3 asks each host to measure zero frames and zero CPU over 20 s. No reference documents its idle cost (capabilities §3.17: all seven cells are "?").
- **Zero UI-thread heap operations per steady frame**, counted by tests (`framebind-test` `heap`); flings and springs still allocate.
- **Stepped animation**: the spinner asks for 8 frames a second, not one per vsync.
- **A render thread, a retained tree and a GPU glyph atlas together**, in native code with no interpreter. Among the references, only Qt and Electron document a render thread and only GPUI a GPU glyph atlas (capabilities §4.2).
- **Small apps, measured**: about 4.84 MB per phone for a release build. No reference documents a minimal-app size.
- **Two densities in one widget kit**: every widget follows `Density::Touch` and `Compact` with the look's touch targets; two of the seven reference cells are B (Flutter, Avalonia), and WinUI 3's is "?".
- **Security defaults in the framework**: secret text masked and wiped (`InputKind::holds_secret`, `ZeroOnFree`), re-masked on background and focus loss, sensitive clipboard copies cleared after 60 s, no user text in logs (D-SEC-01). The references list no such defaults.
- **Headless tests through the accessibility tree**: `framebind-test` drives the app with taps, drags, wheel steps and trackpad scrolls and finds elements by role and label, with a fake clock.

## 5. The largest gaps for a desktop product app

Ranked by how much each blocks a desktop product app (lists, forms, text editing, menus and shortcuts, files).

1. **The Windows and Linux hosts are not finished.** Exists on both (Linux: Wayland only): a window that draws, the system's fonts, input, text input, the clipboard, the system's settings and the plugins. Neither ran on a real graphics card. Missing: accessibility on both; X11. Planned: R-DESK-3, D-DESKTOP-04.
2. **The mouse as a pointer.** Exists: hover, cursors, wheel and trackpad scrolling in the core, fed by the Apple host; the right button, sent by the Mac and Linux hosts. Missing: the middle button, hover states and cursors in the built-in widgets, mouse text selection. Planned: R-DESK-1.
3. **Windows as a desktop app uses them.** Exists: one window per app. Missing: several windows, window state from code, owned and modal windows, title-bar content, monitors. Not planned beyond R-DESK-3's single window.
4. **Menus and commands.** Exists: `on_shortcut`, the field's context menu. Missing: a menu bar inside the window, an app's own items in the Mac's menu bar, its Settings, Services, Find and Speech items, Look Up and Translate on a right click, a context menu widget for anything but a field, a command object shared by menus and shortcuts, a "Ctrl or Command" modifier. Services, Look Up, Translate and Speech hand a field's text to the system: each stays off for a secret when it is built. Planned: a menu or dropdown (R-CORE-11) on the overlay layer (R-CORE-4); the rest not planned.
5. **Overlays.** Exists: `set_on_top`, the dialog. Missing: a window-level layer for popovers, menus and tooltips; modeless dialogs. Planned: R-CORE-4, tooltip R-OFF-18.
6. **Desktop screen readers.** Exists: the AccessKit tree, the Android adapter, and the Apple mapping with its AppKit half, checked by automated tests on a Mac. Missing: UI Automation (Windows) and AT-SPI (Linux). Planned: R-DESK-4.
7. **Dense data controls.** Exists: `virtual_list` with fixed or measured rows and sticky section headers, `virtual_grid`. Missing: tables, trees, selection models, column headers. Planned: a table R-OFF-18; trees and selection not planned.
8. **Form controls.** Exists: text, secret and search fields, switch, segmented, chips, buttons. Missing: check box, radio, dropdown, slider, date and time pickers, spin box. Planned: R-CORE-11, R-CORE-22, R-OFF-6.
9. **Text for documents.** Exists: shaping, fallback, colour emoji, editing with the IME. Missing: rich text, undo in fields, bidirectional text, selectable static text, find. Planned: R-CORE-16, R-CORE-18; undo and find not planned.
10. **Data between apps.** Exists: plain-text copy and paste on every host. Missing: rich and file formats, drag and drop with other apps. Not planned beyond text.
11. **Images.** Exists: icons only. Missing: decoding, the image widget, a cache. Planned: R-CORE-12, with the platform's decoders (D-RENDER-11).
12. **OS services for desktop apps.** Exists: a dialog that opens one file, a live status in a notification or, on Windows, the notification area. Missing: a save dialog, general notifications, an app's own tray icon, single instance, file activation. Not planned.
13. **Distribution.** Exists: Android and Apple builds. Missing: every Windows and Linux package format, signing, store submission, updates. Not planned.
14. **Developer tooling.** Exists: frame statistics, `measure.sh`, headless tests. Missing: hot reload, an inspector, a profiler view, project templates. Planned: R-DX-4, R-DX-3, R-PKG-3.

## 6. The Windows and Linux host spec: its rows and open questions

### 6.1 The rows the host spec covers

The 75 rows marked **W/L** in section 3, by topic. macOS-only rows (marked **macOS host**) belong to R-DESK-2 and are left out. Of the 75, 32 are Partial (a platform-neutral half exists, mostly fed by the Apple or Android host today), 8 Planned and 35 Not planned: for the Not planned ones the spec decides whether each is in its first scope. The rows whose owner reads "host or plugin" (badge, taskbar progress, jump lists, tray, recent files, global hotkeys, spell checking) are not marked; question 17 asks where they go.

- **Windows and application shell** (22): Top-level window; Multiple windows; Owned windows; Modal windows; Minimise, maximise, restore; Full screen; Window size and position persistence; Custom title bar; Frameless windows; Transparent windows; Backdrop materials; Per-monitor DPI; Mixed-DPI moves; Monitor list and placement; Always on top; Single instance; Open documents from the file manager; Custom URL schemes; Splash screen; Application lifecycle events; Close request with veto; Session end.
- **Menus and commands** (1): Platform-standard shortcuts.
- **Layout and panels** (2): Floating tool windows; Tear-off tabs.
- **Input** (21): Mouse buttons; Hover, enter, leave; System cursors; Custom cursor images; Mouse wheel; Precise trackpad scrolling; Trackpad pinch; Touch on desktop; Pen and tablet; Keyboard layout awareness; IME on Windows; IME on Linux; IME candidate window placement; Dead keys and compose; Drop from other apps and the file manager; Drag out to other apps; Clipboard text; Clipboard rich formats; Clipboard images; Clipboard files; Primary selection (Linux).
- **Dialogs and overlays** (1): Modeless dialog.
- **Text and documents** (1): Font fallback.
- **Graphics and media** (3): Raster images; GPU surface embedding; Native child windows.
- **Theming and look** (3): Light and dark from the system; System accent colour; High contrast.
- **Accessibility** (4): Windows UI Automation; Linux AT-SPI; OS text size; Reduced motion.
- **Internationalisation** (1): System locale and languages.
- **Platform integration** (1): Power and sleep events.
- **Packaging and distribution** (12): MSIX; EXE installer; MSI; AppImage; deb and rpm; Flatpak; Snap; Code signing and notarisation; Microsoft Store; Self-contained deployment; Sandboxing; ARM64 builds.
- **Performance model** (3): Direct3D on Windows; Vulkan; Frame scheduling on vsync.

### 6.2 Open questions

Each is named for the host spec and the maintainer to decide; this map answers none. A choice that adds a crate needs the maintainer's yes first (rule 3).

1. **One crate or two.** Whether Windows and Linux get one host crate or one each beside `framebind-android` and `framebind-apple`, and how that squares with D-DESKTOP-01's "no `framebind-*` change" now that R-OSS-3 moves the surface constructor.
2. **The window layer.** Which windowing layer each host uses (the platform APIs directly or a windowing crate), on Linux whether Wayland, X11 or both, and whether one window per `App` or several windows per app (multiple, owned and modal windows) are in the first scope.
3. **The surface.** How the per-platform surface port (D-RENDER-26) takes a Win32 window, a Wayland surface and an X11 window, and which Vulkan surface extensions each needs.
4. **Without Vulkan 1.1.** What a machine without Vulkan 1.1 gets, given that D-RENDER-05 names virtual machines and remote desktops as such machines and D-DESKTOP-04 tests Windows in a virtual machine.
5. **Vsync and rest.** Which vsync or frame-callback source each host uses, and how HC §3's zero frames and zero CPU at rest is measured on each OS.
6. **Mouse buttons.** Whether the host spec waits for R-DESK-1's core work (right and middle buttons) or defines the host half with it.
7. **Keys and shortcuts.** How keys map to `Key` and `Modifiers`, whether physical key codes are needed, and which shortcuts the host keeps for the system.
8. **The IME.** Which input method interfaces each host speaks (on Windows the Text Services Framework or IMM; on Linux IBus, Fcitx or the Wayland text-input protocol) and how dead keys and compose reach `ImeEdit`.
9. **The clipboard.** How HC §8's sensitive copy with expiry and "clear if ours" work on Windows (including clipboard history) and on X11 and Wayland, and whether the Linux primary selection is in scope.
10. **Fonts.** How each host finds the system fonts and their fallback order and feeds `FontCollection::from_chain`, after the font crates move (R-OSS-4); and how fonts are mapped without heap copies on Windows, where `framebind-host`'s `mapped_file` is Unix `mmap`.
11. **DPI and monitors.** How per-monitor scale, fractional scaling on Wayland and a move between monitors of different scale reach `App::set_viewport`, and whether the monitor list is in scope.
12. **Window chrome.** Whether the system frame only, or a custom title bar, frameless and transparent windows and backdrop materials are in the first scope.
13. **Lifecycle and the background.** What "background" means on a desktop (minimised, hidden, covered, a locked session) for HC §9 and §13's masked frame, wipe and purge, and whether a close request and session end are in scope.
14. **Security duties.** What screenshot and capture protection each OS allows and where the limits are written down (HC §14); how the page lock, `prctl` and the `ZeroOnFree` allocator of `framebind-host` (Unix calls today) work on Windows; how secure entry for secrets maps to each IME.
15. **Accessibility.** Whether R-DESK-4's UI Automation and AT-SPI adapters are part of the host spec or follow it, and which adapter each uses.
16. **Env values.** Which OS settings feed `Env` on each OS (dark mode, high contrast, text size, reduce motion, power saving, accent) and whether the host sets `Density::Compact` as the Apple host does on the Mac.
17. **Plugins on desktop.** What a plugin's native side is on a desktop host (`NativeSide`, the plugin queue of HC §12) when the platform is reached from Rust (D-PLUGIN-15), and whether file dialogs, notifications, the tray, open URL and taskbar features are host duties or plugins. Answered for the first part: a `PlatformHalf` in a crate of its own, registered with `AppConfig::platform_half` (D-PLUGIN-19); opening a file and the live status are plugins. Open for the tray, open URL and other taskbar features.
18. **Images.** Which decoder each host offers under D-RENDER-11 (the platform's decoders by default), since Linux has no system image decoder.
19. **Packaging.** Which package formats, signing and stores are in the first scope, and what HC §16's one build script is on each OS.
20. **Toolchain and tests.** Which Rust targets join `rust-toolchain.toml` and `scripts/check-target-deps.sh`, how HC §17's tests run without a Windows machine (a virtual machine, or CI after the repository split, D-TEST-08), and which native twin apps serve rule 17 on each OS.

## 7. Sources

- [`desktop-capabilities.md`](desktop-capabilities.md): the 348 rows, their names, areas and B cells (as of 2026-11-15; not checked again here).
- This framework, at commit `10d807f7`: `docs/public-api/*.txt`; the crates `framebind-core`, `framebind-widgets`, `framebind-layout`, `framebind-text`, `framebind-render`, `framebind-host`, `framebind-android`, `framebind-apple`, `framebind-look-glass`, `framebind-test`; the Apple shell in `apple/`; `rust-toolchain.toml`; `scripts/`.
- [`roadmap.md`](roadmap.md) (track G, the R items cited), [`status.md`](status.md), [`architecture.md`](architecture.md), [`host-contract.md`](host-contract.md), [`decisions.md`](decisions.md) (D-DESKTOP-01 to 04, D-SCOPE-13, D-SCOPE-17, D-RENDER-05, D-RENDER-11, D-PLUGIN-15, D-TEXT-08), [`flutter-parity.md`](flutter-parity.md), [`parity-triage.md`](parity-triage.md), [`parity-completion.md`](parity-completion.md).
- The order of D-DESKTOP-04: the surface port first, desktop font lists after the font crates move.
