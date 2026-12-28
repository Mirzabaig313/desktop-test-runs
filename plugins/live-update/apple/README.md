# framebind-plugin-live-update-apple

The Live Updates plugin's platform half for Apple systems (iPhone, Mac Catalyst and macOS), in Rust: a
Live Activity on an iPhone that has them on, and a notification everywhere else. It is the twin of
the Android half, the Kotlin class `dev.framebind.plugin.liveupdate.LiveUpdatePlugin`, and answers
the Rust half `framebind-plugin-live-update` on the same channel and wire.

## Registering the half in an Apple app

The app's crate depends on `framebind-plugin-live-update` (the Rust half, which asks) and on this
crate, and its `app!` line registers one `LiveUpdateHalf`:

```rust,ignore
framebind_apple::app!(|| {
    use framebind_apple::AppConfig;
    use framebind_plugin_live_update_apple::LiveUpdateHalf;
    AppConfig::new(root).platform_half(LiveUpdateHalf::new())
});
```

The app links UserNotifications itself: a static library's own link line does not reach the `swiftc`
link of an Apple app. The crate's manifest names it:

```toml
[package.metadata.framebind.apple]
frameworks = ["UserNotifications"]
```

ActivityKit has a Swift interface only, so an iPhone app has two more parts, both in this folder:

- **The Swift functions** (`swift/*.swift`), compiled into the app's own Swift module.
  [`include/framebind_live_activity.h`](include/framebind_live_activity.h) declares them. An iPhone app
  without them does not link. Mac Catalyst and the Mac do not use them. They need Swift 6.3 or later
  (`@c @implementation`): an older compiler reports a syntax error in them.
- **A widget extension** (`extension/`, with `swift/LiveAttributes.swift`), which draws the activity.
  Its entry point is `_NSExtensionMain`. With the linker's default the extension starts, exits and
  draws nothing, while every call of the app succeeds.

The app's `Info.plist` sets `NSSupportsLiveActivities`, and the app links ActivityKit weakly, since iOS
16.0 has none. [`swift/build-live-activity.sh`](swift/build-live-activity.sh) holds all of this as shell
functions, with a check of the entry point and of the weak link. It signs the extension ad hoc: an app
for a real phone signs it again, with its own identity and a provisioning profile for the extension's
bundle identifier, before it signs the app.

## What shows, and where

| | A Live Activity (iPhone, iOS 16.2 or later, Live Activities on, in an app built for them) | A notification (every other case) |
| --- | --- | --- |
| Title, text | yes | yes |
| Chip text, progress | yes | no |
| Countdown | yes, at `LockScreen::Shown` only | no |
| Needs the permission to post notifications | no | yes |

**An app that is not built for Live Activities gets the notification:** one whose `Info.plist` lacks
`NSSupportsLiveActivities`, or that has no WidgetKit extension with the key `FramebindLiveUpdates` (true) in its own
`Info.plist`. The plugin's extension has it. An app that draws the plugin's activity in a widget
extension of its own adds it there; without it, a live update is a notification. The Swift functions look at the app's
own bundle, once, since ActivityKit takes an activity that no extension draws, and says that it is
on screen. `access` answers `Unsupported` then. When ActivityKit itself refuses a start for good (no
entitlement, a device without Live Activities, or the user just turned them off), that show is a
notification too. It needs the permission to post: without that the show is answered
`NotificationsOff`.

A live update keeps the form its first show had. The first show of a notification raises a banner; a
later one replaces it in Notification Center with neither banner nor sound.

## The lock screen

Apple has no way to keep one notification or Live Activity off the lock screen. **A live update left
at `LockScreen::Hidden`, the default, shows there:** its title, in a Live Activity also its progress,
and never its text, its chip text or its countdown, on the unlocked screen either. A title that must
not show on a locked screen does not go in a live update.

At `ShownUnlessUserHidesContent` the Lock Screen's view of a Live Activity shows `public_title`, or the
app's name, alone, and the smallest view of the Dynamic Island, which a phone in StandBy draws on its
Lock Screen, shows the app's icon alone. A notification shows its title and text, and the user's "Show Previews" setting
decides what a locked screen shows of them; `public_title` is not used there.

The other views of a Live Activity show the content. The closed Dynamic Island has the app's icon at
its start and one thing at its end: the chip text, else the countdown, else the progress. The smallest
view has the progress, or the app's icon when there is none.

**Content older than its `stale_after_ms` is not shown.** The half removes a stale live update while
the app runs. When the app does not run, the activity stays until the system ends it, and shows the
app's name or icon alone, from 2 minutes after the last update at the earliest: the system plans no
shorter time (seen on iOS 18.3 and 26.3 with 15 seconds asked for).

## What an app does

- **At lock and at sign-out: `end_all()`.** It succeeds when the system no longer lists the
  notifications and says that each Live Activity is dismissed. For a notification the system has not
  delivered yet the half asks once more, a second after the last end. When it fails, something may still be on screen,
  and the half asks again until nothing is.
