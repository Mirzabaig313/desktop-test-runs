# framebind-plugin-notifications-apple

The notifications plugin's platform half for Apple systems (iPhone, Mac Catalyst and macOS), in Rust
over the app's notification center (UserNotifications). It answers the Rust half
`framebind-plugin-notifications` on its channel, `framebind.notifications`.

In a program with no bundle identifier, such as a command line tool, and on every other system, the
half answers every call as with no half: the app reads `NotificationError::Unavailable`.

## Registering the half in an Apple app

The app's crate depends on `framebind-plugin-notifications` (the Rust half, which asks) and on this
crate, and its `app!` line registers one `NotificationsHalf`:

```rust,ignore
framebind_apple::app!(|| {
    use framebind_apple::AppConfig;
    use framebind_plugin_notifications_apple::NotificationsHalf;
    AppConfig::new(root).platform_half(NotificationsHalf::new())
});
```

The app links UserNotifications itself: a static library's own link line does not reach the `swiftc`
link of an Apple app. The crate's manifest names it:

```toml
[package.metadata.framebind.apple]
frameworks = ["UserNotifications"]
```

No entitlement and no key in the `Info.plist` is needed.

## What an app is told

| Call | Answer |
| --- | --- |
| `show` | `Ok` once notification services took it. `NotificationsOff` when the user turned them off, or was not asked |
| `schedule` | the same. The system shows it at its time, also when the app is closed |
| `remove`, `clear` | `Ok` once the system lists none of it, on screen or scheduled. An error when it lists one still or does not answer within two seconds; the half then asks again by itself, for as long as the app runs |
| `access`, `request_access` | `Denied` before the user was asked, then `Granted` or `Blocked`. The system asks once, for alerts and sounds together. A provisional permission is `Granted` |
| `open_settings` | an iPhone opens the page for the app's notifications. The Mac and Mac Catalyst have no such page |
| `abilities` | it schedules, reports when notifications are off, and asks. It tells the place of a tap unless the app has a delegate of its own. It does not hide one on a locked screen |

A channel's importance: `Silent` goes to the list with neither banner nor sound; `Normal` and
`Urgent` raise a banner with the system's sound, which plays only while the app is not in front. The
level above needs an entitlement, so `Urgent` is not above `Normal`. The channel's id groups its
notifications; its name is not used.

## The lock screen

Apple has no way to keep one notification off the lock screen: the user's "Show Previews" setting
decides what a locked screen shows of all of them. **A notification left at `LockScreen::Hidden`,
the default, is posted with its title and never with its text**, on the unlocked screen either. A
title that must not show on a locked screen does not go in a notification.

| Mode | Posted |
| --- | --- |
| `Hidden` | the title |
| `ShownUnlessUserHidesContent` | the title and the text; `public_title` is not used |
| `Shown` | the title and the text |

## At lock, at sign-out and at the start: `clear`

`clear` removes the plugin's 24 notifications, on screen and scheduled, from this run and from
earlier ones. It touches nothing of the app's own or of another plugin's.

- **The removal is made a second time a second later** where one can still be on its way: after a
  post of this run, and at the first `clear` of a run. The system takes a post before it lists it. A
  scheduled one whose time comes leaves the list of the scheduled ones, and is in no list until it
  is on screen. While the app is in front neither gets there: the half refuses it.
- **On an iPhone the half keeps the app awake for it.** An app that locks as it leaves the screen
  is suspended within the second, before a removal is over. So `framebind-notice-center` holds a
  background task (`beginBackgroundTask`) from each post and each removal until the second removal
  is made. An app calls `clear` as it goes to the background and holds no task for it. The system
  gives about 30 seconds, of which the half uses 20: it lets go with 10 left, since the system kills
  an app that lets go too late. What is owed then is made without a task, or when the app runs again:
  a text that a `clear` could not take away in 20 seconds can stay until then. For 10 seconds after
  the system took the time back no new task begins, since the system would kill the app with it.
  **An app with background tasks of its own,** for an upload say, shares the 30 seconds with these:
  they are the app's, not a task's. Clear before a long task has used them up. An app extension gets
  no such time. The half begins the task when its call begins, on a thread of the host's: a very busy
  phone can suspend the app before that, and then the `clear` runs when the app comes back (seen once
  in 7 runs on an overloaded simulator).
