# Completing the partial and planned rows of the parity map

Date: 2026-11-15; updated 2026-11-16. A check of every row of [`flutter-parity.md`](flutter-parity.md) with status **Partial** (83) or **Planned** (83): what is really in the code, what exactly is missing, whether a document plans it, who finishes it, and in what order. (When first written the map had 85 Partial and 78 Planned rows, and 81 and 78 after the corrections; section 2 and the update below say what moved.)

**The four planning documents.** [`flutter-parity.md`](flutter-parity.md) says what exists, row by row. This file checks its Partial and Planned rows. [`parity-triage.md`](parity-triage.md) does the same for the Not planned rows. [`roadmap.md`](roadmap.md) is the one ordered plan: its §4.6 merges this file's blocking chains with the triage's missing primitives, its §4.7 ranks every row still to build, and its §8 holds the one list of decisions. This file's proposals (`R-CMP-n`) became roadmap items; section 12 maps them.

**Updated 2026-11-15, after the first version.** (1) Corrections C1 to C10 and borderline statuses B1, B2, B5 and B8 were applied to the parity map. `SizedBox`, `ConstrainedBox` and Licence became Done; Logging and the HTTP client became Not planned (now in the triage); Platform adaptation moved from Partial to Planned; and Gradients joined the Planned rows (spec §4.2). This file now covers exactly the map's 81 Partial and 78 Planned rows. (2) The maintainer decided that the framework team builds every capability itself, ranked by priority ([D-SCOPE-14](decisions.md#d-scope-14)). So "official" and "community" in the Who and Placement columns are merged into **package (ours)**: code in an opt-in package, built by the team. The Tier column gives each row's tier in roadmap §4.7. (3) Desktop rows follow [D-SCOPE-13](decisions.md#d-scope-13). (4) **Updated 2026-11-16**, after the maintainer's decisions (roadmap §8): eight rows joined as Planned from the triage (Text direction and RTL layout, Right-to-left locales, Text alignment, Nested navigators, Bundled fonts, Hot reload, Hot restart, CI and coverage); `Visibility` and the host contract moved from Planned to Partial (B6, B7, decided by D-SCOPE-19); Autofill left for the triage (fields receiving autofill, a proposed tier 3 item; the provider direction is roadmap R-OFF-23, with no Flutter row; D-PLUGIN-10). The image rows and variable row heights moved to tier 1 (D-SCOPE-20), bidirectional text to tier 2 (D-LAYOUT-04). This file covered exactly the map's 83 Partial and 83 Planned rows on that day; rows the map moved later are marked where they stand. The "release" priority was written when the release came after iOS; since 2026-11-16 it comes right after Android v1 (D-OSS-09), so for a tier 2 row "release" now reads "next, with tier 2"; the Tier column and roadmap §4.7 give the order.

## 1. Purpose and how to read it

**Purpose.** The parity map says what exists. This file says what it takes to finish each partial or planned row, under the maintainer's strategy of 2026-11-15: the framework ships a small, solid core (what nearly every app needs and what a package cannot do well), and the rest is built on the public API and shared as packages. So a "Planned" row is not automatically a core item any more. A second decision of the same day applies too: **Flutter is the parity reference for the phone platforms (Android, then iOS) only; desktop parity is measured against a desktop framework, in its own map.** Rows that are desktop-only or mainly for desktop are deferred to that map (section 6).

**How it was checked.** Every statement about what exists names a public item from `docs/public-api/*.txt` or a file and function. Each Partial row's "Check" column says how it was verified: `code` (the source was read), `list` (the public-API lists and the references), `docs` (documents only, for rows about measurements or the project). Each Planned row's citation was read in the cited document; the "Citation" column quotes it.

**Columns.**

| Column | Values |
| --- | --- |
| Map | `yes` (the row is right), `C<n>` (a correction, section 2.1), `B<n>` (a borderline status, section 2.2) |
| Who | core / package (ours): an opt-in package the framework team builds and keeps in its repository ("official" and "community" until 2026-11-15) / app |
| Size | S (one plan task or a few, one or two crates) / M (its own plan, or a design choice) / L (its own spec, new primitives, a dependency or a device check) |
| Need | all (nearly every app) / many / some / rare |
| Priority | now (tier 1, before the first release) / release (before the open-source release) / after / desktop (deferred to the desktop parity map, section 6) |
| Firmness | milestone (tied to a named milestone or "Next") / order (placed relative to other work, no milestone) / listed (named as planned, no order) / idea (a backlog limit line or a mention) |
| Design | spec (a spec section says how) / short (a few lines say how) / none (a line names it) |
| Placement flag | `out` (move out of the core, section 7) / `+` (more urgent under the package path) |
| Tier | The row's tier in roadmap §4.7 (1 now, 2 next, 3 later); "—" for app work and desktop rows |

Short names for documents follow the parity map: R1 to R11 (roadmap items in `2026-11-13-components-plugins-future`), CD §n (`2026-11-13-components-plugins-design`), BL ... (the backlog, the list of review findings), D-... (`decisions.md`), iOS §n, spec §n. "R-CORE-n" and the like are ids in `roadmap.md`.

## 2. Corrections to the parity map

Rows verified: all 85 rows that were Partial when this check ran; 35 against the source, 43 against the public-API lists and the references, 7 from documents only (measurements and project rows). All 78 Planned rows were checked against the cited documents. Ten rows need a correction (2.1) and eight have a borderline status (2.2). **Applied to the parity map on 2026-11-15:** C1 to C10, and B1, B2, B5 and B8. B3, B4, B6 and B7 were decided on 2026-11-16 (D-SCOPE-19): all four are Partial, since Done means a ready-made, tested piece exists; so B6 and B7 moved from Planned to Partial and B3 and B4 stayed Partial. C8 moved the HTTP client to Not planned (the app's); C4 moved Platform adaptation to Planned.

### 2.1 Corrections

| # | Row (area) | Map says | Evidence | Corrected wording |
| --- | --- | --- | --- | --- |
| C1 | Focus (`FocusNode`, `FocusScope`, `requestFocus`) (Text) | "No way to get a field's `ElementId` or move to the next field from code" | `View::build` returns the field's `ElementId`; writing `Env.focus` moves the focus; `building-an-app.md` §10 shows it; `crates/framebind-gallery/src/fields.rs` `focus_next` and `focus_target` do it | Gap: "No focus handle on `TextField`: keep the id from `View::build` and write `Env::focus` (building-an-app §10); no focus scopes." The same error is in the BL docs line and in roadmap R-CORE-9 |
| C2 | Hardware keys (`KeyboardListener`, `HardwareKeyboard`) (Gestures and input) | "Function and media keys not delivered to app code" | `BuildCx` has no key handler (`docs/public-api/framebind-core.txt`: only `on_activate` for Enter and Space, `on_context_key`); `App::key_event` is a host entry point; arrows move the focus (Extending §16) | Gap: "App code gets no key events outside a text field; arrows always move the focus; no function or media keys." Status stays Partial |
| C3 | Stylus (Gestures and input) | "`PointerKind::Pen` (stylus and eraser)" exists | `framebind-android/src/host/mod.rs` `pointer_kind` maps stylus and eraser to `PointerKind::Pen`; no handler in `framebind-core` passes the kind (`on_tap_at`, `on_pan`, `on_down` carry none) | Exists: "The host reports a pen as `PointerKind::Pen`; app handlers cannot tell it from a finger." |
| C4 | Platform adaptation (`Theme.platform`, `defaultTargetPlatform`) (Theming and adaptivity) | **Partial** | Nothing adapts per platform in the code; no platform value in `Env`; the "exists" cell names a plan (D-IOS-10) | Status **Planned**: "D-IOS-10, iOS §5.6: a host-set fling curve; a per-platform look is not planned (iOS §15.4)" |
| C5 | Disabled buttons (`onPressed: null`) (Widgets) | "`Button` is disabled while it has no `on_tap`" | `crates/framebind-widgets/src/button.rs` doc of `button`: the state is fixed when the button is built; "A disabled button looks the same as an enabled one (no dimmed style) and still shows its pressed colour" | Add: "fixed at build time; does not dim". Status stays Partial |
| C6 | Image filters and blur (Rendering) | Cites "Spec §4.3 lists a 'blur targets' budget" | Spec §4.3 is a budget table row. Spec §4.2 item 4: "Planned, not built: gradient fills and blur regions (no plan or roadmap item yet)" | Cite spec §4.2. Note for whoever owns the Not planned rows: the same sentence names gradient fills, which the Gradients row says no document mentions |
| C7 | Built-in widget strings (Internationalisation) | Cites "BL OSS 'Localised strings'" | The backlog's "Open-source preparation" section has no such item. BL 2d T6/T7: "Strings go through localisation once it exists"; `status.md` lists "Localised strings" under "Before the open-source release" | Cite BL 2d T6/T7 and `status.md`; add "no document plans a localisation mechanism or the locale in `Env`" |
| C8 | HTTP client (Storage, networking and data) | **Planned** for the framework | CD §5.3: the HTTPS transport was planned as one app's own; D-PLUGIN-08 | Either status **Not planned** (framework) with "the app's transport is planned (M2.5)", or keep Planned with "(app only)". Roadmap R-OFF-5 proposes an official package |
| C9 | On-device integration tests (`integration_test`) (Testing) | "iOS: XCUITest in iOS §16 (I4 to I10)" | iOS §16 does not list XCUITest; iOS §2.3 lists a `GalleryUITests/` target that "waits for a device"; nothing on Android | "iOS §2.3: a gallery UI-test target, waiting for a device; nothing planned on Android" |
| C10 | Autofill (`AutofillGroup`, `autofillHints`) (Text) | Spec §2 and D-SCOPE-08 plan it | Neither says whether "Android Autofill" means the app filling other apps (an autofill service) or the app's own fields receiving autofill, and neither plans framework API; the host gives autofill an empty structure on purpose (spec §7.3) | Add "(app work; direction and framework API not designed)". Roadmap R-APP-5 reads it as fields receiving autofill |

Citations that are too generous but keep the status by the map's own rule ("Planned: named in the roadmap, a spec or the backlog"): Scale and rotation, Scale and rotation animations, `Visibility`, Variable row heights and Bidirectional text cite known-limit lines from the backlog's documentation pass, whose intro says "what is below needs a decision or is feature work"; Video, Video player and Web view cite R4, which plans the embedding mechanism, not the players; Images on the canvas cites R1, which names no `Painter` call; `BottomAppBar` cites P3's "tabs and bottom bar", which means navigation, not a bar of actions; Desktop screen readers cites a backlog section title. The tables in section 9 mark each as "Generous".

### 2.2 Borderline statuses (decided: B1, B2, B5, B8 applied on 2026-11-15; B3, B4, B6, B7 Partial on 2026-11-16, D-SCOPE-19)

| # | Row | Today | Suggested | Why |
| --- | --- | --- | --- | --- |
| B1 | `SizedBox` | Partial | Done | `BuildCx::element` plus `bind_layout` with `LayoutStyle.width` and `height` in `Dimension::Dp` is a fixed-size box on the public API (Extending §5.2). The missing `Flex` options are a convenience |
| B2 | `ConstrainedBox`, `BoxConstraints` | Partial | Done | The same, with `min_width` to `max_height` |
| B3 | `GridView` (non-scrolling grids, `SliverGrid`) | Partial | Done for non-scrolling grids | Extending §5.3 has a compiled two-column grid; the lazy grid is its own row. Since 2026-12-26 `grid` is a ready-made piece (columns by count) and the lazy grid is Done |
| B4 | Implicit animations | Partial | Done | `spring(move \|\| target.get(), spec)` read inside `bind_visual` animates on every change; only named helpers are missing |
| B5 | Licence (Planned) | Planned | Done | Every framework crate declares `MIT OR Apache-2.0` through `[workspace.package]`; `LICENSE-MIT` and `LICENSE-APACHE` exist (D-OSS-04). Publishing is the Public repository row |
| B6 | `Visibility`, `Offstage` (Planned) | Planned | Partial | `bind_children` driven by a `memo` shows and hides a child today (Extending §3.6) |
| B7 | A host contract for new platforms (Planned) | Planned | Partial | `host-contract.md` exists and lists every host duty; the shared crate is I0 |
| B8 | Logging | Partial | Not planned (decided) | The remainder, free-form logs, is excluded by D-SEC-01; nothing is left to build |

The parity map's counts moved when C4, C8, B1, B2, B5 and B8 were applied; the summary below was recounted after that.
## 3. Summary

Recounted by a script on 2026-11-16, after the maintainer's decisions (on 2026-11-15 the counts were 81 Partial and 78 Planned rows).

### Partial rows (83)

| Measure | Count |
| --- | --- |
| Who finishes | core 63, package (ours) 16, app 4 |
| Size of the remainder | S 46, M 31, L 6 |
| Need | all 24, many 24, some 27, rare 8 |
| Priority | now 10, release 39, after 32, desktop 2 |
| Tier in roadmap §4.7 | 1: 36, 2: 15, 3: 26, none (app or desktop): 6 |
| Remainder named in a document older than `roadmap.md` (at least in part) | 36 |
| Remainder in no earlier document | 47 |
| Remainder decided against | 0 |

Every unplanned remainder now has a `roadmap.md` id (section 12 maps this file's proposals).

### Planned rows (83)

| Measure | Count |
| --- | --- |
| Firmness | milestone 31, order 39, listed 5, idea 8 ("order" includes the maintainer's decisions of 2026-11-16) |
| Design | spec 8, short 28, none 47 |
| Placement (first home named) | core 58, package (ours) 22, app 3 |
| Placement flags | move out of the core 18, more urgent under the package path 10, unchanged 55 |
| Need | all 24, many 41, some 18, rare 0 |
| Priority | now 27, release 25, after 24, desktop 7 |
| Tier in roadmap §4.7 | 1: 32, 2: 33, 3: 8, none (app or desktop): 10 |

Desktop rows (9: 2 Partial, 7 Planned) are deferred to the desktop parity map (section 6) and are left out of sections 4, 5 and 8.

## 4. Quick wins

Partial rows whose remainder is small and whose need is "all" or "many", grouped by the piece of work that finishes them, ranked by rows finished, then by need. Each piece is one plan task or a few.

| Rank | Work | Rows it finishes | Roadmap |
| --- | --- | --- | --- |
| 1 | `Flex` width, height, min and max options | 1: `Container` (`SizedBox` and `ConstrainedBox` are Done since B1 and B2) | R-CORE-9 |
| 2 | `Button::enabled(Signal<bool>)` with a dimmed look, and the core refusing taps on a disabled element | 2: Disabled buttons (`onPressed: null`); Disabled elements | R-CORE-9, R-CORE-10 |
| 3 | A helper and error text slot on `TextField` | 2: `TextFormField`, `Form` (validation, error text); Hint and helper text (`InputDecoration.hintText`, `helperText`, `errorText`) | R-CORE-9 |
| 4 | The window size in `Env` (the host already calls `App::set_viewport`) | 2: `MediaQuery` (size, padding, text scale, brightness); Responsive layout (`LayoutBuilder`, `MediaQuery.sizeOf`, breakpoints) | R-CORE-26 |
| 5 | Store bundle from the build script, and an app icon | 2: Android App Bundle; App icon and launch screen (`flutter_launcher_icons`, `flutter_native_splash`, packages) | R-APP-4 |
| 6 | Release baselines with a start-up measurement | 2: Release baselines; Startup time | R-DX-5 |
| 7 | A focus handle on `TextField` | 1: Focus (`FocusNode`, `FocusScope`, `requestFocus`) | R-CORE-9 |
| 8 | A public test constructor for `PluginCall` | 1: Native-side plugin tests | R-PKG-5 |
| 9 | Merging a subtree's semantics into one node (built 2026-12-15: `BuildCx::set_merge_semantics`) | 1: Merge and exclude (`MergeSemantics`, `ExcludeSemantics`) | R-CORE-10 |
| 10 | Animated scroll to an offset (built 2026-12-14: `ScrollHandle::animate_to`) | 1: `ScrollController` (offset, `jumpTo`, `animateTo`) | R-CORE-9 |
| 11 | An edit filter hook and a limit in characters (built 2026-12-17: the core's `EditFilter` with `BuildCx::set_edit_filter`, and `TextField::accept` and `TextField::max_chars` over it) | 1: Input formatters and max length (`inputFormatters`, `maxLength`) | R-CORE-9 |
| 12 | More `ColorRole`s (secondary, containers, error container) | 1: Colour schemes and Material 3 (`ColorScheme`) | R-CORE-15 |
| 13 | Lifecycle states beyond `Env::foreground` | 1: App lifecycle (`AppLifecycleListener`, `WidgetsBindingObserver`) | R-CORE-26 |
| 14 | A debug overflow warning | 1: Overflow handling (`OverflowBox`, `ClipRect`, the debug overflow stripe) | R-DX-3 |
| 15 | A separator option on `virtual_list`, or a documented pattern | 1: Separated lists (`ListView.separated`) | app work (not ranked) |
| 16 | Implicit animation helpers as a package (ours) | 1: Implicit animations (`AnimatedContainer`, `AnimatedOpacity`, `AnimatedPadding`, `TweenAnimationBuilder`) | R-OFF-13 |
| 17 | A shared permissions plugin | 1: Runtime permissions (`permission_handler`, community package) | R-OFF-3 |
| 18 | A device and package info package | 1: Device and package info (`device_info_plus`, `package_info_plus`, community) | R-OFF-14 |
| 19 | A segmented control (after the radio role) | 1: `SegmentedButton`, `ToggleButtons` | R-OFF-7 |
| 20 | A haptics package | 1: Haptics (`HapticFeedback`) | R-OFF-10 |

Total: **25 Partial rows** move to Done (27 when written; `SizedBox` and `ConstrainedBox` became Done by B1 and B2). Ranks 1 to 4 (7 rows) are the form and layout gaps an app's first screens meet; ranks 5 and 6 are milestone 4 work. Every quick win except rank 15 (app work) is in tier 1 of roadmap §4.7.
## 5. Planned but not anchored

Planned rows whose firmness is "listed" or "idea" and whose design is "none", desktop rows left out, ranked by need. No milestone and no design: promises nobody owns. `roadmap.md` has since given most of them an id, but still no milestone or design. On 2026-11-16 three rows left this list: `Visibility` (now Partial), Autofill (now Not planned, in the triage) and Bidirectional text (placed in tier 2 by D-LAYOUT-04). Variable row heights is tier 1 since then (D-SCOPE-20), and built since 2026-12-16 (`VirtualList::measured`).

| Rank | Row (area) | Need | Size | What it cites | Roadmap id |
| --- | --- | --- | --- | --- | --- |
| 1 | Scale and rotation animations (`ScaleTransition`, `RotationTransition`) (Animation) | many | S | Generous: the same BL docs limit line | R-CORE-13 |
| 2 | Arcs (`drawArc`) (Rendering and graphics) | many | M | OK: BL P2 "Add an arc (or a general path, filled and stroked) behind the `Backend` trait when a widget needs it"; D-RENDER-10 | R-CORE-13 |
| 3 | Built-in widget strings (`flutter_localizations`, `GlobalMaterialLocalizations`) (Internationalisation) | many | M | Wrong (C7): BL OSS has no "Localised strings" item; BL 2d T6/T7 says strings wait for localisation "once it exists" | R-CORE-17 |
| 4 | On-device integration tests (`integration_test`) (Testing) | many | M | Generous (C9): iOS §2.3 lists `GalleryUITests/` (XCUITest), "waits for a device"; I4 to I10 do not include it; nothing on Android | none (R-DX-6) |
| 5 | Paths (`Path`, `drawPath`) (Rendering and graphics) | many | L | OK: same BL P2 line, "a general path, filled and stroked" | R-CORE-13 |
| 6 | Scale and rotation (`Transform.scale`, `Transform.rotate`, `Matrix4`) (Rendering and graphics) | many | L | Generous: BL docs "`Transform` translates only" is a known-limit line ("needs a decision or is feature work") | R-CORE-13 |
| 7 | Variable row heights in a lazy list (Scrolling and lists; built 2026-12-16) | many | L | Generous: BL docs "`virtual_list` supports fixed row heights only" is a known limit | R-CORE-14 |
| 8 | `BottomAppBar` (Widgets: Material and Cupertino) | some | S | Generous: "tabs and bottom bar" means navigation; a bar of actions is not named | none |
| 9 | Image filters and blur (`ImageFilter.blur`, `BackdropFilter`) (Rendering and graphics) | some | L | Wrong place (C6): spec §4.3 is a budget row; spec §4.2 says "Planned, not built: gradient fills and blur regions (no plan or roadmap item yet)" | R-CORE-13 (decision) |
## 6. Deferred: desktop, to be compared against a desktop framework

Decided by the maintainer on 2026-11-15: Flutter is not the parity reference for desktop. Desktop parity is measured against a desktop framework, in a desktop parity map of its own. The rows below are desktop-only or mainly for desktop, so they are deferred to that map and marked "desktop" in the tables. They are not quick wins and are not counted in the blocking chains here. Where part of a row also serves phones or tablets (a hardware keyboard or a mouse on a phone or an iPad), that part stays in this check, as the third column says.

| Row (area) | Status | Deferred part, and the part that stays in this check |
| --- | --- | --- |
| Several app instances or windows (State and architecture) | Partial | Deferred: several windows are a desktop need. Stays: nothing (iPad scenes are a non-goal, iOS §1.4). |
| Keyboard shortcuts (`Shortcuts`, `Actions`, `Intent`, `CallbackShortcuts`) (Gestures and input) | Partial | Deferred: shortcut maps and menu bars. Stays: a hardware keyboard on a phone or tablet, served by the key handler of the Hardware keys row. |
| Mouse hover and cursors (`MouseRegion`, `SystemMouseCursors`) (Gestures and input) | Planned | Deferred: hover and cursor shapes. Stays: nothing (a mouse on a phone or iPad rarely needs hover; the iPad pointer is a non-goal, iOS §1.4). |
| Mouse buttons and right click (Gestures and input) | Planned | Deferred: secondary and middle buttons, right click. Stays: a mouse on a phone already clicks as a touch (`PointerKind::Mouse`). |
| Scroll wheel and trackpad (`PointerScrollEvent`, `PointerPanZoomStartEvent`) (Gestures and input) | Planned | Deferred: trackpad gestures and desktop wheel behaviour. Stays: a mouse wheel on an Android phone or tablet scrolling a `scroll_view` (small; folded into R-CORE-25). |
| Desktop screen readers (Narrator, Orca, VoiceOver on macOS) (Accessibility) | Planned | Deferred in full: Narrator, Orca, VoiceOver on macOS. |
| macOS (Platforms and distribution) | Planned | The platform stays planned (D-DESKTOP-01); what it must match is for the desktop parity map. |
| Windows (Platforms and distribution) | Planned | As macOS. |
| Linux (Platforms and distribution) | Planned | As macOS. |
| Fallback renderer (Performance and footprint) | Planned | Not deferred: the Android fallback (phones whose Vulkan driver fails) stays in this check; the Windows and Linux use stays planned platform work (D-RENDER-05). |

The desktop hosts (macOS, then Windows and Linux, D-DESKTOP-01) stay planned as before. The OpenGL fallback (D-RENDER-05) is not scheduled since 2026-11-19: it has the lowest priority, no date, and is looked at again only when a device or user shows Vulkan missing or broken; until then Vulkan 1.1 is required. What the desktop hosts must match is for the desktop parity map to say.

Rows in other statuses that the same deferral touches: the Not planned rows "Popovers and context menus", "`NavigationRail`", "iPad layouts, multiple windows, Split View" and the desktop parts of the Tooling rows.
## 7. Planned items to move out of the core

"Package (ours)" says where the code lives; under D-SCOPE-14 the team builds every package. Roadmap §5.2 resolves the rows where this file and the roadmap differed (the app bar, haptics, the image decoders); the maintainer decided the app bar and the pickers (packages, D-SCOPE-17) and the image decoders (D-RENDER-11) on 2026-11-16.

| Row (area) | Today's plan | Move to | Reason | What the core must keep or add |
| --- | --- | --- | --- | --- |
| Image formats (`dart:ui` codecs) (Rendering and graphics) | R1: decoders in the image work | the platform's own decoders, through the host (decided 2026-11-16, D-RENDER-11); Rust decoders only after the experiment in R-CORE-12 | No decoder ships in the app and the OS keeps them patched, and a decoder would add to an app size that is past its budget (spec §4.3) | The decoding interface and the texture primitive, cache and wipe rules |
| Network images and their cache (`Image.network`; `cached_network_image` package) (Rendering and graphics) | R1: "through a plugin" | package (ours) (fetch and disk cache) | The app chooses its transport and hosts (R1); a disk cache is policy | The memory cache and the image widget's loading and error states |
| Video (`video_player`, first-party package) (Rendering and graphics) | R4 example | package (ours) | Vendor codecs and players vary; roadmap §7 agrees | Embedded native views (R-PKG-8) |
| `AppBar` (Widgets: Material and Cupertino) | P3, in `framebind-widgets` | package (ours) with R-OFF-7 (differs from roadmap R-CORE-11) | Pure composition of public items: `row`, `text`, `icon_button`, `Role::Heading`, `Navigator::can_pop`, `Env::safe_area` | Nothing new |
| `BottomAppBar` (Widgets: Material and Cupertino) | P3 (generous reading) | app | A row of icon buttons | Nothing |
| `showDatePicker`, `DatePickerDialog` (Widgets: Material and Cupertino) | R2, in `framebind-widgets` | package (ours) (R-OFF-6, D-SCOPE-17) | Needs locale data the core does not carry | Overlay layer, numeric range and adjustable role, the locale in `Env` |
| `showTimePicker` (Widgets: Material and Cupertino) | R2 | package (ours) (R-OFF-6) | As the date picker | As the date picker |
| `SearchBar`, `SearchAnchor` (Widgets: Material and Cupertino) | P3 | package (ours) (R-OFF-7) | Composition of `text_field` and an icon | The overlay layer for a suggestions list |
| Chips (`Chip`, `FilterChip`, `InputChip`, `ChoiceChip`, `ActionChip`) (Widgets: Material and Cupertino) | P3 | package (ours) (R-OFF-7) | The component contract's own example is a chip | Nothing |
| Locale-aware pickers (Internationalisation) | R2 | package (ours), with the pickers | As above | The locale in `Env` |
| Camera (`camera`, first-party) (Platform integration) | R5 "framework plugins" | package (ours) (R-OFF-3) | Platform feature, not core; already planned as a separate plugin crate | Images; native views for a live preview |
| Image picker (`image_picker`, first-party) (Platform integration) | R5 | package (ours) (R-OFF-3) | As camera | Images |
| Web view (`webview_flutter`, first-party) (Platform integration) | R4 example | package (ours) | Roadmap §7 agrees | Embedded native views |
| Maps (`google_maps_flutter`, first-party) (Platform integration) | R9 | package (ours) | R9 itself: "good candidates for community plugins"; vendor SDKs and keys | Embedded native views; published crates |
| In-app purchase (`in_app_purchase`, first-party) (Platform integration) | R9 | package (ours) | Store SDKs with their own terms | Published crates and the listing |
| Video player (`video_player`, first-party) (Platform integration) | R4 example | package (ours) | As video | Embedded native views |
| Network image cache (Storage, networking and data) | R1 | package (ours) (disk part) | As network images | The memory cache |
| Secure storage, certificate pinning (Security and privacy) | CD §5.3; spec §7.3 | package (ours) (storage); the app's transport (pinning) | Pinning is a property of an HTTPS client, which lives with the app or R-OFF-5 | Nothing |

Also outside the core already, and confirmed: secure storage and biometrics (R-OFF-1), open URL and share (R-OFF-2), local notifications (R-OFF-3) are planned as separate plugin crates ("framework plugins", CD §5.3, R5); under the strategy they are packages (ours), not core. The HTTP client is app work (C8).

**More urgent under the package path** (flag `+`): embedded native views, the plugin generator, the Swift half of plugins, published releases, golden images (packages need to test pixels), numeric ranges (outside controls need them), the overlay layer (outside menus and sheets need it), arcs and paths (chart packages need them).

**Less urgent:** date and time pickers, maps, payments, camera and image picker: the team builds them in tiers 2 and 3 of roadmap §4.7, once the core gaps above close.
## 8. Blocking chains

Unbuilt items that the most Partial and Planned rows wait on, desktop rows left out. A row may wait on several blockers. **Roadmap §4.6 merges this table with the triage's missing primitives**, recounted by script and weighted by tier; use it for ordering. This table was updated on 2026-11-15 for the rows that moved (the `Flex` options now block only `Container`; the HTTP client left the thread-results row; gradient fills were added).

| Blocker | Rows waiting | Where planned | Rows |
| --- | --- | --- | --- |
| Missing accessibility roles: checkbox, radio, tab and tab list, menu and menu item, list box, adjustable | 10 | No document names them; R-CORE-11 says "where they need more than `Semantics.toggled` and `Role::Switch`"; the adjustable role is proposed in R-CORE-10 | `SegmentedButton`, `ToggleButtons`; `BottomNavigationBar`, `NavigationBar`; `TabBar`, `TabBarView`; `MenuAnchor`, `PopupMenuButton`; `DropdownButton`, `DropdownMenu`; `Checkbox`; `Radio`; `Slider`; `showDatePicker`, `DatePickerDialog`; `showTimePicker` |
| Texture primitive and image decoding | 9 | R1; tier 1 since 2026-11-16, the platform's decoders by default (R-CORE-12; D-SCOPE-20, D-RENDER-11) | Box decoration (`BoxDecoration`, `DecoratedBox`, `Container.decoration`); Images on the canvas (`drawImage`, `drawImageRect`); Image widget (`Image`, `Image.asset`, `Image.file`, `Image.network`, `Image.memory`); Image formats (`dart:ui` codecs); Image cache (`ImageCache`); Network images and their cache (`Image.network`; `cached_network_image` package); Network image cache; Camera (`camera`, first-party); Image picker (`image_picker`, first-party) |
| Window-level overlay layer | 8 | BL 2.5 UI, milestone 2.5 (R-CORE-4) | Modal routes and overlays (`Overlay`, `OverlayEntry`, `ModalRoute`); `MenuAnchor`, `PopupMenuButton`; `DropdownButton`, `DropdownMenu`; `BottomSheet`, `showModalBottomSheet`; `showDatePicker`, `DatePickerDialog`; `showTimePicker`; `SearchBar`, `SearchAnchor`; Locale-aware pickers |
| Numeric range, adjustable role, claimed keys, merge, core-refused disabled taps | 8 | BL P2 (range, disabled); the rest proposed in R-CORE-10 | Hardware keys (`KeyboardListener`, `HardwareKeyboard`); Merge and exclude (`MergeSemantics`, `ExcludeSemantics`); Disabled elements; `SegmentedButton`, `ToggleButtons`; Numeric ranges (`Semantics.value` with increase and decrease); `Slider`; `showDatePicker`, `DatePickerDialog`; `showTimePicker` |
| Arc, path and stroke primitives | 7 | BL P2 "when a widget needs it"; D-RENDER-10 (R-CORE-13); strokes in no plan | Circles and ovals (`drawCircle`, `drawOval`); Lines and polylines (`drawLine`, `drawPoints`); Clips (`clipRect`, `clipRRect`, `clipPath`, `ClipRRect`); Vector graphics (`flutter_svg` package; first-party `vector_graphics`); `CircularProgressIndicator`; Arcs (`drawArc`); Paths (`Path`, `drawPath`) |
| The iOS host (I0 to I8) | 7 | iOS spec §16 (R-IOS-1 to R-IOS-5) | Scroll physics per platform (`ScrollPhysics`, `ScrollBehavior`); Platform adaptation (`Theme.platform`, `defaultTargetPlatform`); iOS screen reader (VoiceOver); iOS side of plugins (Swift, Objective-C); Building iOS code without a device; A host contract for new platforms; iOS |
| Host lifetime and failure | 6 | BL 2.5 O-I4, O-I3, O-I7, milestone 2.5 (R-CORE-7); R-CORE-8 depends on it | Surviving configuration changes (activity recreation); Error handling (`FlutterError.onError`, `ErrorWidget.builder`); Wipe on lock (caches, atlases, scene); Sensitive clipboard copies; Platform views (`AndroidView`, `UiKitView`); Built-in widget strings (`flutter_localizations`, `GlobalMaterialLocalizations`) |
| Embedded native views | 6 | R4, after Android v1 (R-PKG-8) | Platform views (`AndroidView`, `UiKitView`); Video (`video_player`, first-party package); Web view (`webview_flutter`, first-party); Maps (`google_maps_flutter`, first-party); Video player (`video_player`, first-party); Camera (`camera`, first-party) |
| The locale in `Env` | 6 | No document plans it (R-CORE-17 proposes it; O-I4 decides `locale` in `configChanges`) | Built-in widget strings (`flutter_localizations`, `GlobalMaterialLocalizations`); Locale-aware pickers; `showDatePicker`, `DatePickerDialog`; `showTimePicker`; Bidirectional text (Arabic, Hebrew); Line breaking for CJK and Thai |
| Results from another thread delivered to the UI thread | 2 | Built (2026-11-19 note): `ui_channel` and `spawn`, milestone 2.5 part C (R-CORE-2, BL 2.5 O-I7); native comparison open, so both rows stay Partial until it is recorded | Async results (`FutureBuilder`, `StreamBuilder`); Background work (`Isolate`, `compute`) |
| Scale and rotation in `Transform` | 3 | BL docs limit line only (R-CORE-13) | Scale and rotation (`Transform.scale`, `Transform.rotate`, `Matrix4`); Scale and rotation animations (`ScaleTransition`, `RotationTransition`); Page transitions (`MaterialPageRoute`, `CupertinoPageRoute`, `PageRouteBuilder`) |
| The font-crate move with script itemisation | 3 | Built 2026-12-21 (R-OSS-4) | Mixed scripts in one run; Bidirectional text (Arabic, Hebrew); Variable fonts (`FontVariation`) |
| The window size in `Env` | 3 | In no plan (R-CORE-26) | `MediaQuery` (size, padding, text scale, brightness); Responsive layout (`LayoutBuilder`, `MediaQuery.sizeOf`, breakpoints); `LayoutBuilder` |
| Scroll phase and overscroll events | 3 | Built 2026-12-12 (R-CORE-25: `on_phase`) | Scroll notifications (`NotificationListener<ScrollNotification>`); Nested scrolling (`NestedScrollView`); `RefreshIndicator` (pull to refresh) |
| `Flex` size options | 1 | BL docs (R-CORE-9) | `Container` |
| Gradient fills | 2 | Spec §4.2, no item (R-CORE-13) | Gradients (`LinearGradient`, `RadialGradient`, `SweepGradient`); Box decoration (`BoxDecoration`, `DecoratedBox`, `Container.decoration`) |
| A shared test library | 3 | Proposed (R-DX-1); one helper in BL P2 | Widget tests (`testWidgets`, `WidgetTester`, `find`, `pumpWidget`); Accessibility tests (`ensureSemantics`, `meetsGuideline`); Guideline tests (`meetsGuideline`: tap targets, labels, contrast) |
| App and plugin wiring without framework edits | 3 | BL docs (R-PKG-2) | Plugin packages (federated plugins, `plugin_platform_interface`); Build and run (`flutter run`, `flutter build`); Release baselines |
| Offscreen render targets | 2 | In no plan (R-CORE-27) | Opacity (`Opacity`, `saveLayer` with alpha); Image filters and blur (`ImageFilter.blur`, `BackdropFilter`) |
| Installing a custom theme | 2 | BL P2; D-API-06 (R-CORE-15) | Theme data (`ThemeData`, `Theme.of`); Colour schemes and Material 3 (`ColorScheme`) |

Three blockers had no plan in any document before `roadmap.md`: the accessibility roles (10 rows), the locale in `Env` (6) and the window size in `Env` (3). The roles and the window size are planned for tier 1 since 2026-11-16 (D-SCOPE-16). The roles block more P3 widgets than the overlay layer does, and P3 is "before milestone 3".
## 9. The full tables

One section per area in the parity map's order. Partial rows first, then Planned rows. Names are exactly as in the parity map.

### Rendering and graphics

**Partial**

| Capability | Check | Map | Exact remainder | Planned? | Who | Workaround today | Size | Need | Priority | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Circles and ovals (`drawCircle`, `drawOval`) | list | yes | An ellipse: a path primitive, or an ellipse in the quad shader | Paths: BL P2 "a general path, filled and stroked" (R-CORE-13); ellipse not named | core | Circle: a square with `RADIUS.full`. Filled ellipse: an `IconData` path with `A` commands (one colour, fixed) | S | some | release | 3 |
| Lines and polylines (`drawLine`, `drawPoints`) | code | yes | Cap and join choice, dashes on `Painter::line` and `polyline` | In no plan (R-CORE-13) | core | Dashes as several `line` calls; a square cap as a small `fill_rect` | M | some | after | 3 |
| Clips (`clipRect`, `clipRRect`, `clipPath`, `ClipRRect`) | list | yes | An anti-aliased rounded-rect clip; a path clip | In no plan (R-CORE-12) | core | Keep content inside the rounded corners; no real fix | M | many | release | 1 |
| Opacity (`Opacity`, `saveLayer` with alpha) | code | yes | An offscreen layer composited with one alpha (group opacity) | In no plan (R-CORE-27, a decision) | core | Fade only children that do not overlap | L | some | after | 3 |
| Borders (`Border`, `BorderSide`, `ShapeBorder`) | list | yes | Per-side widths and colours; custom border shapes | In no plan | core | A canvas with one `Painter::line` per side | M | some | after | 3 |
| Box decoration (`BoxDecoration`, `DecoratedBox`, `Container.decoration`) | list | yes | Gradient fill; image fill; more than one shadow | Image: R1 (R-CORE-12, as a widget, not a fill); gradient: spec §4.2 "planned, not built", no item (R-CORE-13 decision) | core | None for gradients; stacked boxes for two shadows | M | many | release | 1 |
| Vector graphics (`flutter_svg` package; first-party `vector_graphics`) | code | yes | SVG read at run time (files, several colours, gradients); `IconData::new` takes `&'static` path data only | In no plan | package (ours) | One `IconData` constant per colour layer, stacked | L | some | after | 3 |

**Planned**

| Capability | Citation | Firmness | Design | Depends on (unbuilt) | Placement | Flag | Build it today? | Size | Need | Priority | Roadmap id | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Gradients (`LinearGradient`, `RadialGradient`, `SweepGradient`) | OK: spec §4.2 "Planned, not built: gradient fills and blur regions (no plan or roadmap item yet)" (moved from Not planned on 2026-11-15) | listed | none | Gradient fills in the quad primitive (a shader input and an instance field) | core | + | no: one colour per fill | M | many | release | R-CORE-13 | 2 |
| Arcs (`drawArc`) | OK: BL P2 "Add an arc (or a general path, filled and stroked) behind the `Backend` trait when a widget needs it"; D-RENDER-10 | idea | none | A new renderer primitive and shader | core | + | partly: `polyline` strokes; a static filled arc as `IconData` | M | many | release | R-CORE-13 | 2 |
| Paths (`Path`, `drawPath`) | OK: same BL P2 line, "a general path, filled and stroked" | idea | none | A path primitive (fill rule, stroke) | core | + | partly: `polyline`; static one-colour shapes as `IconData` | L | many | release | R-CORE-13 | 2 |
| Images on the canvas (`drawImage`, `drawImageRect`) | Generous: R1 plans "a texture primitive" and an `image(...)` widget; no `Painter` call is named | order | none | Texture primitive, decoders (R-CORE-12) | core | - | no | S | some | after | R-CORE-12 | 1 |
| Image filters and blur (`ImageFilter.blur`, `BackdropFilter`) | Wrong place (C6): spec §4.3 is a budget row; spec §4.2 says "Planned, not built: gradient fills and blur regions (no plan or roadmap item yet)" | listed | none | Offscreen render targets | core | - | no | L | some | after | R-CORE-13 (decision) | 3 |
| Scale and rotation (`Transform.scale`, `Transform.rotate`, `Matrix4`) | Generous: BL docs "`Transform` translates only" is a known-limit line ("needs a decision or is feature work") | idea | none | A transform matrix in `Scene`, shaders, hit testing and clips under rotation | core | - | partly: scaled drawing on a canvas; size through `bind_layout` | L | many | release | R-CORE-13 | 2 |
| Image widget (`Image`, `Image.asset`, `Image.file`, `Image.network`, `Image.memory`) | OK: R1 "an `image(...)` widget that shows PNG, JPEG and WebP pictures from the app bundle, a file or the network" | order | short | Texture primitive; decoders (new dependencies, threat model, fuzzing) | core | - | no | L | all | release | R-CORE-12 | 1 |
| Image formats (`dart:ui` codecs) | OK: R1 "PNG, JPEG and WebP"; D-RENDER-11 (2026-11-16): the platform's own decoders by default | order | short | A decoding interface on each host; Rust decoders only after the experiment | core (the interface; the platform decodes) | out | no | M | all | release | R-CORE-12 | 1 |
| Image cache (`ImageCache`) | OK: R1 "A picture cache with a memory budget and eviction" | order | short | Texture primitive | core | - | no | M | all | release | R-CORE-12 | 1 |
| Network images and their cache (`Image.network`; `cached_network_image` package) | OK in part: R1 "Network images go through a plugin"; no disk cache named | order | none | Image widget; an HTTP plugin (R-OFF-5) | package (ours) (fetch and disk cache) | out | no | M | many | after | R-CORE-12, R-OFF-5 | 2 |
| Video (`video_player`, first-party package) | Generous: R4 plans embedded native views and names video as an example; no player is planned | order | none | Embedded native views (R4) | package (ours) | out | partly: a full-screen player activity through a plugin | L | some | after | R-PKG-8 then roadmap §7 | 3 |
| Platform views (`AndroidView`, `UiKitView`) | OK: R4 "a widget that shows an Android view (WebView, a map, a video player) inside the GPU-drawn screen" | order | short | Host surface design (D-MEM-01: hardware acceleration off), R-CORE-7; method undecided | core | + | no: full-screen activities only | L | many | release | R-PKG-8 | 2 |

Notes. The canvas `Painter` has `fill_rect`, `stroke_rect`, `line`, `polyline`, `shadow`, `text`, `measure_text`, `icon` and `with_clip`; the scene has seven kinds (`Kind::Shadow`, `Glass`, `Quad`, `Picture`, `Line`, `Glyph`, `ColorGlyph`), and the Vulkan and Metal backends draw them all (`Glass` with the `glass` feature). Every Rendering remainder is a new primitive or a render target, so all of it is core; packages (charts, SVG, effects) build on it. Opacity is multiplied into each colour in `framebind-core/src/paint.rs`, which is why overlapping children show through.

### Layout

**Partial**

| Capability | Check | Map | Exact remainder | Planned? | Who | Workaround today | Size | Need | Priority | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Main and cross alignment (`MainAxisAlignment`, `CrossAxisAlignment`) | list | yes | Baseline alignment (needs a baseline from `Measure`) | In no plan (architecture §5: not supported) | core | Equal line heights and `Align::End` | M | some | after | 3 |
| `Wrap` | code | yes | Column wrap; `align-content`; `wrap-reverse` (`framebind-layout/src/flex.rs`: rows only) | Column wrap: BL P2 "Add it when a widget needs it" (R-CORE-14); the rest in no plan | core | Columns of rows built by hand | S | some | after | 3 |
| `Align`, `Center` | list | yes | Fractional alignment | In no plan | core | Two `spacer`s with `grow` weights (3 and 7 put a child at 30 %) | S | rare | after | 3 |
| `Container` | list | yes | Size, min, max and margin options on `Flex` (decoration gaps are the Box decoration row) | BL docs, same line (R-CORE-9) | core | An element with `bind_visual` and `bind_layout` | S | all | release | 1 |
| `FractionallySizedBox` | list | yes | A percentage child of a content-sized row sized from the row's width, not its content | BL P2 "percentage-width child" (fix not stated; R-CORE-14) | core | Give the row a width (Extending §5.5) | M | some | release | 3 |
| `LayoutBuilder` | list | yes | A builder that rebuilds a subtree when its size crosses a breakpoint | In no plan | core | `bind_children` driven by a `memo` over `BuildCx::frame_signal` | S | some | release | 3 |
| `MediaQuery` (size, padding, text scale, brightness) | list | yes | The window size in `Env` (the host already passes it to `App::set_viewport`) | In no plan (R-CORE-26) | core | The root element's `frame_signal` | S | many | release | 1 |
| `GridView` (non-scrolling grids, `SliverGrid`) | list | B3 | A grid helper (columns by count or by maximum width); by count: built 2026-12-25 (`grid`), by width: `virtual_grid` only | Columns by width in a grid that does not scroll: in no plan | `framebind-widgets` ([D-VIEW-17](decisions.md#d-view-17)) | `grid`, with a column count from `width_layout` | S | many | release | 2 |
| Overflow handling (`OverflowBox`, `ClipRect`, the debug overflow stripe) | list | yes | A debug warning when content overflows its box | In no plan (R-DX-3 is close) | core | Assert `layout_of` sizes in tests | S | many | release | 1 |
| `Visibility`, `Offstage` | list | B6 | A ready-made widget that shows or hides its child from a signal (the gallery's `shown_while` is private) | BL docs "No widget shows or hides its child from a signal" (R-CORE-9) | core | `bind_children` on a `memo` (Extending §3.6) | S | all | release | 1 |

**Planned**

| Capability | Citation | Firmness | Design | Depends on (unbuilt) | Placement | Flag | Build it today? | Size | Need | Priority | Roadmap id | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Text direction and RTL layout (`Directionality`, `TextDirection.rtl`) | OK: D-LAYOUT-04 (2026-11-16) "full support in tier 2", the start and end API in tier 1 | order | short | Logical start and end edges (tier 1); mirrored flex layout; bidi text (R-OSS-4, R-CORE-26) | core | - | no | L | some | after | R-CORE-18 | 2 |

### Scrolling and lists

**Partial**

| Capability | Check | Map | Exact remainder | Planned? | Who | Workaround today | Size | Need | Priority | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Separated lists (`ListView.separated`) | list | yes | A separator option on `virtual_list`, or a documented pattern | In no plan | app | A `divider` inside each row | S | many | after | — |
| `ScrollController` (offset, `jumpTo`, `animateTo`) | code | yes | Nothing since 2026-12-14 (`ScrollHandle::animate_to`): the row is Done | R-CORE-9 | `framebind-widgets` | yes: `ScrollHandle` | S | many | release | 1 |
| Scroll notifications (`NotificationListener<ScrollNotification>`) | list | yes | Nothing since 2026-12-12 (`on_phase`; overscroll in the offset signal): the row is Done | R-CORE-25 | `framebind-widgets` | yes: `ScrollView::on_phase` | S | some | release | 1 |
| Nested scrolling (`NestedScrollView`) | list | yes | Leftover scroll handed from an inner to an outer scroller | In no plan | core | Avoid nesting scrollers on the same axis | M | some | after | 3 |
| Scroll physics per platform (`ScrollPhysics`, `ScrollBehavior`) | code | yes | The iOS decay (the host-set fling curve, `Env::fling`, exists since D-ANIM-06) | D-IOS-10; iOS §5.6, §15.2; milestone I4 (R-IOS-3) | core | None (the in-tree spline; on Android the platform's scroller) | S | all | release | 2 |

**Planned**

| Capability | Citation | Firmness | Design | Depends on (unbuilt) | Placement | Flag | Build it today? | Size | Need | Priority | Roadmap id | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Variable row heights in a lazy list | Generous: BL docs "`virtual_list` supports fixed row heights only" is a known limit | built 2026-12-16 | plan | nothing | `framebind-widgets` | - | yes: `VirtualList::measured` (the row is Done) | L | many | release | R-CORE-14 | 1 |
| `RefreshIndicator` (pull to refresh) | OK: CD §5.4 "pull-to-refresh" in the group needed first | built 2026-12-25 | plan | nothing | `framebind-widgets` | - | yes: `refresh` (the row is Done) | M | many | now | R-CORE-11 | 1 |

### Widgets: Material and Cupertino

**Partial**

| Capability | Check | Map | Exact remainder | Planned? | Who | Workaround today | Size | Need | Priority | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Disabled buttons (`onPressed: null`) | code | C5 | `Button::enabled(Signal<bool>)` and a dimmed look; today the state is fixed at build time | BL docs "`Button` has no `enabled`" (R-CORE-9) | core | Rebuild the button through `bind_children`; it still does not dim | S | all | now | 1 |
| `SegmentedButton`, `ToggleButtons` | list | yes | A segmented control with a joined look and radio-group semantics | In no plan | package (ours) | A `row` of `button`s with `Button::selected` | S | many | after | 1 |
| `TextFormField`, `Form` (validation, error text) | list | yes | An error and helper slot on `TextField`; a form validation helper | Slot: BL docs "`TextField` has no error or helper text slot" (R-CORE-9); helper: in no plan | core | A `text` in `ColorRole::Danger` plus `announce` (building-an-app §10) | S | all | release | 1 |
| `SimpleDialog` | list | yes | An option-list dialog | In no plan | app | `dialog` with a `column` of buttons as body | S | some | after | — |
| `CircularProgressIndicator` | list | yes | A determinate ring (needs an arc) | BL P2 arc (R-CORE-13) | core | `progress_bar` for a value; `spinner` for waiting | S | many | release | 2 |
| Icon set (`Icons`, `CupertinoIcons`) | list | yes | A larger icon set | In no plan | package (ours) | Own `IconData` constants (Extending §10) | S | all | after | 2 |

**Planned**

| Capability | Citation | Firmness | Design | Depends on (unbuilt) | Placement | Flag | Build it today? | Size | Need | Priority | Roadmap id | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `AppBar` | OK: CD §5.4 "app bar" | milestone | none | Nothing | package (ours) (proposed; roadmap keeps it in core) | out | yes: `row`, `text`, `icon_button`, `Role::Heading`, `Navigator::can_pop` | S | all | now | R-CORE-11 | 1 |
| `BottomNavigationBar`, `NavigationBar` | OK: CD §5.4 "tabs and bottom bar" | milestone | `tab_bar` (built, 2026-12-10; buttons with `selected`, no tab roles) | Tab roles in `Role` (none today) | core | - | partly: buttons with `selected`, announced as buttons | M | many | now | R-CORE-11 | 1 |
| `BottomAppBar` | Generous: "tabs and bottom bar" means navigation; a bar of actions is not named | idea | none | Nothing | app | out | yes: a `row` of `icon_button`s | S | some | after | none | — |
| `TabBar`, `TabBarView` | OK: CD §5.4 "tabs" | milestone | none | Tab roles; swiping between pages needs a page view (Not planned) | core | - | partly: buttons plus `bind_children`, no swipe | M | many | now | R-CORE-11 | 1 |
| `MenuAnchor`, `PopupMenuButton` | OK: CD §5.4 "menu / dropdown" | milestone | none | Overlay layer (R-CORE-4); menu roles | core | - | partly: `set_on_top`, no window placement | M | many | now | R-CORE-11 | 1 |
| `DropdownButton`, `DropdownMenu` | OK: CD §5.4 "menu / dropdown" | milestone | none | Overlay layer; list-box roles | core | - | partly: as menus | M | many | now | R-CORE-11 | 1 |
| `Checkbox` | OK: CD §5.4 "checkbox" | milestone | `checkbox` (built, 2026-12-14, essentials task W3; the tristate through `mixed`; built, not measured) | Nothing (`Role::Checkbox`, `Semantics.toggled` and `mixed` exist) | core | - | yes | S | all | now | R-CORE-11 | 1 |
| `Radio` | OK: CD §5.4 "radio" | milestone | `radio_group` and `radio` (built, 2026-12-14, essentials task W4; one Tab stop entered at the chosen radio; built, not measured) | Nothing (`Role::RadioGroup`, `Role::Radio`, `Semantics.toggled` and `position` exist) | core | - | yes | S | many | now | R-CORE-11 | 1 |
| `Switch` | OK: CD §5.4 "switch" | milestone | `switch` and `switch_row` (built, 2026-12-10) | Nothing (`Role::Switch`, `Semantics.toggled` exist) | core | - | yes | S | all | now | R-CORE-11 | 1 |
| `Slider` | OK: R2 "Slider, date picker, time picker / After milestone 3" | order | `slider` (built, 2026-12-15, essentials task W5; one thumb, continuous or stepped; keys and services through `on_adjust`; built, not measured) | Nothing (`Role::Slider`, `Semantics.range` and `BuildCx::on_adjust` exist) | core | - | yes | M | many | after | R-CORE-22 | 2 |
| `showDatePicker`, `DatePickerDialog` | OK: R2 | order | short | Overlay layer, locale in `Env` (no plan), R-CORE-10 | package (ours) | out | partly: no locale without a plugin | M | many | after | R-OFF-6 | 2 |
| `showTimePicker` | OK: R2 | order | short | Same as the date picker | package (ours) | out | partly | M | many | after | R-OFF-6 | 2 |
| `SearchBar`, `SearchAnchor` | OK in part: CD §5.4 "search field"; no suggestions view | milestone | `search_field` (built, 2026-12-10; no suggestions view) | Suggestions need the overlay layer | package (ours) | out | yes: `text_field` with `EnterAction::Search` and an icon | S | many | now | R-OFF-7 | 1 |
| Chips (`Chip`, `FilterChip`, `InputChip`, `ChoiceChip`, `ActionChip`) | OK: CD §5.4 "chip (tags)" | milestone | `chip` and `chip_row` (built, 2026-12-10; the filter chip only) | Nothing | package (ours) | out | yes: the component contract's chip example | S | many | now | R-OFF-7 | 1 |
| `BottomSheet`, `showModalBottomSheet` | OK: CD §5.4 "bottom sheet" | milestone | none | Overlay layer (R-CORE-4) | core | - | partly: absolute position with a pan; no window layer | M | many | now | R-CORE-11 | 1 |

Notes. `Role` has 11 variants (`Button`, `Dialog`, `Group`, `Heading`, `Image`, `Label`, `List`, `ListItem`, `ProgressIndicator`, `ScrollView`, `Switch`). Only `switch` and `switch_row` use `Role::Switch`. A checkbox, radio, tab bar, menu or dropdown built today is announced with the wrong role, which is why section 8 lists the roles as the largest unplanned blocker. Roadmap §3 says "the roles exist" for switch, checkbox, radio and dropdown; only the switch's does. Update 2026-12-12: ten roles are added (`Checkbox`, `RadioGroup`, `Radio`, `Slider`, `TabList`, `Tab`, `Menu`, `MenuItem`, `ListBox`, `ListBoxOption`), so `Role` has 21 variants; the widgets that use them come later.

### Text

**Partial**

| Capability | Check | Map | Exact remainder | Planned? | Who | Workaround today | Size | Need | Priority | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Max lines and ellipsis (`maxLines`, `TextOverflow.ellipsis`) | code | yes | Fade and clip overflow choices | In no plan | core | `Visual::clip` with a fixed height | S | rare | after | 3 |
| Variable fonts (`FontVariation`) | code | yes | Axes chosen by the app; `opsz` (CFF2 faces load since 2026-12-21, R-OSS-4) | `opsz`: iOS §15.2 (R-IOS-4); app axes: in no plan (D-TEXT-01: system fonts) | core | None | M | rare | after | 3 |
| Input formatters and max length (`inputFormatters`, `maxLength`) | code | yes | A counter option (the core's `EditFilter` with `BuildCx::set_edit_filter` filters each insertion and limits it in characters, and `TextField::accept` and `TextField::max_chars` are its options, built 2026-12-17, essentials tasks C6 and W7; the gallery shows a counter from a memo) | R-CORE-9 | core | A memo over the buffer for the counter; rewrite in `on_change` | S | many | release | 1 |
| Focus (`FocusNode`, `FocusScope`, `requestFocus`) | code | C1 | A focus handle on `TextField`; focus scopes | BL docs line (R-CORE-9); the line is inaccurate (C1) | core | Build the field with `View::build`, keep the id, write `Env::focus` (gallery `fields.rs`) | S | all | release | 1 |
| Hint and helper text (`InputDecoration.hintText`, `helperText`, `errorText`) | list | yes | Helper and error text on `TextField` | BL docs (R-CORE-9) | core | A `text` under the field | S | all | release | 1 |
| Line breaking for CJK and Thai | code | yes | Dictionary breaking for Thai, Lao, Khmer, Myanmar | D-TEXT-04 "revisit when localisation adds such a script" (conditional) | core | None | M | rare | after | 3 |

**Planned**

| Capability | Citation | Firmness | Design | Depends on (unbuilt) | Placement | Flag | Build it today? | Size | Need | Priority | Roadmap id | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Mixed scripts in one run | OK: BL OSS "Script itemisation: split font runs at script changes (UAX #24)", with the font-crate move | order | short | Built 2026-12-21: each run is shaped with its own script (`fallback/script/mod.rs`), on `harfrust` (R-OSS-4) | core | - | no | M | many | release | R-OSS-4 | 2 |
| Text alignment (`TextAlign`: start, end, center, justify) | OK: D-SCOPE-20 (2026-11-16) "paragraph alignment" in tier 1 | order | short | Nothing | core | - | partly: a `Flex` centres a one-line text box | S | many | now | R-CORE-29 | 1 |
| Bundled fonts (`pubspec.yaml` `fonts:`, `fontFamily`) | OK: D-TEXT-08 (2026-11-16) "apps may ship their own font, as an opt-in" | listed | none | A font family in `TextStyle`; shipped fonts through the hostile-font checks (D-SEC-05) | core | - | no: `Font::from_bytes` exists, `TextStyle` has no family | M | many | after | R-CORE-16 | 2 |
| Bidirectional text (Arabic, Hebrew) | Generous: BL docs "Text is laid out left to right only" is a limit; D-TEXT-02 cost; D-LAYOUT-04 (2026-11-16) places it in tier 2 | order | none | R-OSS-4; a bidi algorithm (new dependency); caret rules | core | - | no | L | some | after | R-CORE-18 | 2 |

Notes. `text_field` and `secret_field` take a `Signal<EditBuffer>`, so `EditBuffer::with_max_len` (bytes) already limits a field. Focus: see C1.

### State and architecture

**Partial**

| Capability | Check | Map | Exact remainder | Planned? | Who | Workaround today | Size | Need | Priority | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Inherited values (`InheritedWidget`, `InheritedModel`, `Provider.of`) | list | yes | Nothing: `provide` and `inherited` (built, 2026-12-16, essentials task C5; built, no native comparison: not a visible capability) look a value up by type through the owner scopes | R-CORE-9 ([D-VIEW-14](decisions.md#d-view-14)) | core | - | M | many | release | 2 |
| App lifecycle (`AppLifecycleListener`, `WidgetsBindingObserver`) | list | yes | More states than `Env::foreground` (inactive, hidden) | In no plan | core | An `effect` on `Env::foreground` | S | many | release | 1 |
| Async results (`FutureBuilder`, `StreamBuilder`) | list | yes | The native comparison of part C (AGENTS.md rule 17); no generic future or stream builder. A result from any thread delivered to a signal is built: `ui_channel`, `spawn` | Built: milestone 2.5 part C (R-CORE-2, BL 2.5 O-I7), native comparison open (task 8 of the part C plan) | core | `spawn` or `ui_channel`, setting a signal in `done` or `on_value` (Extending §8.3) | M | all | now | 1 |
| Background work (`Isolate`, `compute`) | list | yes | The native comparison of part C (AGENTS.md rule 17). A wake of the UI thread from another thread is built: `UiSender::send` and `spawn` wake the host through `App::set_wake` | Built: milestone 2.5 part C, BL 2.5 O-I7 "A designed channel from core threads to the UI thread" (R-CORE-2), native comparison open (task 8 of the part C plan) | core | `spawn`, or a worker thread with a `ui_channel` sender | M | all | now | 1 |
| Error handling (`FlutterError.onError`, `ErrorWidget.builder`) | code | yes | Fatal state to the host, a failure screen, an app error hook | BL 2.5 O-I3 (R-CORE-7) | core | None for panics | M | all | now | 1 |
| Several app instances or windows | code | yes | Several windows in one host | In no plan (desktop specs to decide; iPad scenes a non-goal, iOS §1.4) | core | None | L | rare | desktop | — |

### Navigation and routing

**Partial**

| Capability | Check | Map | Exact remainder | Planned? | Who | Workaround today | Size | Need | Priority | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Page transitions (`MaterialPageRoute`, `CupertinoPageRoute`, `PageRouteBuilder`) | list | yes | Custom transitions; a per-platform transition | Per-platform: iOS §17 R7 (a recommendation); custom: in no plan (R-CORE-19 proposed) | core | None inside `navigator` | M | many | after | 2 |
| Returning a result (`Navigator.pop(result)`) | list | yes | A result passed back on pop | In no plan (R-CORE-19 proposed) | core | Pass a `Signal` to the pushed screen | S | many | after | 2 |
| Surviving configuration changes (activity recreation) | code | yes | A process-scoped host; `locale` and `layoutDirection` still recreate the activity (`density` is already listed in the manifest) | BL 2.5 O-I4 (R-CORE-7) | core | None | L | all | now | 1 |

**Planned**

| Capability | Citation | Firmness | Design | Depends on (unbuilt) | Placement | Flag | Build it today? | Size | Need | Priority | Roadmap id | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Modal routes and overlays (`Overlay`, `OverlayEntry`, `ModalRoute`) | OK: BL 2.5 UI "A window-level overlay layer: dialogs, snackbars and menus placed against the window" | milestone | short | Nothing | core | + | partly: `set_on_top`; the scrim covers the window | M | all | now | R-CORE-4 | 1 |
| Nested navigators (`Navigator` in a tab, `StatefulShellRoute`) | OK: D-SCOPE-20 (2026-11-16) "nested navigation (tabs with their own stacks)" in tier 1 | order | short | Navigator hooks: back routed to the active nested stack | core | - | no: one navigator per app (building-an-app §7) | M | many | now | R-CORE-19 | 1 |

### Animation

**Partial**

| Capability | Check | Map | Exact remainder | Planned? | Who | Workaround today | Size | Need | Priority | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Implicit animations (`AnimatedContainer`, `AnimatedOpacity`, `AnimatedPadding`, `TweenAnimationBuilder`) | code | B4 | Named helpers (position, padding, colour); a child shown and hidden (`framebind_motion::animated_show`, 2026-12-15) and an animated size (`animated_size`, 2026-12-16) are built | R-OFF-13 | package (ours) | `spring` or `tween` with a target closure, read inside `bind_visual` | S | many | after | 1 |
| Tweens and curves (`Tween`, `CurvedAnimation`, `Curves`) | list | yes | Custom curves (cubic Bezier or a function) beside the four `Easing` values | In no plan (R-CORE-21 proposed) | core | A `ticker` with the app's own curve | S | some | release | 3 |
| Physics (`SpringSimulation`, `FrictionSimulation`, `GravitySimulation`) | list | yes | A public friction or decay simulation | In no plan | core | `SpringConfig::step` is public; friction by hand in a `ticker` | S | some | after | 3 |
| Staggered animations (`Interval`) | list | yes | An interval helper on one timeline | In no plan | app | `after` timers plus tweens | S | some | after | — |
| Animated layout (`AnimatedSize`, `AnimatedPositioned`, `AnimatedAlign`) | code | yes | Named helpers for a position and an alignment; an animated size is built (`framebind_motion::animated_size`, 2026-12-16; built, not measured) | In no plan (R-CORE-21 proposed) | package (ours) | `bind_layout` reading an `Animated` | S | some | after | 3 |

**Planned**

| Capability | Citation | Firmness | Design | Depends on (unbuilt) | Placement | Flag | Build it today? | Size | Need | Priority | Roadmap id | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Scale and rotation animations (`ScaleTransition`, `RotationTransition`) | Generous: the same BL docs limit line | idea | none | Scale and rotation in `Transform` | core | - | partly: size through `bind_layout` | S | many | release | R-CORE-13 | 2 |
| Refresh-rate control (`FlutterView.display`, platform hints) | OK: R11 "A frame-rate hint for the display / Right after P2" | milestone | short | Nothing | core | - | no | M | all | now | R-CORE-1 | 1 |
| Reduce motion (`MediaQuery.disableAnimations`) | OK: BL P2 "Pass it from the host like the font scale"; D-IOS-12 `Env::reduce_motion` | milestone | short | Nothing | core | - | partly: `Env::reduce_motion` on Android, read by the dialog; the other built-in widgets still animate | S | all | now | R-CORE-6 | 1 |

### Gestures and input

**Partial**

| Capability | Check | Map | Exact remainder | Planned? | Who | Workaround today | Size | Need | Priority | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Raw pointer events (`Listener`) | list | yes | Move, up and cancel handlers with pointer id and kind | In no plan (R-CORE-20 proposed) | core | `on_pan` with `Axis::Both` after the slop | M | some | after | 3 |
| Ink ripple (`InkWell`, `InkRipple`) | list | yes | A ripple effect | In no plan | package (ours) | `on_tap_at` plus a canvas circle driven by a `tween` | S | some | after | 3 |
| Keyboard shortcuts (`Shortcuts`, `Actions`, `Intent`, `CallbackShortcuts`) | code | yes | An app shortcut map (needs key events in app code, see C2) | In no plan (R-CORE-20 proposed) | core | None | M | some | desktop | — |
| Focus traversal (`FocusTraversalGroup`, `FocusTraversalOrder`) | list | yes | Custom order and traversal groups | In no plan | core | Order the tree; set `Env::focus` by hand | M | some | after | 3 |
| Hardware keys (`KeyboardListener`, `HardwareKeyboard`) | code | C2 | A key handler for a focused element (claim arrows, Home, End); function and media keys | In no earlier document; claiming keys is proposed in R-CORE-10 | core | None outside a text field | M | some | release | 2 |
| Stylus (`PointerDeviceKind.stylus`, pressure, tilt; Scribble) | code | C3 | Pointer kind, pressure and tilt passed to app handlers; handwriting | In no plan | core | None | M | rare | after | 3 |
| Haptics (`HapticFeedback`) | code | yes | An app haptics call | In no plan (R-CORE-20 proposed in core) | package (ours) | An app-local plugin calling `performHapticFeedback` through `PluginHost.activity` | S | many | after | 1 |

**Planned**

| Capability | Citation | Firmness | Design | Depends on (unbuilt) | Placement | Flag | Build it today? | Size | Need | Priority | Roadmap id | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Mouse hover and cursors (`MouseRegion`, `SystemMouseCursors`) | OK: BL 2d O-M26 "No hover, button or wheel input yet ... Needed for desktop"; D-DESKTOP-02 | order | none | Desktop hosts | core | - | no | M | some | desktop | R-DESK-1 | — |
| Mouse buttons and right click | OK: BL 2d O-M26 | order | none | Desktop hosts | core | - | no | S | some | desktop | R-DESK-1 | — |
| Scroll wheel and trackpad (`PointerScrollEvent`, `PointerPanZoomStartEvent`) | OK: BL 2d O-M26 | order | none | Desktop hosts | core | - | no | M | some | desktop | R-DESK-1 | — |

Notes. App handlers: `on_tap`, `on_tap_at`, `on_press_change`, `on_double_tap_at`, `on_long_press`, `on_long_press_at`, `on_long_press_drag`, `on_pan`, `on_down`, `on_activate`, `on_context_key`, `on_back`, `accessibility_action`, `on_scroll_page`. None receives a key or a pointer kind (C2, C3).

### Theming and adaptivity

**Partial**

| Capability | Check | Map | Exact remainder | Planned? | Who | Workaround today | Size | Need | Priority | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Theme data (`ThemeData`, `Theme.of`) | code | yes | Theme constructors and a way to install a theme (`theme(dark)` returns constants) | BL P2 theme-token structs; D-API-06 (R-CORE-15) | core | Own widgets with own colours; override `bind_visual` | M | all | release | 2 |
| Colour schemes and Material 3 (`ColorScheme`) | list | yes | More roles than the 11 `ColorRole`s (secondary, containers, error container) | In no plan | core | Own colours in own widgets | S | many | release | 1 |
| Per-widget themes (`FilledButtonTheme`, `Theme` on a subtree) | code | yes | A theme per widget kind (one kind's tokens alone); one widget and a subtree are built (`theme_override`, 2026-12-18) | R-CORE-15 (overrides built) | core | `theme_override` with an `adjust` that changes only the roles that kind reads | S | some | after | 2 |
| Responsive layout (`LayoutBuilder`, `MediaQuery.sizeOf`, breakpoints) | list | yes | The window size in `Env`; breakpoint helpers are app code | In no plan (R-CORE-26) | core | The root's `frame_signal` | S | many | release | 1 |
| System bars (`SystemChrome.setSystemUIOverlayStyle`, `setEnabledSystemUIMode`) | code | yes | App control of bar icon style; immersive mode | In no plan | package (ours) | An app-local plugin on `PluginHost.activity` (the host resets the bar style on a dark-mode change) | S | some | after | 3 |

**Planned**

| Capability | Citation | Firmness | Design | Depends on (unbuilt) | Placement | Flag | Build it today? | Size | Need | Priority | Roadmap id | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Platform adaptation (`Theme.platform`, `defaultTargetPlatform`) | C4 (moved from Partial on 2026-11-15): D-IOS-10, iOS §5.6 "a host-set fling curve"; a per-platform look is not planned (iOS §15.4) | milestone | spec | The iOS host (I4); a platform value in `Env` | core | - | no | S | all | release | R-IOS-3, R-CORE-26 | 2 |

### Accessibility

**Partial**

| Capability | Check | Map | Exact remainder | Planned? | Who | Workaround today | Size | Need | Priority | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Merge and exclude (`MergeSemantics`, `ExcludeSemantics`) | list | yes | Nothing: `BuildCx::set_merge_semantics` (built, 2026-12-15, essentials task C4; built, no native comparison: not a visible capability) merges a subtree into one node | R-CORE-10 | core | - | S | many | release | 1 |
| Disabled elements | list | yes | The core refusing taps on a disabled element | BL P2 "Consider making the core refuse" (an open decision; R-CORE-10) | core | Each widget drops its own handlers | S | all | release | 1 |
| Guideline tests (`meetsGuideline`: tap targets, labels, contrast) | code | yes | A public checker: tap targets, labels, contrast | In no plan (R-DX-1 proposed) | package (ours) | Own asserts over `App::accessibility_tree` and `layout_of` | M | many | release | 2 |

**Planned**

| Capability | Citation | Firmness | Design | Depends on (unbuilt) | Placement | Flag | Build it today? | Size | Need | Priority | Roadmap id | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| iOS screen reader (VoiceOver) | OK: iOS §9.2 "The plan: `accesskit_ios`"; D-IOS-15; milestone I9 | milestone | spec | iOS host I0 to I8 | core | - | no | M | all | release | R-IOS-6 | 2 |
| Desktop screen readers (Narrator, Orca, VoiceOver on macOS) | Generous: the backlog's section title "desktop and iOS accessibility adapters"; its items are checks for when adapters arrive | order | none | Desktop hosts | core | - | no | M | all | desktop | R-DESK-4 | — |
| Numeric ranges (`Semantics.value` with increase and decrease) | OK: BL P2 "Add an optional range (min, max, now) mapped to accesskit's numeric value" | milestone | short | The patched Android adapter's range mapping | core | + | partly: string value plus Increase and Decrease actions | M | many | release | R-CORE-10 | 1 |
| Reduce motion (`MediaQuery.disableAnimations`) | OK: BL P2; D-IOS-12 | milestone | short | Nothing | core | - | partly: as above | S | all | now | R-CORE-6 | 1 |

### Internationalisation

**Planned**

| Capability | Citation | Firmness | Design | Depends on (unbuilt) | Placement | Flag | Build it today? | Size | Need | Priority | Roadmap id | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Built-in widget strings (`flutter_localizations`, `GlobalMaterialLocalizations`) | Wrong (C7): BL OSS has no "Localised strings" item; BL 2d T6/T7 says strings wait for localisation "once it exists" | idea | none | Locale in `Env` (O-I4 decision); string tables | core | - | no | M | many | release | R-CORE-17 | 2 |
| Locale-aware pickers | OK: R2 "follow the system locale for week start and 12/24-hour time" | order | short | Locale in `Env` (no plan); the pickers | package (ours) | out | partly: a locale plugin (Extending §7.3) | M | many | after | R-OFF-6 | 2 |
| Right-to-left locales | OK: D-LAYOUT-04 (2026-11-16) "full support in tier 2" | order | none | Bidi text and mirrored layout; the locale in `Env` | core | - | no | L | some | after | R-CORE-18 | 2 |

### Platform integration

**Partial**

| Capability | Check | Map | Exact remainder | Planned? | Who | Workaround today | Size | Need | Priority | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Message codec (`StandardMessageCodec`, `JSONMessageCodec`, `BinaryCodec`) | list | yes | Maps and typed records | R3 generator (R-PKG-7) | core | Maps as lists of pairs | M | all | release | 1 |
| Plugin packages (federated plugins, `plugin_platform_interface`) | code | yes | Wiring without editing framework files; publishing; a listing | BL docs "A second app cannot be wired in" (R-PKG-2); R7 (R-PKG-4); R6/R7 (R-PKG-1) | core | Extending §13.2 by hand | L | all | release | 1 |
| Runtime permissions (`permission_handler`, community package) | code | yes | A shared permissions plugin for app code | R5 "a shared permissions plugin" (R-OFF-3) | package (ours) | Ask in each plugin's Kotlin half (`PluginHost.requestPermission`) | S | many | after | 1 |
| Device and package info (`device_info_plus`, `package_info_plus`, community) | code | yes | A maintained package | In no plan (roadmap §7: community) | package (ours) | Copy the demo plugin's `info` call | S | many | after | 1 |

**Planned**

| Capability | Citation | Firmness | Design | Depends on (unbuilt) | Placement | Flag | Build it today? | Size | Need | Priority | Roadmap id | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Type-safe generated bindings (Pigeon, first-party) | OK: R3 "Code generator for plugin interfaces / After Android v1, before the open-source release" | order | short | Real plugins first (R-OFF-1, R-OFF-2) | core (tooling) | + | no: encode by hand | M | all | release | R-PKG-7 | 1 |
| Background task queues (`makeBackgroundTaskQueue`) | OK: R10 "With milestone 2.5 (its HTTPS transport)" | milestone | short | Nothing beyond P1 | core | - | partly: own executor in the Kotlin half; cancel still waits | M | many | now | R-CORE-3 | 1 |
| iOS side of plugins (Swift, Objective-C) | OK: R8; iOS §10; milestone I8 | milestone | spec | iOS host I0 to I7 | core | + | no | M | all | release | R-IOS-5 | 2 |
| Camera (`camera`, first-party) | OK: R5 "Camera, image picker, permissions, notifications plugins / After Android v1" | order | short | Images (R1); live preview needs native views (R4) | package (ours) | out | partly: the system camera through `startForResult`; no display | L | some | after | R-OFF-3 | 3 |
| Image picker (`image_picker`, first-party) | OK: R5 | order | short | Images (R1) | package (ours) | out | partly: a picked URI; no display | M | many | after | R-OFF-3 | 2 |
| Secure storage (`flutter_secure_storage`, community) | OK: CD §5.3 "Secure storage (Keystore) and biometrics / 1d" | milestone | spec | R-CORE-3; key-storage design approval | package (ours) | - | partly: an app plugin, under the crypto rules | L | many | now | R-OFF-1 | 1 |
| Biometrics (`local_auth`, first-party) | OK: CD §5.3; spec §7.1 "`BiometricPrompt` with a `CryptoObject`" | milestone | spec | Secure storage | package (ours) | - | partly: as above | M | many | now | R-OFF-1 | 1 |
| Open URLs (`url_launcher`, first-party) | OK: CD §5.3 "Open URL, share text / 3" | milestone | none | Nothing | package (ours) | - | yes: Extending §9 | S | all | now | R-OFF-2 | 1 |
| Share (`share_plus`, community) | OK: CD §5.3 "share text" | milestone | none | Nothing | package (ours) | - | yes: Extending §9 | S | many | now | R-OFF-2 | 1 |
| Web view (`webview_flutter`, first-party) | Generous: R4 names WebView as an example view; no web-view package is planned | order | none | Native views (R4) | package (ours) | out | partly: open URL in the browser | L | many | after | R-PKG-8 then roadmap §7 | 2 |
| Maps (`google_maps_flutter`, first-party) | OK: R9 "Payments and maps plugins / After the open-source release"; R9: "good candidates for community plugins" | order | none | Native views (R4) | package (ours) | out | partly: a full-screen map activity | L | some | after | R-OFF-8 | 3 |
| In-app purchase (`in_app_purchase`, first-party) | OK: R9 | order | none | Published packages (R-PKG-1) | package (ours) | out | partly: the vendor flow through `startForResult` | L | some | after | R-OFF-8 | 3 |
| Local notifications (`flutter_local_notifications`, community) | OK: R5 | order | none | Nothing | package (ours) | - | yes: an app-local plugin, permission allowlisted | M | many | after | R-OFF-3 | 2 |
| Video player (`video_player`, first-party) | Generous: R4 example only | order | none | Native views (R4) | package (ours) | out | partly: full-screen player | L | some | after | R-PKG-8 then roadmap §7 | 3 |

### Storage, networking and data

**Planned**

| Capability | Citation | Firmness | Design | Depends on (unbuilt) | Placement | Flag | Build it today? | Size | Need | Priority | Roadmap id | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Network image cache | OK in part: R1 memory cache; network through a plugin; no disk cache | order | none | Image widget | package (ours) (disk cache) | out | no | M | many | after | R-CORE-12, R-OFF-5 | 2 |

### Tooling and developer experience

**Partial**

| Capability | Check | Map | Exact remainder | Planned? | Who | Workaround today | Size | Need | Priority | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Performance view and overlay (DevTools, `showPerformanceOverlay`) | list | yes | A frame timeline | In no plan | core | The `frames=` log line; `Env::show_frame_stats` | M | some | after | 3 |
| Memory view (DevTools) | docs | yes | An in-app heap view | In no plan | package (ours) | `scripts/measure.sh`; allocation-count tests | M | rare | after | 3 |
| App size tool (DevTools) | docs | yes | A size breakdown tool | In no plan | package (ours) | Measure the stripped library by hand (spec §4.3) | S | some | after | 3 |
| Build and run (`flutter run`, `flutter build`) | code | yes | Build any app crate; one command-line tool | BL docs "hard-codes `framebind-gallery-android`" (R-PKG-2); CLI proposed (R-PKG-3) | core | Name the crate in `framebind-app.properties` and run `scripts/build-android.sh --app <folder>` (approval needed) | M | all | release | 1 |
| Build modes (debug, profile, release) | code | yes | A profile mode (release code with frame stats) | Release baselines: `status.md` "Measuring" (R-DX-5); profile mode: in no plan | core | `android-dev` profile | S | some | release | 3 |

**Planned**

| Capability | Citation | Firmness | Design | Depends on (unbuilt) | Placement | Flag | Build it today? | Size | Need | Priority | Roadmap id | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Hot reload | OK: D-SCOPE-15 (2026-11-16) "plan an attempt", a feasibility spike first | order | none | A design, open until the spike | core (tooling) | - | no | L | many | after | R-DX-4 | 3 |
| Hot restart | OK: D-SCOPE-15 (2026-11-16) fast restart "the fallback and first deliverable" | order | short | The command-line tool (R-PKG-3) | core (tooling) | - | partly: `scripts/build-android.sh debug` and a reinstall | S | many | release | R-DX-4 | 2 |

### Testing

**Partial**

| Capability | Check | Map | Exact remainder | Planned? | Who | Workaround today | Size | Need | Priority | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Widget tests (`testWidgets`, `WidgetTester`, `find`, `pumpWidget`) | code | yes | A shared public test library with finders | BL P2 (one helper, `TestNative::install_answering`); library proposed (R-DX-1) | package (ours) | Copy `probe`, `Phone`, `assert_steady` from a framework crate | M | all | release | 2 |
| Accessibility tests (`ensureSemantics`, `meetsGuideline`) | docs | yes | A guideline checker | In no plan (R-DX-1 proposed) | package (ours) | `accesskit_consumer` over `App::accessibility_tree` | M | many | release | 2 |
| Native-side plugin tests | code | yes | A public test constructor for `PluginCall` (it is `internal constructor`) | BL docs "The Kotlin half of a plugin cannot be unit-tested" (R-PKG-5) | core | Test the Rust half with `TestNative`; the Kotlin half on a device | S | many | release | 1 |

**Planned**

| Capability | Citation | Firmness | Design | Depends on (unbuilt) | Placement | Flag | Build it today? | Size | Need | Priority | Roadmap id | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Golden image tests (`matchesGoldenFile`) | OK: D-TEST-05 "Golden screenshots ... on lavapipe", "part 2d-2 has no plan"; D-IOS-13 | listed | short | lavapipe; an offscreen render path | core (tooling) | + | no | M | many | release | R-DX-2 | 2 |
| On-device integration tests (`integration_test`) | Generous (C9): iOS §2.3 lists `GalleryUITests/` (XCUITest), "waits for a device"; I4 to I10 do not include it; nothing on Android | idea | none | A driver over the host and the accessibility tree | package (ours) (tooling) | - | partly: `adb` scripts like `measure.sh` | M | many | after | none (R-DX-6) | 2 |
| CI and coverage (`flutter test --coverage`, CI recipes) | OK: D-TEST-08 (2026-11-16) "CI for the public repository only, from the release"; coverage in no document | order | short | The repository split (R-OSS-2) | core (tooling) | - | no | M | all | release | R-OSS-8 | 2 |

### Performance and footprint

**Partial**

| Capability | Check | Map | Exact remainder | Planned? | Who | Workaround today | Size | Need | Priority | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Startup time | docs | yes | A repeatable start-up measurement in a release build, compared | In no plan (fold into R-DX-5) | core | Measured once by hand | S | all | release | 1 |
| Release baselines | docs | yes | Release-build baselines recorded | `status.md` "Measuring", no plan item (R-DX-5) | core | Debug baselines | S | all | now | 1 |

**Planned**

| Capability | Citation | Firmness | Design | Depends on (unbuilt) | Placement | Flag | Build it today? | Size | Need | Priority | Roadmap id | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Fallback renderer | OK: D-RENDER-05 "Recommended timing: right after Android v1 and before desktop" (timing open) | listed | short | Golden images (R-DX-2) | core | - | no | L | some | after | R-CORE-23 | 3 |

### Platforms and distribution

**Partial**

| Capability | Check | Map | Exact remainder | Planned? | Who | Workaround today | Size | Need | Priority | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Android App Bundle | code | yes | The build script produces a bundle; store signing | D-ANDROID-02; M4 (R-APP-4) | core | Run the Gradle `bundle` task (gated like `assemble`) | S | all | now | 1 |
| App icon and launch screen (`flutter_launcher_icons`, `flutter_native_splash`, packages) | code | yes | An app icon (`android/gallery/src/main/res` has none); a launch theme | Icon: BL M4 O-M14 (R-APP-4); launch theme: in no plan | app | Add the icon to the app module | S | all | now | — |
| A host contract for new platforms | docs | B7 | A second host that meets it; the shared crate `framebind-host` (I0) | D-IOS-07 (R-IOS-1) | core | `host-contract.md` lists every host duty | M | rare | release | 2 |

**Planned**

| Capability | Citation | Firmness | Design | Depends on (unbuilt) | Placement | Flag | Build it today? | Size | Need | Priority | Roadmap id | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| iOS | OK: iOS spec; the host is built since 2026-12 ([status](status.md#platforms)), so this row's order is history | milestone | spec | Android v1; `framebind-host` (I0); Metal (I1) | core | - | no | L | all | release | R-IOS-1 to R-IOS-8 | 2 |
| macOS | OK: D-OSS-20, a native AppKit host, built since 2026-12 ([status](status.md#platforms)) | order | none | Metal (I1); desktop input | core | - | no | L | some | desktop | R-DESK-2 | — |
| Windows | OK: D-DESKTOP-01 | order | none | macOS host (the OpenGL fallback is not required: not scheduled since 2026-11-19, D-RENDER-05) | core | - | no | L | some | desktop | R-DESK-3 | — |
| Linux | OK: D-DESKTOP-01 | order | none | macOS host (the OpenGL fallback is not required: not scheduled since 2026-11-19, D-RENDER-05) | core | - | no | L | some | desktop | R-DESK-3 | — |
| Signing | OK: `android/gallery/build.gradle.kts` "Store signing is Milestone 4" | milestone | none | Nothing | app | - | yes: a Gradle signing config in the app module (approval) | S | all | now | R-APP-4 | — |
| Store requirements (Play target API, iOS privacy manifest) | OK: spec §9 M4 "Play Store internal-testing release"; iOS §13.4 | milestone | short | Nothing | app | - | yes: app work | M | all | now | R-APP-4 | — |
| Building iOS code without a device | OK: D-IOS-14 "checked through Mac Catalyst and real-target builds" | milestone | spec | iOS host | core (tooling) | - | no | M | all | release | R-IOS-3 | 2 |

### Security and privacy

**Partial**

| Capability | Check | Map | Exact remainder | Planned? | Who | Workaround today | Size | Need | Priority | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Sensitive clipboard copies | code | yes | Built in part S (D-SEC-13: a blind clear and an alarm, so a copied secret clears in the background too); on HyperOS (2026-12-08) a clear due in the background is refused by the system and runs at the next return. Left: the phone check and the native comparison (rule 17) | BL 2.5 O-I6 (R-CORE-8) | core | None | S | some | now | 1 |
| Wipe on lock (caches, atlases, scene) | list | yes | The host's background wipe and purge are built in part S (D-SEC-10, D-SEC-11). Left: a sensitive text element, `Navigator::reset`, re-masking on lock and the `ui_channel` inbox wipe (part H), and the native comparison (rule 17) | BL 2.5 O-I1 (R-CORE-8) | core | `App::wipe_sensitive`, `wipe_sensitive()`, `TextPainter::wipe`, `Backend::purge` | M | some | now | 1 |
| Overlay (tapjacking) protection | code | yes | Built in part S (D-SEC-15: obscured touches dropped, overlays hidden on API 31+ with `HIDE_OVERLAY_WINDOWS`). Left: the phone check with an overlay app and the native comparison (rule 17) | BL 2.5 O-M11 (R-CORE-8) | core | - | S | many | now | 1 |

**Planned**

| Capability | Citation | Firmness | Design | Depends on (unbuilt) | Placement | Flag | Build it today? | Size | Need | Priority | Roadmap id | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Secure storage, certificate pinning | OK for storage (CD §5.3, 1d); pinning only "considered for Milestone 4" (spec §7.3), an open decision | milestone | spec | As secure storage; pinning undecided | package (ours) (storage); app (pinning) | out | partly | L | many | now | R-OFF-1; pinning none | 1 |

### Project and community

**Partial**

| Capability | Check | Map | Exact remainder | Planned? | Who | Workaround today | Size | Need | Priority | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Maturity | docs | yes | Android v1 shipped, iOS, a public release | Spec §9 milestones; D-OSS-01 (R-APP-1 to R-APP-4, R-OSS-9) | core | Not applicable | L | all | release | 2 |
| Learning material | docs | yes | A public docs site and a cookbook | R7 "later a small website" (R-OSS-7 proposed) | core | The guides in the repository | M | all | release | 2 |

**Planned**

| Capability | Citation | Firmness | Design | Depends on (unbuilt) | Placement | Flag | Build it today? | Size | Need | Priority | Roadmap id | Tier |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Public repository | OK: D-OSS-01, D-OSS-02 "No release until the first-party app fully works" | order | none | Android v1; the rename | core | - | n/a | L | all | release | R-OSS-2 | 2 |
| Public name | OK: R6 "At the open-source split" | order | short | Nothing (a decision; the name Framebind and the rename are done since 2026-11-16) | core | - | n/a | M | all | release | R-OSS-1, R-OSS-10 | 2 |
| Published releases and versions | OK: R7 "Rust crates are published on crates.io and Android modules on Maven"; BL OSS "give the workspace path dependencies a `version`" | order | short | The rename; the split; a stability policy (R-PKG-6) | core | + | n/a | M | all | release | R-PKG-1 | 2 |


## 10. Proposals for the roadmap

All eighteen proposals of this file were folded into [`roadmap.md`](roadmap.md) on 2026-11-15, each into an existing item or as a new one; section 12 maps them. The reordering proposed here (roles and scroll events before the P3 plan, the window size and the locale early, golden images before outside packages) is applied in roadmap §5 and §5.3. The relabels are applied in the parity map: Logging is Not planned (decided), Licence is Done, the HTTP client is the app's (C8); `BottomAppBar` is app work, not in the ranked list.

**Desktop.** The desktop parity map is roadmap R-DESK-5, against the references the maintainer named on 2026-11-15: Qt for features, GPUI for measured performance, Flutter's desktop support, Electron, and .NET through WPF, Avalonia UI and WinUI 3, with a batteries-included widget kit as the aim ([D-SCOPE-13](decisions.md#d-scope-13)). The rewording this section proposed is applied: roadmap track G starts with R-DESK-5 and its items cite the desktop map; R-CORE-20 keeps multi-touch, raw pointer events and the pointer kind, with shortcut maps deferred; R-CORE-23 measures the Android fallback here and leaves Windows and Linux to track G; the parity map marks the desktop rows.

## 11. Decisions for the maintainer

The decisions are one merged list in [`roadmap.md`](roadmap.md) §8. This file's former questions map to it as follows:

| This file's question (2026-11-15) | Roadmap §8 |
| --- | --- |
| 1. Accept the corrections and borderline statuses? | C1 to C10, B1, B2, B5 and B8 applied; B3, B4, B6 and B7 decided 2026-11-16: all Partial (D-SCOPE-19) |
| 2. Plan the three unplanned core primitives (roles, locale, window size)? | Decided 2026-11-16: roles and window size in tier 1 (D-SCOPE-16); the locale stays proposed (R-CORE-26, tier 2) |
| 3. Where the app bar lives | Decided 2026-11-16: a package (D-SCOPE-17) |
| 4. Image decoders: built in or optional? | Decided 2026-11-16: the platform's decoders by default, Rust decoders after an experiment (D-RENDER-11) |
| 5. Haptics: core API or package? | Decision 5 (a package, R-OFF-10) |
| 6. Variable row heights in v1? | Decided 2026-11-16: tier 1 (D-SCOPE-20) |
| 7. Offscreen layers and blur: plan or decline? | Dropped: under D-SCOPE-14 the team builds them, tier 3 (R-CORE-27) |
| 8. What "Android Autofill" means | Decided 2026-11-16: the framework lets an app be an autofill provider (R-OFF-23); fields receiving autofill is low priority (R-APP-5) (D-PLUGIN-10) |

## 12. Mapping of this file's proposals to roadmap items

| Id | Proposal | Became (roadmap item) | Tier |
| --- | --- | --- | --- |
| R-CMP-1 | Apply corrections C1 to C10 to `flutter-parity.md`; fix the same focus statement in the BL docs line and in roadmap R-CORE-9; fix roadmap §3's "the roles exist" for checkbox, radio and dropdown | done on 2026-11-15 (no item) | — |
| R-CMP-2 | Accessibility roles for the P3 widgets: checkbox, radio button with its group, tab and tab list, menu and menu item, list box and option, mapped by the patched Android adapter; tested through `accesskit_consumer` | R-CORE-24 | 1 |
| R-CMP-3 | The window size in `Env`, set from `App::set_viewport` | R-CORE-26 | 1 |
| R-CMP-4 | The locale (and 12/24-hour preference) in `Env` as its own small item, ahead of R-CORE-17's string tables; the `configChanges` question decided with R-CORE-7 | R-CORE-26 | 2 |
| R-CMP-5 | Public scroll phase and overscroll events on `scroll_view` and `virtual_list`; a mouse wheel on a phone or tablet scrolling them (the phone part of the wheel row) | R-CORE-25 | 1 (events) |
| R-CMP-6 | Animated scroll to an offset (`ScrollView` and `VirtualList`) | R-CORE-9 | 1 |
| R-CMP-7 | An anti-aliased rounded-rect clip | R-CORE-12 | 1 (since 2026-11-16) |
| R-CMP-8 | Decide app-defined inherited values: a typed context on scopes, or "pass signals" as the documented answer (decided and built 2026-12-16: a typed context on scopes, [D-VIEW-14](decisions.md#d-view-14)) | R-CORE-9 | 2 |
| R-CMP-9 | Stroke options (caps, joins, dashes) inside R-CORE-13 | R-CORE-13 | 3 |
| R-CMP-10 | A decision on offscreen layers (group opacity, blur) | R-CORE-27 | 3 |
| R-CMP-11 | An Android on-device test driver (drive the app through the host, assert on the accessibility tree), as official tooling | R-DX-6 | 2 |
| R-CMP-12 | Haptics as an official package, not core (moves the haptics line out of R-CORE-20) | R-OFF-10 | 1 |
| R-CMP-13 | An edit filter hook and a limit in characters on `TextField` (built 2026-12-17: `TextField::accept`, `TextField::max_chars`) | R-CORE-9 | 1 |
| R-CMP-14 | Lifecycle states beyond `Env::foreground` (inactive, hidden) from both hosts (iOS I5 maps them) | R-CORE-26 | 1 |
| R-CMP-15 | The app bar in the official widget package (R-OFF-7), not `framebind-widgets` | R-OFF-7 | 1 |
| R-CMP-16 | Image decoders as optional crates behind a decoder trait, chosen per app | R-CORE-12; not taken: the platform's decoders by default, Rust decoders after an experiment (D-RENDER-11) | 1 (since 2026-11-16) |
| R-CMP-17 | Start-up time measured in release builds, in R-DX-5 | R-DX-5 | 1 |
| R-CMP-18 | A desktop parity map against the chosen desktop framework, written before the first desktop host's spec | R-DESK-5 | before desktop |
