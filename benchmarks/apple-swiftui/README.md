# The SwiftUI twin

The gallery's Glass pages (Home, Pages, List, Fields), its Text and Desktop pages, a Controls page
and a Platform page, written with SwiftUI as an Apple developer writes them. It is the native
comparison on Apple systems. SwiftUI is a dependency of this app only, never of the framework.

**The look is native and the content matches.** Colors, fonts, shapes and controls are the system's.
Only two sizes come from the gallery: the List's 40 point avatar and the 12 points after it. What
matches by hand is the content: pages, sections, strings, rows, order and behavior. From macOS 26
the system draws its own glass; the twin asks for none, and shows no image.

- Never stores or logs the user's data, and sends nothing. It asks for one permission,
  notifications, from the Platform page's buttons only. A picked file is read, summed and let go.
  On macOS, AppKit saves the split view's column widths in the app's preferences.
- No package dependency, Xcode project or asset catalog, so no build has an icon. `Package.swift` is
  for `swift test` only.
- The deployment targets are iOS 16.0 and macOS 13.0; later APIs are behind `if #available`.

## Builds

From the repository's root, on a Mac with Xcode-beta (`DEVELOPER_DIR` overrides the path):

```sh
scripts/build-apple.sh twin --release      # Mac Catalyst, target/apple/catalyst/
scripts/build-apple.sh twin-mac --release  # macOS with AppKit, target/apple/macos/
scripts/build-apple.sh twin-ipa --release  # iPhone and iPad .ipa, target/apple/twin-ios/
scripts/build-apple.sh twin-sim --release  # Simulator, arm64 and x86_64, target/apple/twin-sim/
```

The script compiles `Sources/*.swift` with `swiftc`, signs ad hoc and checks the platform and
minimum version with `otool`. It does not run the app. Exit codes: 0 passed, 1 a check failed, 2 a
tool failed, 64 bad arguments. A device needs the `.ipa` signed again with a provisioning profile.

Catalyst draws iPad sized controls on a Mac. The macOS build shows the Mac's own sizes. The bundle
ids are `dev.framebind.swiftuitwin` and, for macOS, `dev.framebind.swiftuitwin.mac`.

## Pages

The window has one of two forms:

- **iPhone and iPad:** a `TabView` with the gallery's tabs, Home, Pages, Fields and Lab, each a
  `NavigationStack`. A tab switch drops the pushed pages. Lab is a title only. Not checked on a
  device or a Simulator.
- **Mac (Catalyst and macOS):** a `NavigationSplitView` with Home and the gallery's pages in the
  sidebar. A page the twin lacks shows its title only.

`--open list`, `fields`, `text`, `desktop`, `controls` or `platform` chooses the first page:

```sh
open "target/apple/catalyst/Framebind SwiftUI Twin.app" --args --open fields
```

`controls` and `platform` have no sidebar row and no tab. Any other value starts on Home.

## Files

| File | Holds |
| --- | --- |
| `Sources/TwinApp.swift` | the `@main` app, the root view (the tab form on a phone, the split view otherwise), the sidebar, the tabs' and the detail column's navigation stacks with their pushed pages and footer, the window's colour scheme from the theme choice, Reduce motion's transaction, the first page from `--open` |
| `Sources/HomePage.swift` | Home and its Counter and Appearance sections, and what Home keeps while another page shows |
| `Sources/PagesPage.swift` | the Pages page, the Pages section and its page row that Home shows too, the tile colours |
| `Sources/ControlsPage.swift` | the Controls page |
| `Sources/FieldsPage.swift` | Fields: the form row, the secret field with its eye, the error line, the note editor, the search row, the three sections |
| `Sources/TextPage.swift` | Text: the samples sections and the mixed section |
| `Sources/DesktopPage.swift` | Desktop: the section of the existing widgets |
| `Sources/PlatformPage.swift` | Platform: its four sections, the row of buttons that turns into a column where it does not fit |
| `Sources/PlatformStores.swift` | the Platform page's system calls and what they gave: the path monitor, the notification center and its delegate, the picked file's read |
| `Sources/ListPage.swift` | List, its row and its store (an `ObservableObject` made when the page opens and dropped when it goes away) |
| `Sources/Components.swift` | the choice of the tab form, the button (one place that maps Filled, Tonal and Plain to the system's styles), the avatar, the chip, the section title of the Text page, the footer, the title styles and the keyboard modifiers; the only file the pages share besides the plain ones |
| `Sources/ListModel.swift` | the List's rows as functions of their number (title, subtitle, initials, time, time section), the rows grouped by time with their entries, delete and the selection (plain Swift) |
| `Sources/Theme.swift` | the theme choice, a status line no page shows and the footer's placeholder text (plain Swift) |
| `Sources/SidebarPage.swift` | the sidebar's twelve rows, their symbols, the eleven page rows with their tile colours and counts, which rows have a twin page, and which row `--open` selects (plain Swift) |
| `Sources/HomeStrings.swift` | the words of Home and the Pages page (plain Swift) |
| `Sources/ControlsStrings.swift` | the Controls page's switches, filters, people, rows and sliders (plain Swift) |
| `Sources/TwinNavigation.swift` | the pushed pages, the iPhone's tabs with their symbols and root pages, where each page sits in the tab form, and where `--open` starts in the tab form and in the split view (plain Swift) |
| `Sources/FieldsModel.swift` | the echo line, the email check, Continue's rule and the words of Fields; it holds no password (plain Swift) |
| `Sources/TextSamples.swift` | the Text page's samples, card headers and paragraph (plain Swift) |
| `Sources/PlatformModel.swift` | the Platform page's words, a path's three values, the access words, the live update card's states, the capped read and the byte sum (plain Swift) |
| `Sources/OpenArgument.swift` | the parsing of `--open` (plain Swift) |
| `Info.plist` | the Catalyst bundle's keys; the `twin-ipa` and `twin-sim` routes set the iPhone keys on a copy of it |
| `Info-mac.plist` | the macOS bundle's keys: bundle id `dev.framebind.swiftuitwin.mac`, `LSMinimumSystemVersion` 13.0, no `UIDeviceFamily` |
| `Tests/` | `swift test` on the plain files; `RustSource.swift` reads the gallery's and the widgets' Rust source as text for the tests |

## Tests

`swift test` covers the plain Swift files, and reads the gallery's Rust sources to compare strings,
rows and order. Use a scratch path, or it leaves a `.build/` in this folder:

```sh
(cd benchmarks/apple-swiftui && DEVELOPER_DIR=/Applications/Xcode-beta.app/Contents/Developer \
  xcrun swift test --scratch-path ../../target/apple/twin-test)
```

## Differences from the gallery

| Where | Difference |
| --- | --- |
| Look | System controls, colors, text styles and glass; the gallery draws its own look |
| Images | None, so no hero photo or tiles |
| List | The system's row heights and selection (a click on the Mac, Edit on an iPhone) |
| Fields | SwiftUI has no read-only field and no revealed secure field: a `Text` and a plain `TextField` stand in |
| Secret fields on macOS | Masking on Done is not checked. A revealed field has no Secure Event Input |
| Controls | No tokens, top bar, search field, tab bar, checkbox or radio cards |
| Platform | Platform actions and values are not built. A hidden live update still shows its title |
