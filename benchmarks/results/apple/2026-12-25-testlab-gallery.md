# The gallery on Firebase Test Lab iPhones, 2026-12-25

The first runs of Framebind's gallery on real iPhones. It starts, draws and takes touch and typing on both phones, with no crash and no Metal error. The scripted flings ran at 60 Hz on the 120 Hz iPhone 16 Pro until the display link asked for more; with that change they run at 120 Hz with no late frame.

| | iPhone 16 Pro | iPhone SE (third generation) |
| --- | --- | --- |
| iOS | 18.3.2 | 26.3.1 |
| Display | 120 Hz, 402 x 874 pt at 3x | 60 Hz, 375 x 667 pt at 2x |
| GPU family | `metal=apple9` | `metal=apple8` |

**Build.** The working tree of 2026-12-25 over d2ecc1fca, `scripts/build-apple.sh ipa --release --codegen llvm`, Xcode 26.6, Rust 1.100.1. Test Lab signs it again. `scripts/lab-iphone.sh` packs the app beside the UI test `apple/Gallery/lab/GalleryLab.swift`; the shape of the runner is that of an earlier probe.

**Runs.** Four, each passed at its first attempt. "Passed" says only that the test ran to its end: it records and does not judge.

| Run | Phone | What it had |
| --- | --- | --- |
| 1 | iPhone 16 Pro | All five tests. The test missed the tab bar's Pages button and the slider |
| 2 | iPhone 16 Pro | All five, those two lookups corrected, and the frame-rate range in `FrameDriver.swift` |
| 3 | iPhone SE | All five. On the small screen the test left Home by mistake, so most glass pictures were missed |
| 4 | iPhone SE | The glass test only, corrected |

## The answers

### 1. It starts and draws

Every start on both phones logged `fonts=1`, `plugin_halves=5` and `metal=`, and `fonts_chain=36` (16 Pro) or `37` (SE). There was no `start_error`, no `fonts_skipped`, no Metal error and no crash report of the gallery. Metal's only message is a warning about an unused constant `PI` in one shader.

From the `plugin_halves=` line to the `metal=` line took 406 and 431 ms (16 Pro) and 587 ms (SE) at the first start after an install, and 11 to 19 ms at every later one. The Metal compiler's warnings fall inside that time, so it looks like the shaders being compiled from source; this was not measured on its own.

### 2. The glass

By eye, on the pictures. No pixel comparison was made: the reference has another font and another screen size.

- **It matches the reference** on both phones: Regular, Clear and Blur, dark and light, the slider at 0 and 100 %, the dialog, the list under the tab bar. The mirrored text at a bar's edge is in the reference's pictures too.
- **A pressed glass button** turns from the colour under it to a neutral grey (16 Pro).
- **On the 16 Pro the coloured strip ends above the tab bar**, and Home cannot be scrolled to put it there. The bar over the strip is therefore answered by the SE.
- **Fault: the chosen tab can be unreadable.** With the blue band under it, the blue "Home" almost disappears in dark: Clear, Blur, and Regular at 50 and 100 %. It is weak in light with Clear. At 0 % it is readable.
- **Fault: a dialog's dimming stops below the status bar**, a bright strip in light. The reference shows the same, so it is layout and not the GPU.

### 3. The frame rate

The ten scripted flings (`--lab report=0,open=list_flings`), per 4 s line. One run for each column.

| | 16 Pro, before (run 1) | 16 Pro, after (run 2) | SE (run 3) |
| --- | --- | --- | --- |
| Frames in 4 s | 240 | 479 to 480 | 239 to 241 |
| Rate | 60 Hz | **120 Hz** | 60 Hz, its display's |
| Longest gap while flinging | 16.7 ms | 8.4 ms | 16.7 ms |
| Late frames while flinging | none for 60 Hz | **none** (`over_12500us=0`) | none after the start (`over_25000us` stays 1) |
| CPU time in 4 s, first and last fling | 545 and 354 ms | 861 and 685 ms | 802 and 492 ms |
| CPU time a frame, first and last fling | 2.3 and 1.5 ms | 1.8 and 1.4 ms | 3.3 and 2.1 ms |
| Memory while flinging | 104.6 to 106.6 MB | 105.6 to 108.6 MB | 38.2 to 40.2 MB |
| Memory at rest after it | 61.0 MB | 61.1 MB | 32.0 MB |
| Frames at rest, 16 s | **0** | **0** | **0** |
| CPU time at rest, in 4 s | 0.3 to 0.7 ms | 0.3 to 0.7 ms | 0.4 to 1.0 ms |

