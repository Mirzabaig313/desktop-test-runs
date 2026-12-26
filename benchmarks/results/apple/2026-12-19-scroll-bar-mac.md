# The scroll bar on the native Mac (DW3a), 2026-12-19 and 2026-12-20

The native twin is the SwiftUI twin's List page built as a Mac app (`scripts/build-apple.sh twin-mac`, `--open list`): a SwiftUI `List` on macOS draws the system's scroller, an `NSScroller` that follows the system's "Show scroll bars" setting. The gallery's side is the List page (10,000 rows) and the Desktop page's Scroll bars card (three scrolling columns of 60 lines: the look's bar, one that stays, and none). Both were built from a copy of `6585dfac` with the work of tasks DW0, DW8, W5 and DW3a over it, on macOS 27.3, on 2026-12-20.

## What was checked

| Check | Result |
| --- | --- |
| `scripts/build-apple.sh mac --check`, the gallery with the bar and its card | exit 0; `fonts=1`, `metal=apple9`, `ok check` |
| `scripts/build-apple.sh twin-mac` | exit 0 |
| The bar in tests with no device (`scroll/tests/bar.rs`, 27 tests): the thumb's place and length, a thumb drag, a drag beside the thumb going to its owner, a drag on the track and a wheel over the bar scrolling the view, a track click, the fade with no frame between its steps and its rest, the pointer's hold, the hold after a leave and after the pointer leaves the window, the hidden bar letting input through, a bar that stays taking room beside the rows, a horizontal view, accessibility and Tab, the bar built only where it can show, density and look switches, a switch to `Touch` during a drag or a fade, a resize and a fading bar's wake that lay out nothing | pass |
| Heap operations of a thumb drag's move and its frame, and of a wheel step under a fading bar and its frame | 0 and 0 |
| Frames at rest after the fade | none asked, and no wake time |
| The twin's tree on its List page (`ax-dump`) | two `AXScrollArea`s with the four page actions; no `AXScrollBar` element while the overlay scroller does not show. The dump stops at the tool's cap of 20,000 elements (the List's 10,000 rows) |

## What was not checked

- The accessibility comparison of the two List pages. `ax-dump` from `6585dfac` refuses the native Mac gallery (`dev.framebind.gallery.mac` is not on its list); a later version, not committed that day, reads it. The gallery's window then shows 5 elements and no element of its page: the native Mac's accessibility mapping is not in `6585dfac`, as DW8's results file records. `bun scripts/ax-compare.ts list` exits 1, with 5 gallery elements against 19,998 twin elements; that says only that the gallery's tree is missing. Framebind's bar is hidden from accessibility services (a test checks it).
- The look of the bar against the system's scroller, side by side, and a try with the mouse, the trackpad and the keys: not done; it needs a person at the Mac.
- Frame time, CPU and memory: not measured on the Mac (the Mac comparison script, DWM, does not exist).
- The system's "Show scroll bars" setting: not followed; that is task DW3b.
- Windows and Linux: not measured (the GTK and WinUI twins do not exist; hosts tasks T1 and T2).

## Differences from the system's scroller

- The system's overlay scroller widens while the pointer is over it; Framebind's keeps its width.
- A bar that stays (the Soft look's `Compact`, or `ScrollBar::Always`) takes room beside the content, as the system's legacy scroller does; a bar that fades lies over the content's edge, as the system's overlay scroller does.
- The look's default bar (`DEFAULT_SCROLL_BAR_STYLE`, which the Glass look takes until it sets its own) is a 6 dp thumb that holds 800 ms after the last move and fades in 5 steps 40 ms apart; the system's timing was not measured.
