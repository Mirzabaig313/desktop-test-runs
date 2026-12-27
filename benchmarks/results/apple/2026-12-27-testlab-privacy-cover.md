# The iPhone's privacy cover on Firebase Test Lab, 2026-12-27

What two iPhones show while the gallery leaves the screen and comes back ([D-IOS-24](../../../docs/decisions.md#d-ios-24)). The cover holds: the app switcher shows the page's colour, on the live card and in the picture iOS keeps, and no return showed an old picture. An app that turned the cover off did leak: the kept picture held a revealed password. That is changed since, and on both phones the picture no longer shows it (section 5).

| | iPhone 16 Pro | iPhone SE (third generation) |
| --- | --- | --- |
| iOS | 18.3 | 26.3 |
| Display | 402 x 874 pt at 3x | 375 x 667 pt at 2x |

**Build.** `scripts/build-apple.sh ipa --release --codegen llvm` with the lab's scene delegate (`apple/Gallery/lab/cover/LabSceneDelegate.swift`), Rust 1.101.0. The control is the same gallery from a tree without the cover: its page has to show, or the pictures prove nothing. It did, in every trip.

**Runs.** Two on each phone. The first of each had all tests but the two long ones; the second ones asked again what the first left open: the SE's a part of the trips, the 16 Pro's 30 returns and 8 trips with the cover off. "Passed" says only that a test ran to its end: the tests record and do not judge. Test Lab gives no film of an iPhone, so the tests take pictures about 0.1 s apart.

## The answers

### 1. The app switcher

A trip is: the switcher opened slowly over the app, back, Home, the switcher again, and the return through the card.

| With the cover | Live card | Picture iOS keeps |
| --- | --- | --- |
| Fields, a password in clear | page colour | page colour |
| Images, Text | page colour | page colour |
| Fields, the keyboard up | **page colour with the keyboard on it** | page colour, no keyboard |
| The share sheet open | page colour | page colour |
| Light changed to dark while away | not asked | the dark page's colour |
| The return cut short by Home, four times | not asked | page colour |
| After a turn of the phone | not asked | page colour |

- "Page colour" is measured: no pixel inside the card differs from its middle colour by more than 8 levels.
- **The keyboard lies over the cover while the app is only inactive**, with the typed word among its suggestions. It is a limit that stays.
- The SE did not turn (its rotation is locked), so a return after a real turn is not known there.

### 2. The return

- **No old picture.** 30 returns on the 16 Pro, a password in clear before each, the pictures of each 7 ms later than those of the one before: 230 pictures from 0.3 s before to 0.74 s after `sceneWillEnterForeground` began. None shows the password or an old page. No picture was asked for between 40 and 120 ms.
- The page is in sight about 0.3 s after `sceneWillEnterForeground` began, which is when iOS calls the scene active. Before that the page is empty, in its own colour.
- **After Control Centre the page stays empty for 0.55 to 1.3 s**: iOS calls the scene active that late.
- The keyboard is up again after a return and takes letters.
- The app draws three to ten frames after a return and then rests.

### 3. The background

- `sceneDidEnterBackground` took 16 to 33 ms on the SE and 19 to 44 ms on the 16 Pro, the masked frame and the clears included.
- GPU work was not refused, neither in `sceneWillEnterForeground` nor at a cold start: no `render_error=`, and no second renderer.
- None of `background_purge=late`, `background_frame=not_completed`, `background_wipe=panicked` and `return_check=late` was logged.

### 4. The cover turned off

`coversWhenInactive` false, a password in clear, then Home. On the 16 Pro **the kept picture held the password in 9 of 9 trips.** The frame with the password masked was completed by the GPU in each, and was not on the screen when iOS took its picture. The 16 Pro's log shows why no signal can help: the time on the screen (`presentedTime`) reads 0 for the frames drawn under the cover or on the way out.

**Changed since.** Such an app is covered in the background when a secret is on the page. The iPhone 16 Pro (iOS 18.3) ran it the same day:

| | Live card | Picture iOS keeps |
| --- | --- | --- |
| Cover off, Fields, the password in clear, 21 trips | the page, the password readable, as documented | **page colour in all 21**: 0.0000 of the card's pixels differ, the text reader finds no word |
| Cover off, no secret on the page | the page | the page with its texts |
| Cover on | page colour | page colour |

That build is from before two fixes of the fourth security review: a frame lost to a panic in the app's code, and a secret that left the page just before the app did. A build with both ran in the evening: section 5.

In the Simulator (iPhone 17, iOS 26.5), before that:

| Cover off | Trips | Live card | Picture iOS keeps |
| --- | --- | --- | --- |
| Fields, the password in clear | 21 | the page, the password readable (looked at once) | page colour in all 21 |
| Text, no secret on the page | 1 | the page | the page without its texts |

In the last row the picture is not the page as it was: a present of the purge, drawn after the glyphs were cleared, had reached the screen first. In the first runs both iPhones kept the page with its texts; in later runs the 16 Pro kept an empty page (section 5). It depends on the moment iOS takes the picture.

### 5. The cover as committed, in the evening

The build of tree `9f92a9ef`, which is the commit `e51f857a8` but for one line of its message, with the two fixes named above. All 18 test cases ran to their end on each phone.

| | iPhone 16 Pro (18.3) | iPhone SE (26.3) |
| --- | --- | --- |
| Cover on: every card, live and kept (a password in clear, photos, text, the share sheet, light or dark changed while away, four returns cut short, a rotation) | page colour, 0.0000 of the pixels differ | the same |
| Cover on, the keyboard up, live card | page colour with the keyboard on it | the same |
| Cover off, a password in clear, 21 trips, picture kept | page colour in all 21 | page colour in all 21 |
| Cover off, no secret on the page, picture kept | **an empty page** (0.0000; the app's log says `cover=0`) | not read: the reader stopped at an empty picture |
| The control without the cover | the page and the password | the page and the password |

- With the keyboard up 0.374 and 0.377 of the live card's pixels differ. It is the known limit of section 1.
- In all pictures of returns the reader finds the password's word in the control's only.
- **With the cover off, the picture iOS keeps is not certain:** the page, or an empty page when iOS takes it while the renderer lets go. The user loses nothing by it.
- The moments the two fixes are for, a frame lost to a panic and a secret that leaves the page less than 1 s before the app does, were not provoked.

## What is not known

- With the cover off, the two moments that section 5 names last, and on the SE the picture kept of a page with no secret.
- A system alert, a Face ID prompt, AutoFill and a paste prompt over the app; the file picker's sheet.
- VoiceOver over a trip; a value that arrives in the background; an iPhone app on a Mac.
- A swipe to the switcher faster than the test's.

**Seen beside it, not part of this:** on both phones the Text page's Chinese line ends after "中文文本：", in the control too.

## To run it again

On a Mac, from the repository's root: build the gallery (`ipa --release`, or `sim --release`) with `LabSceneDelegate.swift` in place of the gallery's `SceneDelegate.swift`, once from this tree and once from a tree without the cover, then

```sh
scripts/lab-cover.sh [--simulator] [--only CoverLab/<test>]... <gallery .app> <control .app>
```

For a phone, on the Mac with `gcloud`: `scripts/lab-iphone.sh --run --timeout 30m --zip <file> --device model=iphone16pro,version=18.3`. For the Simulator: `xcodebuild test-without-building -xctestrun <the unpacked CoverLab.xctestrun> -destination "platform=iOS Simulator,name=iPhone 17"`. Then `xcrun xcresulttool export attachments` and the readers in `apple/Gallery/lab/cover/`.