- `CADisableMinimumFrameDurationOnPhone` alone did not give 120 Hz. `CADisplayLink.preferredFrameRateRange` (80 to 120, preferred 120) did; it is the range the iOS host design names for full motion (section 4.4).
- 120 Hz costs about 1.6 to 1.9 times the CPU time of 60 Hz while something moves, and nothing at rest.
- The 16 Pro was in landscape during runs 1 and 2 of this test: it kept the turn of the test before.
- **Flings by the test's finger** (12 fast drags) were less even: `over_25000us` reached 5 on the 16 Pro (longest gap 28 ms) and 26 on the SE (50 ms). The UI test asks the app for its element tree between drags, on the same thread, so these gaps are not shown to be Framebind's own.

### 4. Input and the app's life

| | Result |
| --- | --- |
| Touch | Works on both: two taps gave a count of 2 |
| Scroll | Works on both |
| Back from the left edge | Works on both: List to Pages |
| The system keyboard | Works on both: capital first letter, suggestions, "next"; "Ada" typed with its keys. The password shows as dots, and its value reads as dots to accessibility |
| Rotation | The 16 Pro app lays out in landscape, clear of the island. The turn came one order late in both runs; whose delay it is, is not known. The SE did not turn: its status bar shows the rotation lock |
| Background and foreground | Works on both, state kept. A password shown in clear was dots again after the return (SE) |
| App switcher | **Not seen.** On the 16 Pro the phone was in landscape and the swipe did nothing; on the SE two presses of Home gave the home screen |

An iPhone shows no round handle under the caret of a tapped field; the gallery shows Android's.

**Accessibility.** The test found pages, rows, tabs, buttons and switches by their labels. Text fields and the slider are of type `Other` to a UI test, so `app.textFields` and `app.sliders` find neither. The password's "Show" is no element of its own, by design: it is the field's custom action.

### 5. The fonts (task AR14)

The UI test asked CoreText with the shell's own `FontDiscovery.swift`, in the test's process and not the app's.

- **Primary, both phones:** `/System/Library/Fonts/Core/SFUI.ttf`.
- **Folders, both phones:** `Core`, `CoreAddition`, `CoreUI`, `LanguageSupport`, `UnicodeSupport` and `WebFonts` below `/System/Library/Fonts`, and `/System/Library/PrivateFrameworks/FontServices.framework/CorePrivate` (PingFang).
- **None is skipped.** All lie in the two allowed folders, and the app logged no `fonts_skipped`. The folder rule needs no change for these two versions of iOS.

## What is not known

- The app switcher's picture (tasks AR11 and AR22).
- GPU time, battery use and heat: nothing here reads them, and each number above is from one run.
- Low Power Mode, Reduce Transparency and Increase Contrast on a phone: all were off, and a UI test cannot set them.
- The cause of the gaps in the finger's flings.
- An iPhone 16 Pro on iOS 26, and VoiceOver.

## To run it again

Build and pack on a Mac, from the repository's root. The Rust library holds paths under the home folder, which the script refuses unless it is told that the user there names no person:

```sh
scripts/build-apple.sh ipa --release --codegen llvm && LAB_IPHONE_HOME_IS_NOBODY=1 scripts/lab-iphone.sh
```

Then run that zip from the repository's root on the Mac with `gcloud`:

```sh
scripts/lab-iphone.sh --run --zip <file> --device model=iphonese3,version=26.3
```

`--run` takes one device run for each phone. The app's lines are in the result bundle: `xcrun xcresulttool export diagnostics`, the file `StandardOutputAndStandardError-dev.framebind.gallery.txt`. `scripts/lab-iphone-test.sh` tests the script's arguments and masking with a stub `gcloud`.
