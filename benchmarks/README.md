# Benchmarks

Framebind is measured against a native app that does the same thing: the same screens, release build against release build, on the same phone, with the same scripted input. This folder holds the comparison apps and the reports.

The bar is the native app, not another cross-platform framework. On Android it is Jetpack Compose. An app built with Framebind should use no more memory, processor time and energy than the Compose screen, and less where it can.

## The comparison apps

| Folder | What it is | Used for |
| --- | --- | --- |
| [`android-compose/`](android-compose/README.md) | The gallery's pages in Jetpack Compose and Material 3, written as an Android developer writes a Compose app | The native comparison on Android |
| `android-views/` | Home, List and Fields with the platform's own views only: no AndroidX, no Compose, no library in the APK. Frozen: no page is added | The leanest native app, as context |
| [`android-flutter/`](android-flutter/README.md) | Home, Pages, List, Controls, Feed, Sheets and Transition in Flutter with Material 3 | Context only |
| [`apple-swiftui/`](apple-swiftui/README.md) | The gallery's pages in SwiftUI with the system's own styles | The native comparison on Apple systems |

[`desktop/SPEC.md`](desktop/SPEC.md) describes one dashboard, built in Framebind, GPUI, Rune, AwAUI and One, each in its folder beside it. [`desktop/runner`](desktop/runner/README.md) measures the finished apps on a Mac from outside: processor time and energy, memory, start and the frames that reach the screen. It shows where Framebind stands among desktop frameworks; the bar stays the native app. No results are published here yet.

The gallery is Framebind's sample app. None of the comparison apps is published, and their libraries are dependencies of these apps only, never of the framework.

## Build and run a comparison

`scripts/compare.sh` installs both apps on one Android phone, drives them by accessibility label with the same input, and reads the same system counters for both.

You need bash, `adb`, the Android SDK and NDK, JDK 17, and a phone with USB debugging that is free for the run: the script installs apps and sends input. With more than one device attached, set `ANDROID_SERIAL=<serial>`. Run from the repository's root.

```sh
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
scripts/build-android.sh release --codegen llvm                              # the gallery
(cd android && ./gradlew -p ../benchmarks/android-compose :app:assembleRelease)
scripts/compare.sh run page:list --apps gallery,compose
scripts/compare.sh summarise benchmarks/results/android/raw/<file>.tsv
```

`scripts/compare.sh build` builds the platform-views app, which is the default partner (`--apps gallery,twin`). The Flutter app is built as its README says (`--apps gallery,flutter`).

| Option of `run` | What it does |
| --- | --- |
| `--runs N` | Runs for each app. Default 5; 10 for `launch`, `return:list` and `page:https`; 3 for `battery` |
| `--apps` | `gallery` and one of `twin`, `compose`, `flutter`. `gallery:<key>=<value>` sets one renderer switch, to compare two settings |
| `--variant release\|debug` | Which builds are measured. Compare release builds |
| `--raw <file>` | Where the raw rows go. Default `results/android/raw/<date>-<scenario>.tsv` |
| `--no-compile` | Installs again and skips the ahead-of-time compile |

`scripts/compare.sh layers` prints the layers each app has and the one whose frames the script reads. If it picks none, name it with `--layer <app>=<name>`.

## Scenarios

| Scenario | What is measured |
| --- | --- |
| `launch`, `settled`, `rest`, `background`, `size` | Start, memory after use, processor and frames while nothing moves or the app is away, APK size |
| `page:list`, `gestures`, `motion`, `text`, `fields`, `plugins`, `drawing`, `widgets`, `widgets-stepped` | A scripted window on that page of the gallery |
| `all` | The two rows above, without what follows. The Compose app does not have every page of the second row |
| `battery` | A minute of list flings and a minute at rest, from Android's `batterystats` |
| `return:list` | The first frame after a return from Home |
| `page:feed`, `sheets`, `sheets-island`, `transition` | Heavy screens over a feed of cards |
| `page:mixed`, `refresh`, `grid`, `sections` | Rows of different heights, pull to refresh, a grid, sticky headers. Compose only |
| `page:images` | Flings over photos. Compose only |
| `page:glass`, `glass-gpu` | Rows under a glass bar. Compose only |
| `page:list-gpu` | The list flings, for GPU time alone. Not with Flutter |
| `page:https` | 10 requests of 1 MiB and of 32 MiB against a direct platform call. Compose only |