- **A show right behind a `clear` or a `remove` of its id can wait up to a second,** as a schedule
  does: a removed one that is still on its way would come on top of it. Any other show waits for
  nothing.
- **The newer text wins** when an id is shown as the time of its scheduled one comes. The show takes
  the scheduled one away first. Where that came too late, the show waits until the old one is on
  screen, or was refused, and at most a second from its time. Then it posts, which takes the old
  one's place. When the old one had not come by then, the show looks, and posts once more, with no
  second banner, if the old one came on top. All of it takes at most 2.5 seconds, or fails and posts
  nothing after that. That is for a show from 100 ms before the due time to a second after it.
- **An app that clears and quits** waits for nothing itself: the close makes what is owed, and waits
  for it at most 250 ms. A close with nothing owed removes nothing, since a notification is meant to
  outlive its app.
- **An app that starts locked calls `clear` at its start.** A new run removes nothing by itself.
  What a crash, a kill or a silent system left goes then.

### What can stay

- One that the system takes longer than a second to bring on screen, while the app is not in front,
  until the next `clear`.
- The old text of a scheduled one on top of a newer show, until the next show or `clear`, in two
  cases: the system takes longer than a second from the due time to bring it on screen, or an
  earlier run scheduled it and it is in neither list at the moment of the show.
- The old text, after a show at its due time that was answered as failed: the wait for the old one
  and the post took longer than 2.5 seconds together. The new text is not handed over after that.
- What an app's own delegate lets through after the second removal, likewise.
- A post that lands after the app is gone, and what a killed app did not get to remove. On an iPhone
  that is also so for an app that ends itself right behind a `clear`, which no app should: a
  simulator kept a scheduled one then, since its center answers slower than the close waits. A Mac
  removed it each time.
- What a `clear` did not get to on a device so busy that the app gets no turn for 15 seconds. The
  system then kills the app, as it does any app that holds a background task there, and the next run
  clears.
- What another device shows. Whether a removal reaches a watch or a mirrored Mac is not known, nor is
  a history of the system's own.
- Two running copies of one Mac app share the names: a `clear` in one removes the other's.

## Taps

`on_tap` gets the id and the place of the notification that the user tapped: two numbers, checked
for their range. A tap is a wish to go somewhere and no proof of who the user is, so an app that is
locked stays locked. One tap waits until the app listens, the newest.

The notification center has one delegate for the app, which hears of the taps and decides what shows
while the app is in front. The half has
[`framebind-notice-center`](../../../crates/framebind-notice-center) set its own as it is made,
where the app has none, and every plugin of Framebind's shares it.

- **A tap that starts the app** is told when the half is made on the main thread before the launch
  ends. A Mac app of the framework makes it there. An iPhone app makes it later, with its scene, so
  there such a tap opens the app and may tell it nothing.
- **A delegate of the app's own** stays in place, and one that it sets later takes the other's. It
  then decides about the plugin's notifications too, whose identifiers start with
  `dev.framebind.notifications.`, no tap reaches `on_tap`, and `abilities` says so.

### 64 scheduled ones

The system keeps 64 scheduled notifications for an app, those of the app's own code among them. One
more takes the place of the oldest, and nobody is told (seen in the iOS 26.5 simulator). The plugin
has 24, so an app gets there only with 41 of its own.

## What leaves the app

