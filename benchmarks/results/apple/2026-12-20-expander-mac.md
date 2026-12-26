# The expander on the native Mac (DW8), 2026-12-20

The native twin is the SwiftUI twin's Desktop page built as a Mac app (`scripts/build-apple.sh twin-mac`, `--open desktop`): its Expanders section is two `DisclosureGroup`s, "Details" closed and "Shortcuts" open at start, under the card's title, its hint and the line that says which are open (`DesktopExpanders.swift`). The gallery's side is the Desktop page's Expanders card (`crates/framebind-gallery/src/desktop/expanders.rs`). Both were built from a copy of `6585dfac` with the DW0 and DW8 files laid over it, on macOS 27.3.

## What was checked

| Check | Result |
| --- | --- |
| `scripts/build-apple.sh mac --check`, the gallery with the Desktop page | exit 0; `fonts=1`, `metal=apple9` |
| `scripts/build-apple.sh twin-mac` and `twin` | exit 0 |
| The expander in tests with no device (`expander/tests.rs`, 11 tests): the expanded state in the tree, Expand and Collapse, a second Expand before a frame refused, a click, Enter, Space, Right and Left, the hover fill, a closed body holding no elements, signals or handlers, an open costing its body's build and its row's change, the chevron's turn coming to rest, the row's height at each density's floor | pass |
| Core's mapping (`accessibility/tests/expanded.rs`, 5 tests): the state and the two actions on the node, only a usable disclosure offering them, a stale or unoffered request refused | pass |
| Heap operations of the first open, from the write to the settled frame | 268: the body's build alone in a `show_when` 235, the row's own change alone 30, and 3 more |
| Frames at rest after the chevron's turn | none asked (`assert_at_rest`) |
| The twin's tree on its Desktop page (`ax-dump`) | each `DisclosureGroup` is an `AXDisclosureTriangle` named by its title, with a value (its state) and no action in the list `ax-dump` reads |

## What was not checked

- The accessibility comparison of the two Desktop pages. `ax-dump` reads the twin's page, but the gallery built from `6585dfac` shows no element of its page to the Mac's accessibility API: its window holds two empty groups, and `--press Desktop` finds nothing to press (exit 1). The native Mac's accessibility mapping is not in `6585dfac`. `bun scripts/ax-compare.ts desktop` on the gallery's start page against the twin's Desktop page exits 1 with 6 gallery elements against 78; that comparison says only that the gallery's tree is missing.
- The expanded state on the Mac: no host exposes the state or the expand and collapse actions; the gallery's row works through Click, where the system's disclosure triangle carries its state as its value.
- The look against the system's disclosure triangle, side by side, and a try with the mouse, the trackpad and the keys: not done; it needs a person at the Mac.
- Frame time, CPU and memory: not measured on the Mac (the Mac comparison script, DWM, does not exist).
- Windows and Linux: not measured (the GTK and WinUI twins do not exist; hosts tasks T1 and T2).

## Differences from the system's disclosure group

- The system's group is an `AXDisclosureTriangle` with its state as the value; the expander's row is a button with AccessKit's expanded state, which no host maps.
- The two were not seen side by side, so where the system draws its triangle and how it turns is not recorded here; the expander's chevron sits at the row's start, points right while closed and turns down over 150 ms.
- The twin's Shortcuts body is three texts in the form's rows; the expander's body is a column in the card.