`page:https` needs both apps built to trust a throwaway certificate (`build-android.sh --lab-https-ca <pem>`, and `-Pframebind.labHttpsCa=<pem>` for the Compose app), `scripts/lab-https-server.ts` running with that certificate, and `adb reverse tcp:8443 tcp:8443`. Delete the certificate after the run.

## What makes the numbers comparable

- **Release builds of both apps**, compiled ahead of time on the phone (`cmd package compile -m speed -f`), so neither runs half compiled.
- **One phone**, the same font scale, display size and OS build for both. The script gives no verdict when these differ.
- **The same input**, by accessibility label and at the same times. Input goes only to the app that has the focus.
- **Order.** The two apps run in turn, and every second round runs them in reverse, so that drift of the phone hits both.
- **State of the phone.** The script waits for thermal status 0, and refuses to run with battery saver on or 20 % battery or less.
- **No extra work for one side.** The gallery's frame report, which costs GPU time, is off in every scenario but the two `-gpu` ones.

## How to read a summary

Each row has the median of each app, its spread (highest minus lowest run), the number of runs and a verdict. Lower is better for every judged measure.

| Verdict | Meaning |
| --- | --- |
| level | The medians differ by no more than the larger spread, or than the smallest difference the measure can tell apart |
| ahead, behind | Framebind is lower or higher than that |
| design differs: ... | The two apps do not do the same work in this row, so it is not judged: for example one draws more frames, or the two GPU times are measured in different ways |
| no verdict | Fewer than 3 runs a side, unequal runs, or different app versions, conditions or OS builds |

Runs pair up by number, and a pair with an invalid run (frames lost, clock changed) is left out. A verdict holds for that phone, that build and that day. A difference inside the spread is not a difference.

GPU time gets no verdict: Android's figure for a native app includes the wait before the GPU starts, and Framebind's comes from timestamps on the GPU, sampled about once a second.

## Reports

| Report | What it holds |
| --- | --- |
| [Lists against Compose](results/android/2026-12-26-poco-lists.md) | Processor time and missed frames on four list screens; pull to refresh without a verdict |
| [The glass bar against Compose](results/android/2026-12-26-compose-glass.md) | Processor, frames and memory under a glass bar; behind at the start of a fling and in native heap |
| [The late frame at a fling's start](results/android/2026-12-27-fling-start.md) | A trace and an A/B of the fix, Framebind only |
| [What an app weighs](results/android/2026-12-26-app-size.md) | Library and APK sizes and what they are made of |
| [Launch, memory, list and page changes](results/android/2026-12-08-poco-session.md) | A slower cold start than Compose, the first frames of page changes, the clipboard clear in the background |
| [Feed and transition energy, Pixel 8](results/android/2026-12-04-pixel8-fair-rerun.md) | Power rails against Compose and Flutter |
| [Pixel 6](results/android/2026-11-21-pixel-6.md) | List, memory and `batterystats` estimates against Compose and Flutter, on an older build |
| [The iPhone's privacy cover](results/apple/2026-12-27-testlab-privacy-cover.md) | What the app switcher keeps. A security check, not a comparison |

Older builds read differently from newer ones. Each report names its builds.

## Energy

The `battery` scenario gives Android's own estimate, which is good for comparing two apps on one phone and is not a metered figure. The energy probes read the power rails of a Pixel in Firebase Test Lab: [`scripts/lab-energy.sh`](../scripts/lab-energy.sh) builds them, its header lists what each one measures, and `--run` needs `gcloud` signed in to a Firebase project.

## What the numbers cover

- **Android, against Jetpack Compose.** There are no results for the iPhone, the Mac, Linux or Windows.
- Few phones, and no low-end one.
- No energy results for the list, grid, glass and image screens.
- Runs of a few minutes, no long sessions.
- The gallery's sample pages, not the screens of a real app.
- Builds made with the forge compiler, unless a report says otherwise. An app of your own is built with LLVM.
