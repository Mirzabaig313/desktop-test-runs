# Notifications and Live Updates on a real Android: Firebase Test Lab, 2026-12-27

The Kotlin halves of the notifications and the Live Updates plugin ran on Android for the first time, through the test app in `plugins/notifications/android/src/androidTest` (`NoticeLabInstrumentation`, no step named), on Test Lab's virtual phones. The working tree of that day, not committed; a debug build. The app's own small host stood in for `PluginBridge`, so the bridge and the Rust halves are not covered. No real phone.

| Row, second run | API 30 | API 34 | API 36 | API 37 |
| --- | --- | --- | --- | --- |
| `show` | ok | ok | ok | ok |
| `look` | ok | ok | ok | ok |
| `taps` | ok | ok | ok | ok |
| `clears` | ok | ok | ok | ok |
| `late` | ok | ok | ok | ok |
| `race` | ok | ok | ok | ok |
| `snooze` | ok | ok | ok | ok |
| `schedule` | ok | ok | ok | ok |
| `killed` | ok | ok | ok | ok |
| `idle` | ok | ok | ok | ok |
| `texts` | ok | ok | ok | ok |
| `live` | ok | ok | ok | ok |
| Schedules of 6, 6 and 12 s, late by (ms) | 22, 5025, 4021 | 24, 29, 9006 | 15, 22, 9012 | 5, 4, 9013 |
| Last texts of four live updates changing each second | 4 of 4 | 4 of 4 | 4 of 4 | 4 of 4 |
| The same in the first run, without the gate | 4 of 4 | 4 of 4 | 2 of 4 | 2 of 4 |

What each row does and when it fails: the head of `ShowLab.kt`, `ScheduleLab.kt` and `TapLab.kt`.

## What the two runs changed

- **Lost updates.** In the first run Android dropped updates of four busy live updates, and the app was told that they show. All posts of the process go through `PostGate` since, at most 4 a second by Android's own estimate. In the second run no post was dropped.
- **`taps` failed on all four in the first run, by the test's fault:** Test Lab's shell is root (`from uid 0` in the log), and root may start an activity that is not exported. The row starts it as uid 2000 now, and Android refuses it.

## The client's limit is on in API 37

The log of API 37 has 56 lines "Shedding cancel (dupe)" and none for a post; API 30 to 36 have none. They are the second cancel that the posting manager gets for its memory only. The removal itself goes through a manager of its own, and nothing was left on screen in any row.

## The text

A random marker in the text was found in `dumpsys notification --noredact` while a notification was there, and in no other place looked at (alarm, activity intents, broadcasts, `logcat`); after a `clear` in none.

## Not shown here

The locked screen behind a PIN, a tap in the shade by a person, an update of the app, a force stop and a restart (`scripts/lab-notifications.sh` has the last three for an emulator), and any phone maker's own system.
