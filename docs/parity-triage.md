# Triage of the capabilities nobody plans

Date: 2026-11-15; updated 2026-11-16. Input: the 121 rows of [`flutter-parity.md`](flutter-parity.md) with the status **Not planned** (128 on 2026-11-15; 120 since 2026-12-12, when row 129, HTTP client, moved to Partial with the framework's HTTPS plugin). Checked against `docs/public-api/*.txt`, the guides, the references, [`decisions.md`](decisions.md), the components roadmap (`2026-11-13-components-plugins-future`), the review backlog and [`roadmap.md`](roadmap.md) as it stood at the end of this work.

This is a planning document for the maintainer. Every placement, roadmap item and recommendation below is a **proposal**, not a decision.

**The four planning documents.** [`flutter-parity.md`](flutter-parity.md) says what exists, row by row. This file places each Not planned row. [`parity-completion.md`](parity-completion.md) does the same for the Partial and Planned rows. [`roadmap.md`](roadmap.md) is the one ordered plan: its §4.6 merges this file's missing primitives with the completion check's blocking chains, its §4.7 ranks every row still to build, and its §8 holds the one list of decisions. This file's proposals (`R-TRI-n`) became roadmap items; the table in section 11 maps them.

**Updated 2026-11-15, after the first version.** (1) The parity map's corrections moved three rows: Gradients left this file (now Planned), and the HTTP client (row 129) and Logging (row 128) joined it; it now covers the map's 128 Not planned rows. (2) The maintainer decided that the framework team builds every capability itself, ranked by priority ([D-SCOPE-14](decisions.md#d-scope-14)) The placements "Official package" and "Community package" are merged into one, **Package (ours)**: code in an opt-in package, built by the team. The Tier column gives each row's tier in roadmap §4.7. Where code lives (core or package) is still decided by the tests below. (3) Desktop-only rows follow [D-SCOPE-13](decisions.md#d-scope-13). (4) **Updated 2026-11-16**, after the maintainer's decisions (roadmap §8): eight rows left this file because they became Planned (14 and 86, right-to-left, D-LAYOUT-04; 56 Text alignment and 65 Nested navigators, D-SCOPE-20; 57 Bundled fonts, D-TEXT-08; 103 Hot reload and 104 Hot restart, D-SCOPE-15; 114 CI and coverage, D-TEST-08), and Autofill (row 130) joined it, as fields receiving autofill, a proposed tier 3 item (D-PLUGIN-10). Row 6 (resolution-aware images) moved to tier 1 with images (D-SCOPE-20). The "before OSS" priority was written when the release came after iOS; since 2026-11-16 the release comes right after Android v1 (D-OSS-09), so for a tier 2 row it now reads "next, with tier 2"; the Tier column and roadmap §4.7 give the order.

## 1. Purpose and the rules of placement

The parity map listed 127 capabilities that no document planned when this file was written (121 on 2026-11-16). This file gives each one an owner or an answer, so that none is left open. It follows the maintainer's strategy (2026-11-15): the framework ships a small, solid core (what nearly every app needs, and what packages cannot do well themselves); everything else is built by app teams and package authors on the public API and shared as packages. So the question for each row is not "when will the framework add it", but "who builds it, on what, and what must the core provide first".

### Placement

Each row has exactly one placement. Ask the tests in order; the first "yes" decides.

| Placement | Test |
| --- | --- |
| **Deferred to the desktop parity map** | Does the capability matter only or mainly on macOS, Windows or Linux? **Desktop rule (maintainer, 2026-11-15):** Flutter is the parity reference for the phone platforms (Android, then iOS), not for desktop; desktop parity is measured against a desktop framework in a map of its own. Such a row is not triaged here; its priority is "after (with the desktop platforms)", and the core work it would need is named only where it is obvious. When the same capability also serves a phone or tablet (a hardware keyboard or mouse on a phone or iPad, an iPad layout), the row is triaged for that need only and says so. |
| **Declined** | Should nobody build it on this framework? A recorded decision rules it out, it conflicts with the performance or security rules, or it does not apply to the target platforms. |
| **Core** | Does it need engine access that no public API gives (the renderer, the layout engine, the element tree, the gesture arena, the accessibility tree, a host duty)? Or does nearly every app need it, so that several package versions would split the ecosystem? Core means `framebind-core`, `framebind-layout`, `framebind-text`, `framebind-render`, `framebind-widgets` and the hosts. For the five rows of "Project and community", Core means the framework project itself (its documents and processes), not a crate. |
| **Package (ours)** | Can it be built on the public API (today, or once a named core primitive exists)? It lives in its own opt-in package beside the framework, built by the framework team in the order of roadmap §4.7, unless a community package covers it first (roadmap §2.1). Until 2026-11-15 this was two placements, official and community. |
| **App** | Is it one product's logic, or a few lines of composition a package would not save? |
| **Tooling** | Is it a developer tool, not a runtime library? |

### The other five fields

| Field | Meaning |
| --- | --- |
| Buildable today on the public API | **yes**: the named public items suffice (each name was checked in `docs/public-api/*.txt`, or is a Kotlin `PluginHost` member documented in the plugin guide); **partly**: what works and what is missing; **no**: what is missing. "Phone need only" or "Tablet need only" marks a row cut down by the desktop rule; "not triaged here" marks a deferred row. |
| What the core must provide first | The missing primitive, stated as a capability, with its id (`MP-…`, ranked in section 3). "None" means nothing in the core blocks it. |
| How common | nearly every app, many apps, some apps, rare; with the reason. |
| Size | small, medium, large, once the prerequisites exist; with the reason. |
| Priority | **now**: blocks the first-party app's Android v1; **before OSS**: before the open-source release; **after**: after it (marked "can start now" where the public API already suffices); **after (with the desktop platforms)**: deferred rows; **never**. |

### Short names

| Short name | Document and place |
| --- | --- |
| R1 … R11 | Roadmap item n of `2026-11-13-components-plugins-future` (renamed in `roadmap.md` §4.5: R1 is R-CORE-12, R4 is R-PKG-8, and so on) |
| R-CORE-n, R-PKG-n, R-OFF-n, R-DX-n, R-OSS-n, R-APP-n, R-IOS-n | Items of [`roadmap.md`](roadmap.md) |
| P3 | The second widget group, components design §5.4 (CD) |
| BL … | The review backlog's sections, named as in the parity map ("BL docs", "BL P2", "BL 2.5 UI", "BL OSS", …) |
| D-… | An entry in [`decisions.md`](decisions.md) |
| MP-… | A missing primitive, section 3 |
| R-TRI-n | A former proposal id of this file; section 11 maps each to the roadmap item it became |
| OSS | The open-source release (D-OSS-01) |

## 2. Summary

### Counts

Recounted by a script on 2026-11-16 after the changes above.

| Placement | Rows |
| --- | --- |
| Core | 30 |
| Package (ours) | 59 |
| App | 9 |
| Tooling | 8 |
| Declined | 13 |
| Deferred to the desktop parity map | 2 |
| **Total** | **121** |

| Buildable today on the public API | Rows |
| --- | --- |
| yes | 41 |
| partly | 49 |
| no | 29 |
| not triaged here (deferred to the desktop map) | 2 |

| Priority | Rows |
| --- | --- |
| now | 7 |
| before OSS | 16 |
| after | 85 (2 of them "with the desktop platforms") |
| never | 13 |

| Tier in roadmap §4.7 | Rows |
| --- | --- |
| 1 | 3 |
| 2 | 30 |
| 3 | 64 |
| none (app work, declined or deferred to the desktop map) | 24 |

### What the triage shows

- **A quarter needs nothing new from the core.** 30 rows name no missing primitive and are not core work. Twenty-nine of them can be built today, in full or in part, by the team, an app or as tooling, on the public API as it is (a lazy grid on `virtual_list`, a pager, badges and banners, an animated switcher, sensors and orientation plugins, plural rules, app directories, guide pages). The other one, production use, is the first-party app itself. (Hot reload and CI, which waited on a design or a decision, left this file on 2026-11-16.) Of the 121, 41 are buildable in full today and 49 in part.
- **Most of the rest waits on a handful of primitives.** 68 rows name at least one missing primitive. The ten most-cited primitives (section 3) fully unblock 35 of them. Four of those ten are already planned (overlay layer, scale and rotation, the texture primitive, installable themes); five are in the roadmap in part or as proposals (accessibility roles, navigator hooks, the locale in `Env`, claiming arrow keys, app directories); one is in no document at all: a public scroller core.
- **Only a few rows are core work in themselves.** 30 rows are placed in the core. Of them, 9 are the core work itself with no other prerequisite (a scroll indicator, `ButtonVariant::Outlined`, `list_tile`, selectable text, autofill hints on fields, and the four project rows); the rest are the primitives of section 3 seen from the capability side.
- **Thirteen are recommended for decline**, each for a recorded reason or a rule (no async runtime, no web, no JNI in app code, no code push, no payload logging, no free-form logs, no API floor below 30, among others). Section 6 gives the wording for the docs.
- **Two are deferred to the desktop parity map** (`DataTable`, density), and six more are triaged here for their phone or tablet use only (section 7).
- **Two framework-side rows block the first-party app now**: app directories and connectivity. The other five "now" rows (WebSocket, local database, offline sync, the HTTP client, production use) are an app's own work.
- **Every package row is the team's to build.** 59 rows are placed Package (ours). By tier in roadmap §4.7, the rows of this file that the team builds are 3 in tier 1 (app directories, connectivity, resolution-aware images), 30 in tier 2 and 64 in tier 3; the other 24 are app work, declined or deferred to the desktop map.

## 3. The missing primitives, ranked

**The merged table is roadmap §4.6**: it joins this table with the completion check's blocking chains, recounts both by script, weights each primitive by the tier of the rows it unblocks, and is the one to use for ordering. This table is kept as this file's own analysis; its counts were updated on 2026-11-15 and 2026-11-16 for the rows that moved, and its order was not changed.

Ranked by how many of the 127 rows each one unblocked when written (a row counts once per primitive it needs; desktop-only rows are not counted). The row numbers are those of section 4. "Already planned" cites the source documents; "Roadmap item" gives where `roadmap.md` holds it.

| Rank | Missing primitive | Rows | Which rows (number in section 4) | Already planned? (source documents) | Roadmap item | Size | Recommendation |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | **MP-ROLES**: More accessibility roles and states: checkbox, radio, tab, combo box, list box, menu, table and cell, tooltip; an expanded state; the adjustable role | 9 | 12 `Table`; 28 `RangeSlider`; 29 `Autocomplete`; 32 `Tooltip`; 38 `ExpansionTile`, `ExpansionPanelList`; 43 `CupertinoTabScaffold`, `CupertinoTabBar`; 45 `CupertinoSwitch`, `CupertinoCheckbox`, `CupertinoRadio`; 46 `CupertinoSlider`, `CupertinoSlidingSegmentedControl`; 49 `CupertinoDatePicker`, `CupertinoPicker`, `CupertinoTimerPicker` | In part: BL P2 plans a numeric range and a meter role; P3's checkbox, radio, tabs and menu (CD §5.4) need some roles. No item lists the whole set | R-CORE-10 (adjustable role, proposed); the rest: R-CORE-24 | small to medium | Add the roles P3 needs with P3 (R-CORE-11), the adjustable role with R-CORE-10, and the rest in one pass before the API is frozen (R-CORE-24). A package cannot add a role: `Role` is a closed enum in `framebind-core`. |
| 2 | **MP-SCALE**: Scale and rotation in `Transform` | 7 | 10 `FittedBox`; 23 `SliverAppBar`; 42 `CupertinoPageScaffold`, `CupertinoNavigationBar`, `CupertinoSliverNavigationBar`; 49 `CupertinoDatePicker`, `CupertinoPicker`, `CupertinoTimerPicker`; 66 `Hero`; 70 Lottie and Rive; 72 Scale and rotation | Yes: BL docs "`Transform` translates only" (no milestone) | R-CORE-13 | medium | Keep as planned in R-CORE-13. Of the drawing items it opens the most rows. |
| 3 | **MP-SCROLL**: A public scroller core: an offset-driven scroll container a package can fill (fling, overscroll, extent), plus scroll start and end events | 7 | 16 `CustomScrollView` and slivers; 20 `ReorderableListView`; 21 Sticky headers; 23 `SliverAppBar`; 42 `CupertinoPageScaffold`, `CupertinoNavigationBar`, `CupertinoSliverNavigationBar`; 52 `CupertinoSliverRefreshControl`; 69 `AnimatedList` | No (`scroll_view_over` is `pub(crate)` in `framebind-widgets`) | none; R-CORE-25 | medium | Make the existing scroller reusable before the open-source release (R-CORE-25). Then slivers and a lazy grid with variable tiles can be packages instead of core decisions (R-CORE-14). The start and end events are built (2026-12-12, `on_phase`), and so are sticky headers (2026-12-26), inside `framebind-widgets`. |
| 4 | **MP-OVERLAY**: A window-level overlay layer for popups, ordered among themselves | 6 | 25 `Drawer`, `NavigationDrawer`; 29 `Autocomplete`; 32 `Tooltip`; 33 Popovers and context menus; 48 `CupertinoAlertDialog`, `CupertinoActionSheet`; 66 `Hero` | Yes: BL 2.5 UI "a window-level overlay layer" (milestone 2.5) | R-CORE-4 | medium | Keep as planned, and make its placement API public so packages can put their own popups in it, not only the framework's widgets. |
| 5 | **MP-DIRS**: The app's data and cache directories (an official package, not core work) | 5 | 67 State restoration; 89 File picker; 91 Key-value storage; 100 Local database; 102 Offline sync and conflict handling | No | R-OFF-4 (proposed) | small | Build R-OFF-4 early: any database, cache or file needs a path. |
| 6 | **MP-ENV**: Locale (with changes) and high contrast in `Env` | 4 | 80 High contrast; 83 Message catalogues; 85 Date and number formats; 87 Locale switching (row 86 is Planned since 2026-11-16) | In part: whether `locale` joins `configChanges` is open (BL 2.5 host O-I4) | R-CORE-17 (locale); high contrast: R-CORE-26 | small | Keep the locale in R-CORE-17; add high contrast beside it (R-CORE-26). |
| 7 | **MP-NAV**: Navigator hooks: replace or reset the stack, a back route to a nested stack, transition progress | 4 | 43 `CupertinoTabScaffold`, `CupertinoTabBar`; 63 Declarative routing; 64 Deep links and app links; 66 `Hero` (row 65 is Planned since 2026-11-16) | In part: `Navigator::reset()` in BL 2.5 lock O-I1; the rest no | R-CORE-19 (nested navigators, proposed); R-CORE-8 (reset) | medium | Add "replace the stack in one step" and transition progress to R-CORE-19 (R-CORE-19); nested navigators are tier 1 (D-SCOPE-20). |
| 8 | **MP-TEXTURE**: A texture primitive and the `image(..)` widget | 5 | 6 Resolution-aware images; 7 Animated images; 8 External textures; 37 `CircleAvatar`; 40 `CarouselView` | Yes: R1; tier 1 since 2026-11-16 (D-SCOPE-20) | R-CORE-12 | large | Keep as planned. Put density variants (1x, 2x, 3x by `Env.scale`) and corner radii on pictures in R-CORE-12's spec: round avatars need them. |
| 9 | **MP-KEYS**: A way for a focused widget to claim arrow keys (and Home, End, Page keys) | 4 | 28 `RangeSlider`; 29 `Autocomplete`; 46 `CupertinoSlider`, `CupertinoSlidingSegmentedControl`; 49 `CupertinoDatePicker`, `CupertinoPicker`, `CupertinoTimerPicker` | No: extending §16 lists it as found, not in the backlog | R-CORE-10 (proposed) | small | Keep in R-CORE-10, before the slider (R-CORE-22). On phones it serves hardware keyboards and D-pads. |
| 10 | **MP-THEME**: Installable custom themes: theme-token constructors and a way to install a theme that widgets read | 4 | 75 Seed colours; 76 Dynamic colour; 78 Per-widget themes; 80 High contrast | Yes: BL P2 "theme-token structs" (with the 2026-11-15 addition: installing one) | R-CORE-15 | medium | Keep as planned. Per-widget and subtree overrides are built (`theme_override`, 2026-12-18, roadmap R-CORE-15). |
| 11 | **MP-DEVHOOK**: A debug-build inspection and automation hook: dump the element tree, frames and semantics; inject input | 3 | 82 Semantics debugger; 105 Widget inspector; 113 Driver tests | No | R-DX-3 (proposed; inspection only) | medium | Extend R-DX-3 with input injection for driver tests (R-DX-3); compiled out of release builds. |
| 12 | **MP-HOST**: An embeddable host: the shared host crate, a host that is a view, several scenes per host on iPad | 3 | 98 Add to an existing native app; 116 iPad layouts, multiple windows, Split View; 118 Embedded and custom embedders | In part: `framebind-host` (D-IOS-07) and the per-platform surface constructor (BL OSS) | R-IOS-1, R-OSS-3; the rest: R-CORE-28 | large | After the release; build on R-IOS-1's `framebind-host` (R-CORE-28). |
| 13 | **MP-INTENTS**: New intents (links, shortcuts, notification taps) delivered to plugins | 3 | 64 Deep links and app links; 92 Push notifications; 96 Quick actions | No | R-CORE-19 proposes a host hook for incoming links | small | Make R-CORE-19's link hook a general one: any new intent goes to the plugins that ask for it (R-CORE-19). |
| 14 | **MP-OFFSCREEN**: Offscreen layers: render a subtree to a target, then composite it (filters, blend modes, cached layers, true group opacity, blur) | 3 | 2 Blend modes; 3 Colour filters; 5 Layers and repaint isolation | No item. Spec §4.3 budgets "blur targets" with no milestone | none; R-CORE-13 proposes a decision on blur; R-CORE-27 | large | One design for blur, group opacity, colour filters and blend modes (R-CORE-27), after the open-source release unless a screen needs blur sooner. |
| 15 | **MP-SPANS**: Styled spans in one paragraph (several styles, links, placeholders) | 3 | 53 Rich text; 54 Inline widgets in text; 55 Italic, underline, strike-through, letter and word spacing, shadows | No | R-CORE-16 (proposed) | large | Yes in the core (roadmap R-CORE-16), after the font-crate move (R-OSS-4). |
| 16 | **MP-WAKE**: Delivering a result from another thread to the UI thread | 4 | 99 WebSocket; 100 Local database; 102 Offline sync and conflict handling; 129 HTTP client | Yes: BL 2.5 host O-I7 "a designed channel from core threads to the UI thread". Built (2026-11-19 note): `ui_channel`, `UiSender`, `spawn` and the host's wake (`App::set_wake`), milestone 2.5 part C ([D-PLUGIN-13](decisions.md#d-plugin-13)); native comparison open | R-CORE-2 | medium | Public for every app (decided 2026-11-16, D-SCOPE-16). Built, native comparison open: it counts as done once part C's results file is recorded (AGENTS.md rule 17). |
| 17 | **MP-GRADIENT**: Gradient fills | 1 | 70 Lottie and Rive (row 1, Gradients, is now Planned and counted in the completion check) | Yes: spec §4.2 "planned, not built" | R-CORE-13 | medium | Linear and radial fills in the quad primitive, before the release. |
| 18 | **MP-HEADLESS**: A headless entry point: Rust app code run by the host with no UI | 2 | 92 Push notifications; 97 Background execution | No; roadmap §7: running Rust in the background is not planned | none (not planned, roadmap §7) | large | Keep it not planned until an app needs it; Kotlin-only background work already works. |
| 19 | **MP-LAYOUTHOOK**: A custom layout delegate in `framebind-layout` | 2 | 12 `Table`; 13 `CustomMultiChildLayout`, `CustomSingleChildLayout`, `Flow` | No | none; R-CORE-30 | medium | After the release (R-CORE-30). |
| 20 | **MP-PATH**: Arcs and paths on the canvas | 2 | 70 Lottie and Rive; 71 Animated icons | Yes: BL P2 "arc or path primitive"; D-RENDER-10 | R-CORE-13 | medium | Keep as planned. |
| 21 | **MP-RTL**: Bidi text and mirrored layout | 0 | none left here (rows 14 and 86 are Planned since 2026-11-16) | In part: bidi in BL docs; mirrored layout no | R-CORE-18 | large | Decided 2026-11-16: full support in tier 2, the start and end API in tier 1 (D-LAYOUT-04). |
| 22 | **MP-TEXTSTYLE**: More text style fields (italic, underline, strike-through, letter spacing) and paragraph alignment | 1 | 55 Italic, underline, strike-through, letter and word spacing, shadows (row 56 is Planned since 2026-11-16) | No (a doc comment in `framebind-text/src/wrap/mod.rs` names italic and letter spacing as possible later fields) | R-CORE-16 (proposed) | medium | Split alignment out of R-CORE-16: it does not need the font-crate move, and P3's empty state may need it (R-CORE-29). |
| 23 | **MP-WIRING**: Wiring an app without editing framework build files | 2 | 108 Project creation; 112 Flavours | Yes: BL docs ("`scripts/build-android.sh` hard-codes `framebind-gallery-android`"; "A second app cannot be wired in ...") | R-PKG-2, R-PKG-3 | medium | Keep as planned. |
| 24 | **MP-ASPECT**: An aspect-ratio field in `LayoutStyle` (built 2026-12-14, L1) | 1 | 9 `AspectRatio` | No | R-CORE-14 (proposed decision) | small | Yes, with R-CORE-12 (pictures). |
| 25 | **MP-BASELINE**: Baseline alignment in `framebind-layout` | 1 | 11 Baseline alignment | No | none; R-CORE-30 | medium | After the release (R-CORE-30). |
| 26 | **MP-FONTS**: An app-chosen font family | 0 | none left here (row 57 is Planned since 2026-11-16) | Decided 2026-11-16: an opt-in for any app (D-TEXT-08); the first-party app keeps D-TEXT-01 | R-CORE-16 | medium | Applied. |
| 27 | **MP-MULTITOUCH**: Several pointers in the gesture arena | 1 | 72 Scale and rotation | No | R-CORE-20 (proposed) | medium | Keep in R-CORE-20. |
| 28 | **MP-NATIVEVIEW**: Embedded native views | 1 | 8 External textures | Yes: R4 (after Android v1) | R-PKG-8 | large | Keep as planned. |
| 29 | **MP-PIPELINE**: A public pipeline API for app shaders | 1 | 4 Custom fragment shaders | No | none | large | No item now; revisit after offscreen layers. |
| 30 | **MP-RECOGNISER**: A public gesture recogniser API | 1 | 73 Custom recognisers | No | none; R-CORE-20 has raw move and up handlers only; R-CORE-20 | medium | After the release (R-CORE-20). |

**Reading the table.** The first four (roles, scale and rotation, a public scroller core, the overlay layer) touch 23 rows and fully unblock 14. Roles come first because `Role` is a closed enum in `framebind-core`: no package can add a checkbox, tab, slider or combo-box role, so every control package waits on the core. The public scroller core is the largest gap that no document mentions: without it, slivers, sticky headers, collapsing bars and animated lists each need their own copy of the fling.

## 4. The full triage

One table per area, in the parity map's order. The capability names are exactly the parity map's, so the two files can be joined on them. The number in the first column is used by sections 3, 5, 6 and 7.

### Rendering and graphics

| # | Capability (as in the parity map) | Placement | Buildable today on the public API | What the core must provide first | How common | Size | Priority | Tier (roadmap §4.7) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 2 | Blend modes (`BlendMode`) | Core | no: the renderer blends source-over only | offscreen layers (MP-OFFSCREEN) | rare: effects work | large: needs offscreen layers first | after | 3 |
| 3 | Colour filters (`ColorFilter`, `ColorFiltered`) | Core | partly: an app tints what it draws itself (`Visual::opacity`, theme colours); no filter over a subtree | offscreen layers (MP-OFFSCREEN) | some: greyed-out or tinted pictures | medium once offscreen layers exist | after | 3 |
| 4 | Custom fragment shaders (`FragmentProgram`) | Core | no: five built-in pipelines only (D-RENDER-02) | a public pipeline API for app WGSL (naga already compiles WGSL at build time) (MP-PIPELINE) | rare: effects work | large: per backend (Vulkan, Metal, and OpenGL if that fallback is built; not scheduled, D-RENDER-05) | after | 3 |
| 5 | Layers and repaint isolation (`RepaintBoundary`, `saveLayer`) | Core | no: the scene is rebuilt from the tree on each frame that paints | offscreen layers (MP-OFFSCREEN) | rare as an app API; a performance tool | large | after, only if a measured screen misses its budget | 3 |
| 6 | Resolution-aware images (`AssetImage` 1.0x, 2.0x, 3.0x) | Core | no: no images | the texture primitive and `image(..)` widget (R1, planned) (MP-TEXTURE) | many apps that ship bitmaps | small: an option of R1's bundle loading, picked by `Env.scale` | before OSS (with R1) | 1 |
| 7 | Animated images (GIF, animated WebP) | Package (ours) | no: no images | R1's texture primitive, with per-frame updates (R1 names no GIF) (MP-TEXTURE) | some: stickers, short loops | medium: a decoder is a new dependency with fuzzing (R1's rules) | after | 3 |
| 8 | External textures (`Texture` widget) | Core | no | R1's texture primitive and R4's native views (R4 lists "rendering it into a texture" as one option) (MP-TEXTURE, MP-NATIVEVIEW) | rare: video and camera preview | medium | after (with R4) | 3 |

Row 1 (Gradients) left this file on 2026-11-15: spec §4.2 names gradient fills as "planned, not built", so the parity map now marks the row Planned and [`parity-completion.md`](parity-completion.md) covers it. Its placement here (core, linear and radial fills, before the release) stays in roadmap R-CORE-13.

Rows 2, 3 and 5 share one missing piece, offscreen layers. The planned blur (spec §4.3) and the Partial opacity row of the parity map need the same thing, so one design should cover them all (R-CORE-27). Row 6: R1 loads pictures "from the app bundle"; choosing 1x, 2x or 3x by `Env.scale` is a small option of that loader.

### Layout

| # | Capability (as in the parity map) | Placement | Buildable today on the public API | What the core must provide first | How common | Size | Priority | Tier (roadmap §4.7) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 9 | `AspectRatio` (built 2026-12-14, L1) | Core | partly: `BuildCx::frame_signal` plus `BuildCx::bind_layout` set the height from the width, at the cost of one more layout round (at most 3) | none: this row is the core work (an aspect-ratio field in `framebind-layout`) (MP-ASPECT) | many: pictures, video, cards | small | before OSS (with R1) | 2 |
| 10 | `FittedBox` | Package (ours) | no: `Transform` translates only | scale transforms (BL docs "`Transform` translates only", planned) (MP-SCALE) | some | small once scale exists | after | 3 |
| 11 | Baseline alignment (`Baseline`, `CrossAxisAlignment.baseline`) | Core | no: `Align` has no baseline; `TextLine.baseline` exists but layout cannot use it | baseline alignment in `framebind-layout`, with a baseline from text leaves (MP-BASELINE) | some: label and value rows in two sizes | medium | after | 3 |
| 12 | `Table` | Package (ours) | partly: rows of `Dimension::Dp` or `Dimension::Percent` cells; content-sized columns need every cell's `frame_signal` (one feedback round) | a custom layout hook for content-sized columns; table roles (MP-LAYOUTHOOK, MP-ROLES) | some: specification and price tables | medium | after | 3 |
| 13 | `CustomMultiChildLayout`, `CustomSingleChildLayout`, `Flow` | Core | partly: `Position::Absolute` with `Offsets` computed from `frame_signal` | a custom layout delegate in `framebind-layout` (`Measure` sizes leaves only) (MP-LAYOUTHOOK) | rare | medium | after | 3 |

Row 14 (Text direction and RTL layout) left this file on 2026-11-16: the maintainer decided full right-to-left support in tier 2, with the start and end API in tier 1 (D-LAYOUT-04), so the parity map marks it Planned and [`parity-completion.md`](parity-completion.md) covers it.

### Scrolling and lists

| # | Capability (as in the parity map) | Placement | Buildable today on the public API | What the core must provide first | How common | Size | Priority | Tier (roadmap §4.7) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 15 | Lazy grid (`GridView.builder`) | `framebind-widgets`, built 2026-12-25 ([D-VIEW-17](decisions.md#d-view-17)); Package (ours) before | yes: `virtual_grid` | none | many: photo and product grids | small | after (can start now) | 2 |
| 16 | `CustomScrollView` and slivers (`SliverList`, `SliverGrid`, `SliverAppBar`, `SliverPersistentHeader`) | Core | no: a package would have to rewrite the fling, which is private (`scroll_view_over` is `pub(crate)`) | a public scroller core with scroll start and end events (MP-SCROLL) | some | large: the core, then sliver widgets as packages | after | 3 |
| 17 | `PageView` | Package (ours) | yes: `BuildCx::on_pan`, `spring`, `BuildCx::bind_transform`, `Visual::clip`, `BuildCx::on_scroll_page`, `Semantics` | none | many: onboarding, swipeable pages | medium | after (can start now) | 2 |
| 18 | `Scrollbar`, `CupertinoScrollbar` | Core | partly: `ScrollView::offset`, `BuildCx::frame_signal` and `BuildCx::on_pan` drive a thumb the app draws. Phone need only: a fading scroll indicator and a fast-scroll thumb for long lists | none: this row is the core work (an option of `scroll_view` and `virtual_list`) | some: long lists on phones | small | after | 3 |
| 19 | Keep-alive (`AutomaticKeepAliveClientMixin`) | App | yes: keep a row's state in signals owned above the list, keyed by `VirtualList::key` | none | some | small | after (nothing to build) | — |
| 20 | `ReorderableListView` | Package (ours) | partly: `BuildCx::on_long_press_drag`, `set_on_top`, `bind_transform`, `bind_keyed_children`, `ScrollView::offset`, `accessibility_action`; in `virtual_list` a dragged row is disposed past the buffer | none in a `scroll_view` column; a public scroller core for long lists (MP-SCROLL) | some: to-do and playlist apps | medium | after | 3 |
| 21 | Sticky headers (`SliverPersistentHeader`, `pinned`) | `framebind-widgets`, built 2026-12-26 ([D-VIEW-17](decisions.md#d-view-17)); Package (ours) before | yes: `VirtualList::sticky_rows` | none | some: contacts, grouped lists | medium | after | 3 |

A package can already write its own scroller from public `framebind-core` items (`framebind-widgets`' own `scroll_view` and `virtual_list` use only public `framebind-core` items plus the private helper `scroll_view_over`), but it must rewrite the fling and the overscroll, and copying private framework code is against extending §2 rule 1. MP-SCROLL makes the existing one reusable.

### Widgets: Material and Cupertino

| # | Capability (as in the parity map) | Placement | Buildable today on the public API | What the core must provide first | How common | Size | Priority | Tier (roadmap §4.7) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 22 | `Scaffold` | Package (ours) | yes: `column`, `snackbar_host`, `Position::Absolute`, `Env.safe_area`; bar slots use P3's widgets when they exist | none (a drawer slot needs the overlay layer) | many | small | after | 2 |
| 23 | `SliverAppBar` (collapsing) | Package (ours) | partly: a bar whose translation follows `ScrollView::offset`; a shrinking title needs scale | scale transforms; a public scroller core (MP-SCALE, MP-SCROLL) | some | medium | after | 3 |
| 24 | `NavigationRail` | Package (ours) | yes: `column`, `icon_button`, `Button::selected`, `Semantics.selected`. Tablet need only (landscape tablets, unfolded foldables) | none | some: tablet layouts | small | after | 3 |
| 25 | `Drawer`, `NavigationDrawer` | Package (ours) | partly: built in the root box like `dialog`, with `Semantics.modal`, `BuildCx::on_pan`, `spring`; an edge swipe competes with system back | the window-level overlay layer (BL 2.5 UI, planned) (MP-OVERLAY) | some | medium | after | 3 |
| 26 | `OutlinedButton` | Core | partly: a wrapper that overrides `bind_visual` on `button` (it loses the pressed look) | none: this row is the core work (`ButtonVariant::Outlined`) | many | small | before OSS | 2 |
| 27 | `FloatingActionButton` (and `.extended`) | Package (ours) | yes: `icon_button` or `button`, `Position::Absolute`, `raised_shadow_style`, `Env.safe_area` | none | many | small | after | 2 |
| 28 | `RangeSlider` | Package (ours) | no: no slider (R2), no adjustable role, and arrow keys move the focus | R2's slider (planned); accessibility roles; claiming arrow keys (MP-ROLES, MP-KEYS) | rare | medium | after | 3 |
| 29 | `Autocomplete` | Package (ours) | partly: a suggestion column under `text_field` fed by `TextField::on_change`; not a popup, and Up and Down stay in the field | the overlay layer; claiming arrow keys; combo-box roles; P3 "menu / dropdown" (planned) (MP-OVERLAY, MP-KEYS, MP-ROLES) | some | medium | after | 3 |
| 30 | Full-screen dialog (`Dialog.fullscreen`) | App | yes: `Navigator::push` a screen, with `BuildCx::on_back` | none | some | small | after (nothing to build) | — |
| 31 | `MaterialBanner` | Package (ours) | yes: `row`, `text`, `button`, `Semantics.live`, `announce` | none | some | small | after | 3 |
| 32 | `Tooltip` | Package (ours) | partly: `BuildCx::on_long_press` with `set_on_top` and `Position::Absolute` show a label on touch. Phone need only: a label on long press; hover tooltips go to the desktop parity map | the overlay layer; a tooltip role (MP-OVERLAY, MP-ROLES) | some | small | after | 3 |
| 33 | Popovers and context menus (`CupertinoContextMenu`, `ContextMenuRegion`) | Core | partly: `BuildCx::on_long_press_at`, `on_context_key` and `set_on_top`, as the text field's own menu does. Phone need only: a menu on long press; right-click menus go to the desktop parity map | the overlay layer (planned) and P3's "menu / dropdown" (planned) (MP-OVERLAY) | many | small once P3's menu exists | before OSS | 2 |
| 34 | `ListTile` | Core | yes: `row`, `text`, `icon`, `Text::max_lines`, `Semantics` | none: this row is the core work (a `list_tile` in `framebind-widgets`) | nearly every app: list rows | small | before OSS | 2 |
| 35 | `Badge` | Package (ours) | yes: `Position::Absolute`, `Offsets`, `Flex::radius`, `text`; the count goes in the host element's `Semantics.label` | none | many | small | after (can start now) | 2 |
| 36 | `DataTable`, `PaginatedDataTable` | Deferred to the desktop parity map | not triaged here | if the desktop map wants it: table roles and a custom layout hook (both in section 3, not counted for this row) | mainly desktop and admin screens | not triaged here | after (with the desktop platforms) | — |
| 37 | `CircleAvatar` | Package (ours) | partly: initials yes (`Flex::radius` with `RADIUS.full`, `text`); photos no | R1's texture primitive and `image(..)` (planned) (MP-TEXTURE) | many | small | after | 2 |
| 38 | `ExpansionTile`, `ExpansionPanelList` | Package (ours) | partly: `BuildCx::bind_children`, a height `tween` through `bind_layout`, a chevron `icon`; no expanded state in `Semantics` (a `value` string stands in) | an expanded state in `Semantics` (MP-ROLES) | many: settings, FAQs | small | after (can start now) | 2 |
| 39 | `Stepper` | Package (ours) | yes: `column`, `button`, `text`, `Semantics.position`, `Semantics.set_size` | none | some | small | after | 3 |
| 40 | `CarouselView` | Package (ours) | yes for drawn items: `BuildCx::on_pan`, `spring`, `bind_transform`, `Visual::clip`; photo items need images | R1 for photos (MP-TEXTURE) | some | medium | after | 3 |
| 41 | Adaptive constructors (`Switch.adaptive`, `Slider.adaptive`) | Package (ours) | yes: a compile-time `cfg!(target_os = "ios")` picks the widget | none | some | small | after (iOS) | 3 |
| 42 | `CupertinoPageScaffold`, `CupertinoNavigationBar`, `CupertinoSliverNavigationBar` | Package (ours) | partly: the bars compose; the collapsing large title needs scroll hooks and scale | a public scroller core; scale transforms (MP-SCROLL, MP-SCALE) | some: iOS-styled apps | medium | after (iOS) | 3 |
| 43 | `CupertinoTabScaffold`, `CupertinoTabBar` | Package (ours) | partly: `row`, `icon_button`, `Button::selected`; no tab role; a stack per tab needs nested navigators | a tab role; nested navigators (MP-ROLES, MP-NAV) | some: iOS-styled apps | medium | after (iOS) | 3 |
| 44 | `CupertinoButton` | Package (ours) | yes: `BuildCx::on_tap`, `on_press_change`, `on_activate`, `bind_visual`, `Semantics` with `Role::Button` | none | some: iOS-styled apps | small | after (iOS) | 3 |
| 45 | `CupertinoSwitch`, `CupertinoCheckbox`, `CupertinoRadio` | Package (ours) | partly: a canvas with `Role::Switch` and `Semantics.toggled`; no checkbox or radio role | checkbox and radio roles (P3's checkbox and radio need them too) (MP-ROLES) | some: iOS-styled apps | small | after (iOS) | 3 |
| 46 | `CupertinoSlider`, `CupertinoSlidingSegmentedControl` | Package (ours) | partly: the segmented control yes (`Button::selected`); the slider has no adjustable role and no arrow keys | an adjustable role; claiming arrow keys (MP-ROLES, MP-KEYS) | some: iOS-styled apps | small | after (iOS) | 3 |
| 47 | `CupertinoTextField`, `CupertinoSearchTextField` | Package (ours) | partly: wrap `text_field` and override `bind_visual`; its menu and handles keep Android's look (iOS spec, R8 row) | none for the box; a per-platform text menu is iOS host work | some: iOS-styled apps | small | after (iOS) | 3 |
| 48 | `CupertinoAlertDialog`, `CupertinoActionSheet` | Package (ours) | partly: `dialog` with its own body; an action sheet built in the root box as a dialog is | the overlay layer (MP-OVERLAY) | some: iOS-styled apps | small | after (iOS) | 3 |
| 49 | `CupertinoDatePicker`, `CupertinoPicker`, `CupertinoTimerPicker` | Package (ours) | partly: a wheel from `BuildCx::on_pan`, `spring` and `Visual::opacity`; no adjustable role, no arrow keys, no perspective | an adjustable role; claiming arrow keys; scale transforms (MP-ROLES, MP-KEYS, MP-SCALE) | some: iOS-styled apps | medium | after (iOS) | 3 |
| 50 | `CupertinoActivityIndicator` | Package (ours) | yes: `BuildCx::canvas`, `Painter::line` (round caps), a sleeping `ticker` | none | some: iOS-styled apps | small | after (can start now) | 3 |
| 51 | `CupertinoListSection`, `CupertinoListTile`, `CupertinoFormSection` | Package (ours) | yes: `column`, `row`, `text`, `divider`, `Flex::radius` | none | some: iOS-styled apps | small | after (iOS) | 3 |
| 52 | `CupertinoSliverRefreshControl` | Package (ours) | partly: `refresh` in Material 3's form (2026-12-25); not iOS's, where the content's own bounce shows the spinner | a public scroller core (MP-SCROLL) | some: iOS-styled apps | small after P3 | after (iOS) | 3 |

The placements of rows 41 to 52 assume one look in the core (iOS §15.4; widget packages decided by D-SCOPE-17). Rows 26 and 34 are core because nearly every app needs them and package versions of a list row or a button variant would split the look; the first-party app will likely write `list_tile` first and contribute it back. Row 33 is mostly covered by P3's planned menu once the overlay layer exists.

### Text

| # | Capability (as in the parity map) | Placement | Buildable today on the public API | What the core must provide first | How common | Size | Priority | Tier (roadmap §4.7) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 53 | Rich text (`Text.rich`, `RichText`, `TextSpan`) | Core | partly: a wrapping `row` of `text` pieces breaks only between pieces; a canvas draws single lines with `Painter::text` | styled spans in `framebind-text` and the text element (MP-SPANS) | many: bold words, links in text, search highlights | large | before OSS (roadmap R-CORE-16) | 2 |
| 54 | Inline widgets in text (`WidgetSpan`) | Core | no | styled spans with placeholders (MP-SPANS) | some | medium after spans | after | 3 |
| 55 | Italic, underline, strike-through, letter and word spacing, shadows (`TextStyle`) | Core | partly: underline or strike-through of one line drawn with `Painter::line` and `Painter::measure_text` on a canvas | more `TextStyle` fields (italic from the system's italic faces); per run, spans (MP-TEXTSTYLE, MP-SPANS) | many | medium | before OSS | 2 |
| 58 | `google_fonts` (first-party package) | Declined | no, by choice | none | some | none | never | — |
| 59 | Selectable text (`SelectableText`, `SelectionArea`) | Core | partly: `BuildCx::editable` over an `EditBuffer`, `EditBuffer::select_word_at`, `BuildCx::on_double_tap_at`, `clipboard_copy`; the handles and menu are private to `text_field` | none: this row is the core work (a read-only selectable text) | some | medium | after | 3 |
| 60 | Hyphenation | Declined | no | none | rare | none | never (revisit with localisation) | — |
| 130 | Autofill (`AutofillGroup`, `autofillHints`) | Core | no: `HostView` provides an empty autofill structure on purpose (spec §7.3) | opt-in autofill hints per field, and a host that reports only hinted fields (roadmap R-APP-5) | some: apps with sign-in forms | small | after | 3 |

Row 55 is much smaller than rows 53 and 54. Rows 56 (Text alignment) and 57 (Bundled fonts) left this file on 2026-11-16: alignment joined tier 1 (D-SCOPE-20) and an app may ship its own font as an opt-in (D-TEXT-08), so both are Planned and covered by [`parity-completion.md`](parity-completion.md).

Row 130 joined this file on 2026-11-16, when the maintainer decided what "Android Autofill" means (D-PLUGIN-10): the framework provides an autofill provider package (roadmap R-OFF-23, no Flutter row), and this row, fields receiving autofill from another provider, became a proposed low-priority item (R-APP-5). `HostView` deliberately gives autofill an empty structure today, and a vault app would normally keep it that way.

### State and architecture

| # | Capability (as in the parity map) | Placement | Buildable today on the public API | What the core must provide first | How common | Size | Priority | Tier (roadmap §4.7) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 61 | `async`/`await`, `Future`, `Stream` | Declined | no, by decision (D-REUSE-03) | none | many | none | never | — |

### Navigation and routing

| # | Capability (as in the parity map) | Placement | Buildable today on the public API | What the core must provide first | How common | Size | Priority | Tier (roadmap §4.7) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 62 | Named routes (`MaterialApp.routes`, `pushNamed`) | Declined | yes: a package could map strings to `Navigator::push` calls | none | some | none | never in the core | — |
| 63 | Declarative routing (`Router`, `go_router` first-party package) | Package (ours) | partly: a route enum mapped to `Navigator::push` and `pop`; the stack cannot be replaced in one step | navigator hooks: replace or reset the stack (`Navigator::reset()` is planned in BL 2.5 lock O-I1; replace is not) (MP-NAV) | some | medium | after | 3 |
| 64 | Deep links and app links (`go_router`, Android App Links, iOS Universal Links) | Package (ours) | partly: a plugin reads the launch intent through `PluginHost.activity`; a link that arrives while the app runs never reaches plugins | new intents delivered to plugins; navigator hooks (MP-INTENTS, MP-NAV) | many | small (hook) plus medium (package) | after | 2 |
| 66 | `Hero` | Package (ours) | no: `Navigator` gives no transition progress and nothing paints above both screens | navigator transition progress; the overlay layer; scale transforms (MP-NAV, MP-OVERLAY, MP-SCALE) | some | medium | after | 3 |
| 67 | State restoration (`RestorationMixin`, `restorationScopeId`) | App | partly: the app saves what it needs and rebuilds at start; the host passes no saved state (iOS §11.3: "None, as on Android") | app data directories, for a place to save (MP-DIRS) | some | small per app | after | — |

Row 67 is placed in the app because the iOS design states "None, as on Android" for state restoration (iOS §11.3): a process ended in the background starts fresh, which is the safe default.

Row 65 (Nested navigators) left this file on 2026-11-16: tabs with their own stacks joined tier 1 (D-SCOPE-20; roadmap R-CORE-19), so the row is Planned and covered by [`parity-completion.md`](parity-completion.md).

### Animation

| # | Capability (as in the parity map) | Placement | Buildable today on the public API | What the core must provide first | How common | Size | Priority | Tier (roadmap §4.7) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 68 | Switch animations (`AnimatedSwitcher`, `AnimatedCrossFade`) | Package (ours) | yes: `BuildCx::bind_keyed_children` or `bind_children`, `tween`, `Visual::opacity` through `bind_visual`, `after` to drop the old child | none | many | small | after (can start now) | 2 |
| 69 | `AnimatedList` | Package (ours) | partly: in a `scroll_view` column, `bind_keyed_children` and a height `tween` through `bind_layout`; `virtual_list` has no insert or remove hook | a public scroller core for long lists (MP-SCROLL) | some | medium | after | 3 |
| 70 | Lottie and Rive (packages) | Package (ours) | no | arcs and paths; gradients; scale and rotation; path clips (MP-PATH, MP-GRADIENT, MP-SCALE) | some | large | after | 3 |
| 71 | Animated icons (`AnimatedIcon`) | Package (ours) | partly: cross-fade two `icon`s with a `tween` on opacity; no morph | arcs and paths, for morphs (MP-PATH) | rare | small | after | 3 |

### Gestures and input

| # | Capability (as in the parity map) | Placement | Buildable today on the public API | What the core must provide first | How common | Size | Priority | Tier (roadmap §4.7) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 72 | Scale and rotation (`onScaleUpdate`) | Core | no: only the first pointer counts until it lifts | multi-touch in the gesture arena; scale transforms to show the result (MP-MULTITOUCH, MP-SCALE) | some: photos, maps, drawing | medium | after | 3 |
| 73 | Custom recognisers (`RawGestureDetector`, `GestureRecognizer` subclasses) | Core | partly: compose `BuildCx::on_down`, `on_pan`, `on_long_press_drag`, `on_double_tap_at` | a public recogniser API in the arena (MP-RECOGNISER) | rare | medium | after | 3 |
| 74 | Drag and drop (`Draggable`, `DragTarget`, `LongPressDraggable`) | Package (ours) | partly: `BuildCx::on_long_press_drag`, `frame_signal` of the targets, `set_on_top`, `bind_transform`. Phone need only: inside one app; between windows goes to the desktop parity map | none | some | medium | after | 3 |

### Theming and adaptivity

| # | Capability (as in the parity map) | Placement | Buildable today on the public API | What the core must provide first | How common | Size | Priority | Tier (roadmap §4.7) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 75 | Seed colours (`ColorScheme.fromSeed`) | Package (ours) | partly: a crate can compute a `Colors` (copy `theme(dark).colors`, assign fields); widgets ignore it | installable custom themes (BL P2 "theme-token structs", planned) (MP-THEME) | some | medium: tonal palette maths | after | 3 |
| 76 | Dynamic colour (`dynamic_color` package) | Package (ours) | partly: a plugin can read Android 12+ system colours through `Channel::call`; widgets ignore a changed theme | installable custom themes (MP-THEME) | some | small | after | 3 |
| 77 | Density (`VisualDensity`, `MaterialTapTargetSize`) | Deferred to the desktop parity map | not triaged here | if the desktop map wants it: a density token in installable themes (MP-THEME, not counted for this row); on phones touch targets stay 48 dp (component contract) | mainly desktop: compact density | not triaged here | after (with the desktop platforms) | — |
| 78 | Per-widget themes (`FilledButtonTheme`, `Theme` on a subtree) | Core | yes, since 2026-12-18: `theme_override` themes one widget or a subtree (Partial in the parity map: no theme per widget kind) | nothing more: installable themes and the subtree override are built (MP-THEME) | many: brand styling | medium | before OSS (roadmap R-CORE-15) | 2 |
| 79 | Orientation lock (`SystemChrome.setPreferredOrientations`) | Package (ours) | yes: `Channel::call`, and Kotlin sets `PluginHost.activity.requestedOrientation` | none | some | small | after (can start now) | 3 |
| 80 | High contrast (`MediaQuery.highContrast`) | Core | partly: a plugin can report the setting through `Channel::listen`; widgets cannot follow it | a high-contrast value in `Env`; installable themes (MP-ENV, MP-THEME) | some: accessibility | small | after | 3 |
| 81 | Foldables (`MediaQuery.displayFeatures`) | Package (ours) | partly: a plugin can emit hinge bounds (Jetpack WindowManager, a new Maven dependency) for the app's layout | none | rare | medium | after | 3 |

### Accessibility

| # | Capability (as in the parity map) | Placement | Buildable today on the public API | What the core must provide first | How common | Size | Priority | Tier (roadmap §4.7) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 82 | Semantics debugger (`showSemanticsDebugger`) | Tooling | partly: `App::accessibility_tree` in tests; nothing in a running app | a debug inspection hook in the host (MP-DEVHOOK) | rare: developers | small | after | 3 |

### Internationalisation

| # | Capability (as in the parity map) | Placement | Buildable today on the public API | What the core must provide first | How common | Size | Priority | Tier (roadmap §4.7) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 83 | Message catalogues (`gen-l10n`, ARB files, `AppLocalizations`) | Package (ours) | yes: a plain Rust crate (extending §8), with the locale from an app-local plugin (extending §7.3) | none; the locale in `Env` makes it shared (MP-ENV) | many | medium | after (can start now) | 2 |
| 84 | Plurals and selects (`intl` `Intl.plural`, ICU syntax) | Package (ours) | yes: plain Rust; CLDR plural rules are a new dependency or generated tables | none | many | small | after (can start now) | 2 |
| 85 | Date and number formats (`DateFormat`, `NumberFormat`) | Package (ours) | yes: plain Rust; CLDR data per locale weighs on the 5 MB budget (spec §4.3) | none; the locale in `Env` makes it shared (MP-ENV) | many | medium | after (can start now) | 2 |
| 87 | Locale switching (`Localizations.override`, `Localizations.localeOf`) | Core | partly: an app-local plugin reads the locale (extending §7.3); an in-app override is an app signal; no change notice while `locale` is not in `configChanges` (O-I4, open) | the locale in `Env`, with changes (MP-ENV) | many | small | before OSS | 2 |

Row 86 (Right-to-left locales) left this file on 2026-11-16 with row 14: full right-to-left support is planned for tier 2 (D-LAYOUT-04).

### Platform integration

| # | Capability (as in the parity map) | Placement | Buildable today on the public API | What the core must provide first | How common | Size | Priority | Tier (roadmap §4.7) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 88 | Direct JNI from app code (JNIgen) | Declined | no, by design (components design §3, anti-goal) | none | rare | none | never | — |
| 89 | File picker (`file_selector`, first-party; `file_picker`, community) | Package (ours) | yes for small files: `Channel::call`, Kotlin `PluginHost.startForResult` with `ACTION_OPEN_DOCUMENT`; large files need a file path or chunked reads (1 MiB default `max_message`) | app data directories, for large files (MP-DIRS) | many | medium | after (after the first release) | 2 |
| 90 | App directories (`path_provider`, first-party) | Package (ours) | yes: an app-local plugin replies `filesDir` and `cacheDir` from `PluginHost.activity` through `Channel::call` | none; this row is the package (R-OFF-4, proposed) | nearly every app: any database, cache or file | small | now: a database needs a path, and no document says where it comes from | 1 |
| 91 | Key-value storage (`shared_preferences`, first-party) | Package (ours) | partly: a small file under the data directory with `std::fs`; the directory needs a plugin today | app data directories (R-OFF-4 also proposes this store) (MP-DIRS) | many | small | after | 2 |
| 92 | Push notifications (`firebase_messaging`, Firebase package) | Package (ours) | partly: token and messages through `Channel::call` and `Channel::listen` while the app runs; a tap on a notification and delivery while closed do not reach Rust | new intents delivered to plugins; a headless entry point (MP-INTENTS, MP-HEADLESS) | many | medium | after | 2 |
| 93 | Sensors (`sensors_plus`, community) | Package (ours) | yes: `Channel::listen`, Kotlin `PluginHost.emit` from a `SensorEventListener` | none | some | small | after (can start now) | 3 |
| 94 | Connectivity (`connectivity_plus`, community) | Package (ours) | yes: `Channel::listen`, Kotlin `PluginHost.emit` from `ConnectivityManager.NetworkCallback`; `ACCESS_NETWORK_STATE` must be allowlisted (maintainer approval) | none | many | small | now: an app that works offline needs to know when the network is back, and no document says where that signal comes from | 1 |
| 95 | Sign-in (`google_sign_in`, first-party) | Package (ours) | yes: `PluginHost.startForResult`, or Credential Manager in Kotlin (a new Maven dependency) | none | some | medium | after  | 3 |
| 96 | Quick actions (`quick_actions`, first-party) | Package (ours) | partly: shortcuts can be set through `ShortcutManager`; a shortcut that opens the running app never reaches plugins | new intents delivered to plugins (MP-INTENTS) | rare | small | after | 3 |
| 97 | Background execution (`workmanager`, community; background isolates) | Package (ours) | partly: Kotlin-only work through WorkManager in a plugin's Kotlin half; Rust code runs only inside the UI host | none for Kotlin-only work; a headless entry point for Rust work (not planned, roadmap §7) (MP-HEADLESS) | some | large | after | 3 |
| 98 | Add to an existing native app (add-to-app) | Core | no: the host is a whole activity (`HostActivity`) | an embeddable host (a view, not an activity); the shared host crate (D-IOS-07) is a step (MP-HOST) | rare: teams moving an existing app | large | after | 3 |

Rows 90 and 94 are "now" because apps need a data path and a network signal early. Row 92: the components design §3 lists push notifications as "planned for later", but neither the components roadmap nor `roadmap.md` has an item; `roadmap.md` §7 places it with community packages, as here.

### Storage, networking and data

| # | Capability (as in the parity map) | Placement | Buildable today on the public API | What the core must provide first | How common | Size | Priority | Tier (roadmap §4.7) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 99 | WebSocket (`dart:io` `WebSocket`, `web_socket_channel`) | App | yes: an ecosystem crate on its own thread (`tungstenite`, for example) that hands each message to the UI thread through a `ui_channel` sender (extending §8.3) | none; the core-thread channel (BL 2.5 host O-I7, MP-WAKE) is built as `ui_channel` and `spawn` (milestone 2.5 part C, native comparison open) | some | small with a crate | now, as app work | — |
| 100 | Local database (`sqflite`, `drift`, packages) | App | yes: `rusqlite` on a thread | app data directories for the file (MP-DIRS); the core-thread channel (MP-WAKE) is built (milestone 2.5 part C, native comparison open) | many | small with a crate | now, as app work | — |
| 101 | Assets (`pubspec.yaml` `assets:`, `rootBundle`) | App | yes: `include_bytes!` compiles files in; larger files through a plugin that reads the APK's assets | none; R1 decides how pictures load from the bundle | many | small | after | — |
| 102 | Offline sync and conflict handling | App | yes: app logic | app data directories (MP-DIRS); the core-thread channel (MP-WAKE) is built (milestone 2.5 part C, native comparison open) | some | large per app | now, as app work | — |
| 129 | HTTP client (`http` package, `dart:io` `HttpClient`) | App | yes: a plugin over the platform HTTPS stack (extending §7), or a Rust client on its own thread that hands results to the UI thread through `spawn` or a `ui_channel` sender (extending §8.3) | none; the core-thread channel (BL 2.5 host O-I7, MP-WAKE) is built as `ui_channel` and `spawn` (milestone 2.5 part C, native comparison open) | nearly every app | medium | now, as app work, or the proposed official package (roadmap R-OFF-5) | — |

Row 129 joined this file on 2026-11-15, when the parity map moved the HTTP client from Planned to Not planned (the transport belongs to the app, completion check C8). Rows 99, 100, 102 and 129 are app work; "now" refers to that, not to framework work.

### Tooling and developer experience

| # | Capability (as in the parity map) | Placement | Buildable today on the public API | What the core must provide first | How common | Size | Priority | Tier (roadmap §4.7) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 105 | Widget inspector (DevTools) | Tooling | partly: `App::layout_of`, `testing::AppCounts::live_elements`, `testing::AppCounts::layout_nodes`, `App::accessibility_tree` in tests | a debug inspection hook in the host (MP-DEVHOOK) | many developers | large | after | 3 |
| 106 | CPU profiler (DevTools) | Tooling | yes: native profilers (simpleperf, Android Studio) on an unstripped library; nothing documented | none: a guide page | many developers | small | before OSS | 2 |
| 107 | Network view (DevTools) | Declined | no: the framework has no network layer and logs no payloads | none | some | none | never | — |
| 108 | Project creation (`flutter create`) | Tooling | partly: copy `examples/widget-pack` or `plugins/demo` and edit the build files by hand (extending §12) | app wiring without editing framework files (BL docs, planned) (MP-WIRING) | nearly every new app | medium | before OSS | 2 |
| 109 | Environment check (`flutter doctor`) | Tooling | yes: a script that compares installed versions with the toolchain list in `AGENTS.md` | none | many developers | small | before OSS | 2 |
| 110 | IDE support (VS Code and Android Studio plugins) | Declined | yes: rust-analyzer and Android Studio work as for any Rust and Kotlin project | none | many | none | never (document the set-up instead) | — |
| 111 | Debugger (DevTools debugger, IDE breakpoints) | Tooling | yes: LLDB through Android Studio's native debugger on a debug library; nothing documented | none: a guide page | many developers | small | before OSS | 2 |
| 112 | Flavours (`--flavor`, `--dart-define`) | Tooling | partly: Cargo features and `env!` give compile-time values; Gradle flavours are build configuration | app wiring without editing framework files (MP-WIRING) | some | small | after | 3 |
| 128 | Logging (`debugPrint`, `dart:developer` `log`) | Declined | yes in effect: `warn` records kinds and counts; an app logs its own events, never user text | none | many | none | never (decided, D-SEC-01) | — |

Row 128 joined this file on 2026-11-15, when the parity map moved Logging from Partial to Not planned (decided: no free-form text in logs, D-SEC-01; completion check B8). Rows 103 (Hot reload) and 104 (Hot restart) left this file on 2026-11-16: the maintainer decided to plan a hot-reload attempt, with fast restart first (D-SCOPE-15; roadmap R-DX-4), so both are Planned and covered by [`parity-completion.md`](parity-completion.md).

### Testing

| # | Capability (as in the parity map) | Placement | Buildable today on the public API | What the core must provide first | How common | Size | Priority | Tier (roadmap §4.7) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 113 | Driver tests (`flutter_driver`, Patrol, community) | Tooling | partly: Android's UI Automator reads the accessibility nodes the host exposes (not tried) | a debug automation hook for a supported path (MP-DEVHOOK) | some | medium | after | 3 |

Row 114 (CI and coverage) left this file on 2026-11-16: CI for the public repository from the first public release is planned (D-TEST-08; roadmap R-OSS-8).

### Platforms and distribution

| # | Capability (as in the parity map) | Placement | Buildable today on the public API | What the core must provide first | How common | Size | Priority | Tier (roadmap §4.7) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 115 | Android below API 30, and 32-bit Arm | Declined | no, by decision (D-SCOPE-02) | none | some | none | never (an OpenGL spec could lower the floor, but the OpenGL fallback is not scheduled since 2026-11-19, D-RENDER-05) | — |
| 116 | iPad layouts, multiple windows, Split View | Core | no: the iOS host is iPhone-only. Tablet need only: iPad layouts, Split View and several scenes on iPad (iOS §1.4 "recommended for a later spec") | a host with several windows (scenes) (MP-HOST) | some | large | after | 3 |
| 117 | Web | Declined | no, by decision (D-SCOPE-04) | none | many | none | never | — |
| 118 | Embedded and custom embedders | Package (ours) | no: `VulkanBackend::new` takes a host's `PlatformSurface`, and the only one is Android's (`framebind-android`) | the shared host crate `framebind-host` (D-IOS-07, planned) and a surface for each embedder's window kind (the port, `PlatformSurface`, exists) (MP-HOST) | rare | large | after | 3 |
| 119 | TV, watch, car | Declined | partly: an Android TV build may run with D-pad focus (untested) | none | rare | none | never as targets | — |
| 120 | Code push (Shorebird, third-party service) | Declined | no | none | rare | none | never | — |

### Security and privacy

| # | Capability (as in the parity map) | Placement | Buildable today on the public API | What the core must provide first | How common | Size | Priority | Tier (roadmap §4.7) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 121 | Code obfuscation (`--obfuscate`) | Declined | yes in effect: the native library ships stripped and R8 shrinks the Kotlin (`isMinifyEnabled`) | none | some | none | never (nothing to add) | — |
| 122 | Root and jailbreak detection | Package (ours) | yes: a Kotlin check behind `Channel::call` (Play Integrity is a Google service and a new data flow) | none | some: banking apps | small | after | 3 |

### Project and community

| # | Capability (as in the parity map) | Placement | Buildable today on the public API | What the core must provide first | How common | Size | Priority | Tier (roadmap §4.7) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 123 | Governance | Core | yes: documents only | none: project work (a governance and contribution policy) | every open-source project | small | before OSS | 2 |
| 124 | Production use | App | partly: apps can be built on today's API; none is in a store | none; none; a first app in a store | not an app feature | large (the first app) | now | — |
| 125 | Community and contributors | Core | yes: documents only | none: project work (contribution guide, the package list of section 5, R7's listing) | every open-source project | small | before OSS | 2 |
| 126 | Hiring pool | Core | no: it follows adoption | none: nothing to build; the guides for Rust developers are the lever | not an app feature | none | after | 3 |
| 127 | Support and security disclosure | Core | yes: documents only | none: project work (a security policy and an issue tracker at the public repository) | every open-source project | small | before OSS | 2 |

For these five rows, "Core" means the framework project itself (documents and processes), not a crate. `roadmap.md` R-OSS-7 holds the contribution guide and the security policy.

## 5. Package candidates

Each candidate is a unit that makes sense to build, test and share as one package; each is now a roadmap item the team builds (track H). Row numbers are section 4's.

| Package | Capabilities (rows) | Roadmap item (package, ours) | Needs from the core | Can start today? |
| --- | --- | --- | --- | --- |
| **Lists and paging** ★ | `PageView` (17), `CarouselView` (40), `ReorderableListView` (20), `AnimatedList` (69); the lazy grid (15) and sticky headers (21) are built in `framebind-widgets` | R-OFF-11 | None for the pager and carousel; MP-SCROLL for long animated or reorderable lists | Yes for 17, 40 and 20 in a `scroll_view` column |
| **Widget extras** ★ | `Badge` (35), `MaterialBanner` (31), `Stepper` (39), `ExpansionTile` (38), `FloatingActionButton` (27), `CircleAvatar` with initials (37), `Scaffold` (22) | R-OFF-12 | An expanded state for 38 (MP-ROLES); R-CORE-12 for avatar photos | Yes |
| **Motion helpers** ★ | Switch animations (68), animated icons by cross-fade (71) | R-OFF-13 | None; MP-PATH for icon morphs | Yes |
| **Small device plugins** ★ | Sensors (93), orientation lock (79), foldables (81), quick actions (96), root and jailbreak detection (122) | R-OFF-14 | None; MP-INTENTS for quick actions that open a running app | Yes for 93 and 79  |
| **Localisation** ★ | Message catalogues (83), plurals and selects (84), date and number formats (85) | R-OFF-15 | None; the locale in `Env` (R-CORE-17) lets packages share one locale | Yes: plain Rust, with the locale from an app-local plugin (extending §7.3) |
| **App storage and network state** | App directories (90), key-value storage (91), connectivity (94), file picker (89) | R-OFF-4, R-OFF-9 | None | Yes; 90 and 94 come first |
| **App chrome and routing** | `Drawer` (25), `SliverAppBar` (23), `NavigationRail` for tablets (24), `Hero` (66), declarative routing (63), deep links (64) | R-OFF-12, R-OFF-17 | MP-OVERLAY, MP-NAV, MP-INTENTS, MP-SCALE, MP-SCROLL | 24 yes; 63 in part; the rest no |
| **Form extras** | `Autocomplete` (29), `RangeSlider` (28), tooltip on long press (32) | R-OFF-18 | MP-OVERLAY, MP-KEYS, MP-ROLES; R-CORE-22 (slider) | No |
| **Cupertino look** | Rows 41 to 52 | R-OFF-16 | MP-ROLES, MP-KEYS, MP-SCROLL, MP-SCALE, MP-OVERLAY | In part: 44, 50, 51 today |
| **Theme tools** | Seed colours (75), dynamic colour (76) | R-OFF-19 | MP-THEME (R-CORE-15) | In part: the palette maths only |
| **Tables** | `Table` (12) | R-OFF-18 | MP-LAYOUTHOOK for content-sized columns; table roles | In part |
| **Vector animation** | Lottie and Rive (70) | R-OFF-20 | MP-PATH, MP-GRADIENT, MP-SCALE, path clips | No |
| **Push and background** | Push notifications (92), background execution (97), sign-in (95) | R-OFF-21, R-OFF-14, R-CORE-32 | MP-INTENTS; a headless entry point for Rust work (not planned) | In part: Kotlin-side work, and messages while the app runs |
| **Developer tools** | Semantics debugger (82), widget inspector (105), driver tests (113), environment check (109), project creation (108); hot restart (104) left this file on 2026-11-16 (Planned, R-DX-4) | Tooling: R-DX-3, R-DX-6, R-PKG-3 | MP-DEVHOOK, MP-WIRING | In part: 109 |

Charts are not among the rows; they are a natural package once arcs and paths exist (roadmap §2.3).

### Good first packages (★)

Five that can be built now on the public API only, following [`guides/extending.md`](guides/extending.md): by the team in the order of roadmap §4.7, or sooner by an app team that needs one, whose package then covers the item if it meets the criteria of roadmap §2.1:

1. **Lists and paging.** Many apps need a grid and a pager. The grid is built since 2026-12-25 (`virtual_grid` and `grid` in `framebind-widgets`). The pager is built from items the guide already uses (`on_pan`, `spring`, `bind_transform`), and is tested without a device through `App`.
2. **Widget extras.** Pure composition, the guide's §3 pattern (the loading button) applied five times. Each widget has a clear contract checklist (§3.8), which suits work in small steps.
3. **Motion helpers.** One small, well-bounded widget (a cross-fade switcher) whose correctness is fully testable: the end state, the dropped child, no frame at rest (§6.2 rules). It also answers roadmap R-CORE-21's open question with working code.
4. **Small device plugins.** The demo plugin is the model; the motion sensors at normal rates and orientation lock need no permission, have a tiny wire format and test with `TestNative`. They exercise the plugin path end to end, which R-PKG-2 and R-PKG-7 need real users for.
5. **Localisation.** Plain Rust with no UI dependency (extending §8): the easiest kind of package to test, and many apps need it. Its data size against the 5 MB budget (spec §4.3) is the one design point to settle first.

## 6. Declined items

The wording for the docs and the parity map.

| # | Capability | Why | Wording for the docs |
| --- | --- | --- | --- |
| 58 | `google_fonts` | Fetching fonts at run time is a network data flow to a third party; fonts come from the system (D-TEXT-01) | "Fonts are not downloaded at run time. Use the system fonts, or (decided 2026-11-16, D-TEXT-08) a font the app ships." |
| 60 | Hyphenation | Hyphenation dictionaries cost megabytes (as D-TEXT-04 found for Thai), against the 5 MB budget; Flutter's paragraph API offers none either | "No hyphenation. Long words break at grapheme boundaries. Revisited only with localisation." |
| 61 | `async`/`await`, `Future`, `Stream` | D-REUSE-03: no async runtime; plain threads and bounded channels | "No async runtime, by design. Run slow work on a thread and deliver the result to a signal with `spawn` or a `ui_channel` sender (R-CORE-2)." |
| 62 | Named routes | String routes lose type checking; `Navigator::push` takes a typed closure. Flutter itself does not recommend them | "No string routes in the core. Push screens with typed closures; a routing package may map names or URLs to screens." |
| 88 | Direct JNI from app code (JNIgen) | Anti-goal: "A plugin API that needs `unsafe` or JNI in plugin code" (components design §3) | "App and plugin code never call JNI. Platform code goes in a plugin's Kotlin (later Swift) half." |
| 107 | Network view (DevTools) | The framework has no network layer, and nothing may log payloads (AGENTS rule 7, D-SEC-01) | "No network inspector. An app's own transport may offer a redacted debug view; payloads are never logged." |
| 110 | IDE support (VS Code and Android Studio plugins) | Standard Rust and Kotlin tooling already applies; a framework IDE plugin would be maintenance for little gain | "No IDE plugin. Use rust-analyzer and Android Studio as for any Rust and Kotlin project." |
| 115 | Android below API 30, and 32-bit Arm | D-SCOPE-02; an OpenGL spec could revisit the floor (spec §9), and the OpenGL fallback is not scheduled since 2026-11-19 (D-RENDER-05) | "Android 11 (API 30) and later, 64-bit only." |
| 117 | Web | D-SCOPE-04 | "The web is not a target." |
| 119 | TV, watch, car | Not among the targets (D-SCOPE-04: Android, iOS, Windows, macOS, Linux) | "TV, watch and car are not targets. An Android TV build may run with D-pad focus, untested." |
| 120 | Code push | Loading code at run time conflicts with the security rules (no runtime code from outside the package) and with store rules for native code | "No code push. Updates ship through the stores." |
| 128 | Logging | Free-form text in logs is excluded so that no user text, key or token can reach them (D-SEC-01) | "The framework logs kinds and counts, never text. An app's own logs follow the same rule." |
| 121 | Code obfuscation | Nothing to add: the native library ships stripped and R8 shrinks the Kotlin (`isMinifyEnabled = true`) | "Release builds are stripped and shrunk; no separate obfuscation step." |

## 7. Deferred: desktop, to be compared against a desktop framework

The desktop parity map is roadmap item R-DESK-5, against the references the maintainer named on 2026-11-15: Qt for features, GPUI for measured performance, Flutter's desktop support, Electron, and .NET through WPF, Avalonia UI and WinUI 3, with a batteries-included widget kit as the aim ([D-SCOPE-13](decisions.md#d-scope-13)).

The maintainer's rule of 2026-11-15: Flutter is the parity reference for Android and iOS. Desktop (macOS, Windows, Linux) stays a target (D-SCOPE-04, D-DESKTOP-01), but its parity is measured against a desktop framework, in a map of its own. Rows that matter only or mainly on desktop are therefore not triaged here and are not counted in section 3.

**Deferred to the desktop parity map** (priority "after (with the desktop platforms)"):

| # | Capability | What the core would need, where obvious |
| --- | --- | --- |
| 36 | `DataTable`, `PaginatedDataTable` | Table roles and a custom layout hook (MP-ROLES, MP-LAYOUTHOOK) |
| 77 | Density (`VisualDensity`, `MaterialTapTargetSize`) | A density token in installable themes (MP-THEME); on phones touch targets stay 48 dp |

**Triaged here for the phone or tablet need only**; the desktop part goes to the desktop map:

| # | Capability | Triaged here for | Deferred to the desktop map |
| --- | --- | --- | --- |
| 18 | `Scrollbar`, `CupertinoScrollbar` | A fading scroll indicator and a fast-scroll thumb for long lists on phones | Hover, wheel and desktop scrollbar behaviour |
| 24 | `NavigationRail` | Landscape tablets and unfolded foldables | Wide desktop windows |
| 32 | `Tooltip` | A label on long press | Tooltips on hover |
| 33 | Popovers and context menus | A menu on long press, on P3's menu | Right-click menus |
| 74 | Drag and drop | Dragging inside one app | Drag and drop between windows |
| 116 | iPad layouts, multiple windows, Split View | iPad layouts and scenes (a tablet need) | Desktop multiple windows |

The primitive "hover, mouse buttons and the wheel" (BL 2d O-M26, roadmap R-DESK-1) counts for no row of this triage: on a phone or iPad with a mouse attached, taps already work (`PointerKind::Mouse` clicks act as touches). It belongs to the desktop map.

## 8. What this changes in the roadmap

All sixteen proposals of this file were folded into [`roadmap.md`](roadmap.md) on 2026-11-15, each into an existing item or as a new one; section 11 maps them. The placement differences this file found with the roadmap (app directories, connectivity, bundled fonts, switch animations, drag and drop, a lazy grid and sticky headers, the desktop items) are resolved, as proposals, in roadmap §5.2; the one that was the maintainer's (bundled fonts) was decided on 2026-11-16 (D-TEXT-08). Under D-SCOPE-14 the official and community distinction no longer applies: every package is the team's.

## 9. Decisions for the maintainer

The decisions are one merged list in [`roadmap.md`](roadmap.md) §8. This file's former questions map to it as follows:

| This file's question (2026-11-15) | Roadmap §8 |
| --- | --- |
| 1. Is right-to-left support a goal? | Decided 2026-11-16: yes, full support in tier 2, the start and end API in tier 1 (D-LAYOUT-04; R-CORE-18) |
| 2. Does rich text belong in the core? | Dropped: the placement test answers it (spans need the shaper); R-CORE-16 |
| 3. Is there an official packages set? | Dropped: under D-SCOPE-14 every package is the team's |
| 4. Hot reload? | Decided 2026-11-16: an attempt after a feasibility spike, fast restart first (D-SCOPE-15) |
| 5. May an app choose its own font? | Decided 2026-11-16: yes, as an opt-in (D-TEXT-08) |
| 6. Gradients in the core? | Dropped: spec §4.2 plans them; R-CORE-13, tier 2 |
| 7. Per-widget theme overrides? | Dropped: built with installable themes under D-SCOPE-14; R-CORE-15 |
| 8. CI for the public repository? | Decided 2026-11-16: yes, from the release (D-TEST-08) |
| 9. Nested navigators with P3's tabs | Decided 2026-11-16: tier 1 (D-SCOPE-20) |
| 10. A per-platform look in the core? | Decision 5, decided 2026-11-16: packages, not the core (D-SCOPE-17; a Cupertino-look package, R-OFF-16) |
| 11. Where a lazy grid and sticky headers live | Decision 5, decided 2026-11-16: packages (D-SCOPE-17; on R-CORE-25, R-OFF-11). Changed on 2026-12-12: both are in `framebind-widgets` for 0.1.0 ([D-VIEW-17](decisions.md#d-view-17)) |

## 10. How this file was checked

- The 127 rows were extracted from `flutter-parity.md` by a script (every table row in section 3 whose status cell is `**Not planned**`), and the count matched the map's own summary: 127.
- Each section 4 row was written against its parity row by position, with a check that the capability name matches; the tables were generated from that data, so the names are the parity map's exactly.
- A second script, independent of the generator, read this file's section 4 tables and the parity map's "Not planned" rows and compared the (area, capability) pairs. Result on 2026-11-15: 127 rows on each side, the same rows in the same order, none missing, none extra, no duplicates, row numbers 1 to 127, and every placement one of the seven values of section 1. The counts in section 2 and the ranking in section 3 were computed from the same data as the tables.
- Every "yes" names public items. Each Rust item named was checked in `docs/public-api/*.txt`; the Kotlin items (`PluginHost.activity`, `PluginHost.emit`, `PluginHost.startForResult`, `PluginHost.requestPermission`) in `android/host/src/main/java/dev/framebind/host/plugin/PluginHost.kt`. Two claims were checked in the code: `scroll_view` and `virtual_list` use only public `framebind-core` items plus the private helper `scroll_view_over` in `framebind-widgets`; `BuildCx::editable` is public and turns a text element into an editor over an `EditBuffer`.
- Nothing was built or run on a device.
- Re-checked on 2026-11-16 after the maintainer's decisions: the same comparison finds 121 rows on each side, none missing, none extra, no duplicates (rows 14, 56, 57, 65, 86, 103, 104 and 114 retired, row 130 added); section 2 recomputed from the tables.
- Re-checked on 2026-11-15 after the parity map's corrections: the same comparison script finds 128 rows on each side, none missing, none extra, no duplicates (row 1 retired, rows 128 and 129 added). The counts of section 2 were recomputed from the tables.

## 11. Mapping of this file's proposals to roadmap items

| Id | Proposal | Ties to | Became (roadmap item) | Tier |
| --- | --- | --- | --- | --- |
| R-TRI-1 | Accessibility roles and states beyond R-CORE-10: checkbox, radio, tab, combo box, list box, menu, table and cell, tooltip, and an expanded state. The roles P3 needs land with P3 | MP-ROLES | R-CORE-24 | 1 (with P3), 3 |
| R-TRI-2 | A public scroller core (the offset-driven container `scroll_view_over` is inside `framebind-widgets`) and scroll start and end events, so slivers, sticky headers and grids with variable tiles can be packages | MP-SCROLL | R-CORE-25 | 1 (events), 3 (scroller core) |
| R-TRI-3 | Schedule R-OFF-4 (app directories and preferences) early: a database or a cache needs a path | MP-DIRS | R-OFF-4 | 1 |
| R-TRI-4 | Navigator: replace the whole stack in one step, and transition progress for shared-element transitions | MP-NAV | R-CORE-19 | 2 |
| R-TRI-5 | High contrast in `Env`, beside the locale | MP-ENV | R-CORE-26 | 2 (locale), 3 (high contrast) |
| R-TRI-6 | One design for offscreen layers: blur (spec §4.3), true group opacity, colour filters, blend modes, cached layers | MP-OFFSCREEN | R-CORE-27 | 3 |
| R-TRI-7 | New intents delivered to the plugins that ask for them (links, shortcuts, notification taps) | MP-INTENTS | R-CORE-19 | 2 |
| R-TRI-8 | Input injection in the debug-only hook, for driver tests | MP-DEVHOOK | R-DX-3 | 3 |
| R-TRI-9 | An embeddable host (a view, not an activity) and several scenes on iPad | MP-HOST | R-CORE-28 | 3 |
| R-TRI-10 | A custom layout delegate and baseline alignment in `framebind-layout` | MP-LAYOUTHOOK, MP-BASELINE | R-CORE-30 | 3 |
| R-TRI-11 | Paragraph alignment split out of R-CORE-16: it needs no font-crate move | MP-TEXTSTYLE | R-CORE-29 | 1 (since 2026-11-16) |
| R-TRI-12 | A public gesture recogniser API | MP-RECOGNISER | R-CORE-20 | 3 |
| R-TRI-13 | Core widget additions: `ButtonVariant::Outlined`, `list_tile`, a scroll indicator on `scroll_view` and `virtual_list`, a long-press context menu on P3's menu | Rows 26, 34, 18, 33 | R-CORE-31 | 2 |
| R-TRI-14 | Connectivity as an official plugin | Row 94; "App storage and network state" | R-OFF-9 | 1 |
| R-TRI-15 | Guide pages for the native profiler and debugger, and an environment-check script | Rows 106, 109, 111 | R-OSS-7, R-PKG-3 | 2 |
| R-TRI-16 | Seed R-PKG-4's listing and R-OSS-7's contribution guide with section 5's candidates and the five good first packages | Section 5 | R-PKG-4, R-OSS-7 | 2 |