**Who can read it, or hear it.** Everyone who sees the screen, a locked one as far as "Show Previews"
lets out. On an iPhone also a paired Apple Watch, a Mac with iPhone Mirroring, and Siri, who reads a
notification aloud into headphones or a car where the user turned "Announce Notifications" on. The
app cannot turn any of these off for one notification. At `Hidden` all of them have the title alone.

The title, and the text where the table above has it, go to notification services, with the
channel's id and three numbers in `userInfo`: the notification's place, the run of the app that
posted it (the time it started and its process id) and the number of the post in that run. A
scheduled one has a fourth, the time at which it is due. The
system keeps a scheduled one, with its texts, until its time. The strings that Foundation holds
cannot be wiped; this crate copies no text of its own. Nothing is logged, an error holds no message
of the system's, and `Debug` shows counts.

## When it runs

Every call to the system runs on a thread that the plugin's engine starts for it, never on the UI
thread. The delegate is read and set on the main thread. At rest there is no thread of the half's
and no timer: a scheduled notification waits in the system.

The crate forbids `unsafe`; the calls are in `framebind-notice-center`.

## Tests

`cargo test -p framebind-plugin-notifications-apple` runs the half with a fake notification center
on every host, and `cargo test -p framebind-notice-center` the calls, on a Mac with
UserNotifications' own objects. Neither posts anything. `FRAMEBIND_NOTICE_ORDERS=2000` makes more of
the random orders.

One program posts real notifications and reads the system's own lists after each step, on a Mac or
in an iPhone simulator, with a quiet permission that asks nobody. Nobody has to look:

```sh
plugins/notifications/apple/tests/system/run.sh mac                # on this Mac, and takes them away
plugins/notifications/apple/tests/system/run.sh simulator          # in a simulator of its own
plugins/notifications/apple/tests/system/run.sh simulator "--due"  # one case; `list` names them
plugins/notifications/apple/tests/system/run.sh activity           # with Live Updates' extension
```

It covers shows, removes, clears, schedules and a clear at the due time, a show at the due time, an
app that ends and the next run's clear, a clear and a quit, both plugins in one app and an app with
a delegate of its own, each in front and behind another app where that differs. It cannot see
banners, a locked screen, a sound or a click, nor turn the app off in the settings. Another program
is for a person who follows what it prints:

```sh
plugins/notifications/apple/tests/notices/run.sh --calls    # shows, a remove and clears
plugins/notifications/apple/tests/notices/run.sh --behind   # with another app in front
plugins/notifications/apple/tests/notices/run.sh --taps     # taps while the app runs
plugins/notifications/apple/tests/notices/run.sh --tap      # one for a tap that starts the app
plugins/notifications/apple/tests/notices/run.sh --tapped   # whether that tap was told
plugins/notifications/apple/tests/notices/run.sh --schedule # scheduled ones, and clears
plugins/notifications/apple/tests/notices/run.sh --leave    # ends as a kill does, some left
plugins/notifications/apple/tests/notices/run.sh --clean    # the run after it, which clears
plugins/notifications/apple/tests/notices/run.sh --lock     # to look at the lock screen
plugins/notifications/apple/tests/notices/run.sh --delegate # an app with a delegate of its own
plugins/notifications/apple/tests/notices/run.sh --both     # with the Live Updates plugin
plugins/notifications/apple/tests/notices/run.sh --after    # a show right after a clear
plugins/notifications/apple/tests/notices/run.sh --off      # turned off in the settings, and on
plugins/notifications/apple/tests/notices/run.sh --quit     # a post, a clear and at once a quit
```

A person followed `--calls`, `--after`, `--schedule` and `--quit` on a Mac with macOS 27.3 on
2026-12-27 and saw every point, but one of `--after`: a show at the due time of its id's scheduled
one, which was changed since and is what `--due` checks. Nobody has looked at the others: the lock
screen, the sounds, the taps and the settings are not seen by anyone yet.

The package leaves out `tests/`, whose files read the rest of the Framebind repository. They run
there.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or the
MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
