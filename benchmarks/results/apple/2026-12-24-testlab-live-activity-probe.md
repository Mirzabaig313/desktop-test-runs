# A Live Activity on Firebase Test Lab iPhones: the probe, 2026-12-24

The probe asks whether a Live Activity can be tested on a Test Lab iPhone with bundles built by `swiftc`, no Xcode project and no Apple developer account (design, section 7.9). It can: on an iPhone 16 Pro a UI test found the activity in the Dynamic Island and in Notification Center, updated it there and ended it. `scripts/lab-live-activity.sh` builds and runs the probe ([how](../../README.md#a-live-activity-on-a-firebase-test-lab-iphone)); it holds no framework code.

Built with Xcode 27.0 beta (27A5218g); Test Lab ran it with Xcode 26.2. Phones: iPhone 16 Pro on iOS 18.3.2 and iPhone SE (third generation) on iOS 26.3.1. Every signature the script makes is ad hoc.

## The nine answers

| Question | Answer | Evidence |
| --- | --- | --- |
| 1. Does Test Lab take a hand-built runner and `.xctestrun`? | **Yes**, once the runner had the shape of an unsigned Xcode build: arm64 only, and no XCTest framework packed | Runs 6 to 8: "1 test cases passed". Runs 1 to 5 packed Xcode 27's test frameworks and kept the arm64e part, and ended as "Infrastructure error occurred." on each of their three attempts |
| 2. Does an ad-hoc signature pass, and what does the re-signed app carry? | **Yes.** The app and the extension keep their bundle ids and are both signed by one team of Test Lab's, each with `application-identifier` (team and bundle id), `get-task-allow` and an empty `keychain-access-groups`, and a profile of its own for `<team>.*` | The app reads its own and the extension's signature and profile (runs 7 and 8). Test Lab also leaves a file `LiveActivityProbeWidget.ipa` beside the extension in `PlugIns/` |
| 3. Does a bundle built with Xcode 27.0 beta run under Xcode 26.2? | **Yes**, the app, the extension and the test bundle, when the runner uses the test frameworks already on the phone | Runs 6 to 8 |
| 4. Are activities on in a fresh install, and does `request` succeed? | **Yes** on both phones: `areActivitiesEnabled` is true, `request` returns, the state is `active` | Runs 6 to 8. `request` also succeeds with no extension in the app (run 6) and with one that cannot start (run 8): its success does not prove that anything is drawn |
| 5. Which entry point starts the extension? | **`_NSExtensionMain`.** With the linker's default the process runs `main` and exits at once | Run 7 (`_NSExtensionMain`, iOS 18.3): two starts, both logged by the system as launched, and the views drawn. Run 8 (default, iOS 26.3): 11 starts, 11 exits with status 0, 11 failed queries for its views, nothing drawn. The two runs also differ in phone and iOS version |
| 6. Does the home screen's element tree hold the activity's texts? | **iPhone 16 Pro: yes.** The compact view as a button "Build, chip 1" and a text "chip 1", the expanded view (long press, and by itself on an update with an alert) as "Island step 1" and "Island step 2". **iPhone SE: not answered** | Run 7. The SE's one run with an extension was the one whose extension did not start |
| 7. Does Notification Center show the Lock Screen view? | **iPhone 16 Pro: yes**, in the tree ("Lock step 1") and on the screenshot. **iPhone SE:** Notification Center opens with the same drag; the view is not answered, as in 6 | Run 7. Below the view the system asks "Allow Live Activities from LiveActivityProbe?" with "Don't Allow" and "Allow"; the test left it unanswered, and updates and the end worked all the same |
| 8. Do an update and an `.immediate` end show within 5 s? | **Yes**, on the iPhone 16 Pro: 0.17 s for an update on the home screen, 0.26 s for one in Notification Center, 0.21 s for the end | Run 7: from the app's clock before its call to the first look at the tree that showed the change, both on the phone. The app was in the background, in a background task |
| 9. How long do runs take? | A passing run took 4 minutes from start to result when no attempt failed, of which the test is 73 s (iPhone 16 Pro) and 90 s (iPhone SE) | Runs 7 and 8 |

## The runs

Eight device runs, `--timeout 5m`, one phone each, all on 2026-12-24. "Total" is from the first to the last status line of `gcloud`, the wait for a phone included.

| Run | Phone | What changed against the run before | Outcome | Total |
| --- | --- | --- | --- | --- |
| 1 | iPhone 16 Pro, 18.3 | First form: `.xctestrun` version 2, Xcode 27's test frameworks in the runner, signatures with no entitlements | Infrastructure error, 3 attempts | 15 min 29 s |
| 2 | iPhone SE, 26.3 | The phone | The same | 8 min 34 s |
| 3 | iPhone SE, 26.3 | `.xctestrun` version 1, as Xcode 27 writes it for a scheme with no test plan | The same | 9 min 12 s |
| 4 | iPhone SE, 26.3 | `get-task-allow` in the ad-hoc signatures, from the entitlements file of Xcode's runner template | The same | 8 min 13 s |
| 5 | iPhone SE, 26.3 | No widget extension | The same | 8 min 28 s |
| 6 | iPhone SE, 26.3 | The runner as an unsigned Xcode build leaves it: arm64 only, no `Frameworks/` | **Passed** on the second attempt (the first: infrastructure error); test 95.7 s | 8 min 45 s |
| 7 | iPhone 16 Pro, 18.3 | The phone; the extension back, with `_NSExtensionMain` | **Passed**, first attempt; test 73.4 s | 3 min 42 s |
| 8 | iPhone SE, 26.3 | The phone; the extension with the linker's default entry point | **Passed**, first attempt (the test records and does not judge); test 90.1 s | 3 min 55 s |

A run that ends as an infrastructure error returns no log at all, only the uploaded zip. What Xcode does was read from a throwaway project of the same sources built on a Mac without signing.

## What is not known

- Which of run 6's two changes to the runner made it pass: the missing frameworks or the missing arm64e part.
- Whether `.xctestrun` version 2, or signatures without `get-task-allow`, pass with the runner of run 6.
- The activity's banner and Lock Screen view on the iPhone SE, and `_NSExtensionMain` on iOS 26: no run had both.
- How the activity looks on a locked phone: a UI test cannot lock it.