- **On an iPhone the half keeps the app awake for it.** An app that locks as it leaves the screen is
  suspended within the second, before a removal is over. So `framebind-notice-center` holds a
  background task from each post and each removal of a notification until the second removal is made,
  and the Swift functions hold one for a Live Activity's end. Neither begins one in the 10 seconds
  after the system took such time back: the system would kill the app with it. Neither keeps one when
  the app has less than 10 seconds left: an app with background tasks of its own shares the 30
  seconds with these. The app calls `end_all()` as it goes to
  the background and does nothing more. The system gives about 30 seconds. What is owed after that,
  and a live update that goes stale while the app is suspended, waits until the app runs again.
- **Before it quits: `end_all()`, and wait for its answer.** A live update stays on screen when the app
  is killed, its texts for at least 2 minutes, and it can stay after a normal quit too: the process can end before the removal is out.
- **When it starts: `end_all()`.** It removes what an earlier run left. The first live update call of a
  run does the same; an app that makes none leaves it there.
  On a Mac this needs both builds signed by one developer. macOS does not list a notification of an
  ad hoc signed build to a build with another signature, so a developer's own rebuild can leave one
  that no call removes (seen on macOS 26.6).
- **The notification center's delegate.** The system shows a notification while the app is in front only
  when the center's one delegate says so. When the app has set none, the half sets the one of
  [`framebind-notice-center`](../../../crates/framebind-notice-center) before the first show of each live
  update. It shows the notifications of Framebind's plugins, no others; a tap on a live update opens the
  app and tells it nothing. An app that posts notifications of its own, or wants their taps, sets its own
  delegate when it launches; one that it sets later replaces the plugins'. It then decides about the half's
  notifications too, whose identifiers start with `dev.framebind.live_update.`. A delegate that lets
  one through after the half's second removal, a second after the last end, leaves it there until the
  next end.

## What it cannot do

- When notification services do not answer within two seconds, or ActivityKit within ten, a call is
  answered as failed. A show that is posted after that is removed when the system says so. A removal
  that fails is made again, for as long as the app runs and is not suspended.
- A Live Activity starts only while the app is in front, and the system limits how many there are. Past
  that the show fails, and no notification takes its place.
- Two running instances of one Mac app share the names of their notifications: the first live update call
  of the second removes those of the first, and an `end_all()` of either removes both's.
- ActivityKit does not say when it cannot read its list of activities: the list is empty then, as when
  there is none. The half remembers each activity that it started or that was listed once, and reads an
  empty list again for a second at the first end of a run. A Live Activity that a killed run left and
  that ActivityKit never lists stays on screen, and `end_all()` succeeds.
- A success of a show of a Live Activity does not prove that anything is drawn: ActivityKit takes the
  content also when the app's widget extension cannot start.
- A program with no bundle identifier, such as a command line tool, has no notification center: its
  calls are answered with `PluginError::Missing`. Off Apple systems the crate builds, and its half
  answers every call the same way.

## What leaves the app

What the table above shows goes to the system: to notification services, or to ActivityKit and the app's
own widget extension. A live update left at `Hidden` sends its title, and its progress to a Live
Activity. The system may keep a history after the end. It also shows a Live Activity on other devices,
one left at `Hidden` included: a paired Apple Watch and CarPlay show the two compact views, with the chip
text where there is one, and a paired Mac's menu bar shows the compact, minimal and expanded views. The strings Foundation and Swift hold cannot be
wiped; this crate copies no text of its own. Nothing is logged.

## Tests

`cargo test -p framebind-plugin-live-update-apple` runs the half with a fake system on every host, and
`cargo test -p framebind-notice-center` the notification calls, on a Mac with UserNotifications' own
objects. Neither posts anything. `plugins/notifications/apple/tests/system/run.sh` posts real ones on a
Mac or in a simulator and reads the system's own lists, with nobody to look. One program posts them
for a person who follows what it prints:

```sh
plugins/live-update/apple/tests/notices/run.sh             # the calls, one after the other
plugins/live-update/apple/tests/notices/run.sh --lock      # a minute to look at the lock screen
plugins/live-update/apple/tests/notices/run.sh --quit      # a normal quit with one on screen
plugins/live-update/apple/tests/notices/run.sh --sweep     # the next run's first call removes it
plugins/live-update/apple/tests/notices/run.sh --leave     # ends as before an update, one on screen
plugins/live-update/apple/tests/notices/run.sh --clean     # the run after the update
plugins/live-update/apple/tests/notices/run.sh --behind    # with another app in front
plugins/live-update/apple/tests/notices/run.sh --delegate  # an app with a delegate of its own
plugins/live-update/apple/tests/notices/run.sh --alerts    # alerts that stay until closed
```

A second word, `--ask`, has it ask after each step what the person saw.

The Swift side has tests of its own, which run on the Mac with a system and a clock of the test's own,
and a build check, which makes a stand-in iPhone app with the extension in it and starts neither. Both
need Xcode; `DEVELOPER_DIR` chooses which:

```sh
swift test --package-path plugins/live-update/apple --scratch-path target/apple/live-update/tests
plugins/live-update/apple/swift/build-live-activity-test.sh
```

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
