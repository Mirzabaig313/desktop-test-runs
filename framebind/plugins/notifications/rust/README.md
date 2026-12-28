# framebind-plugin-notifications

**Android, the iPhone, the Mac, Linux and Windows have a platform half. Each post on Windows of an app
with no app id, or with one over 128 characters, answers `NotificationError::Unavailable`.**

The API of local notifications for Framebind apps: post, replace, remove and schedule them, and learn
which one the user tapped.

```rust
use framebind_plugin_notifications::{Notification, NotificationId, Place, clear, on_tap, show};

const SYNC_DONE: NotificationId = NotificationId::new(0); // 0 to 23
const INBOX: Place = Place::new(1); // a number the app gives a meaning

// In the root view's build:
on_tap(|tap| { /* tap.id and tap.place */ });

show(SYNC_DONE, Notification::fixed("Sync finished").place(INBOX), |result| { /* .. */ });

// At lock and at sign-out:
clear(|_| {});
```

This crate is the Rust half of the plugin. A platform half answers on its channel,
`framebind.notifications`. Android's is the Kotlin class
`dev.framebind.plugin.notifications.NotificationsPlugin`, published as
`dev.framebind:plugin-notifications`. The one for the iPhone and the Mac is the crate
`framebind-plugin-notifications-apple`, the one for Linux and Windows
`framebind-plugin-notifications-desktop`. **An app registers each half itself:** see "Registering the
plugin" below. With none registered every call answers `NotificationError::Unavailable`. The module
`platform` is for a half written in Rust: it holds what every one of them needs, and an app does not
use it.

## Text leaves the app

A notification can be read on a locked screen, by apps with notification access, in the system's
notification history, on a watch and on another computer that shows this one's notifications.

- **`Notification::fixed`** is for the app's own words. A `String` and a borrow of one do not
  compile. A text kept in a `static` (`OnceLock`, `LazyLock`) or leaked does, here, in `.text()`, as
  a public title and as a channel's name: never pass one of the user's.
- **`Notification::with_user_text`** is the way for the user's text. Search for the name to find
  every place where an app sends it on purpose. Never put a secret in it. On the iPhone, the Mac,
  Linux and Windows a locked screen can show its title, at the default too.
- **A `Place` is a number.** Use one for a screen, never one for a record.
- **The lock screen is `Hidden` by default.** Only Android can keep one notification off a locked
  screen. The iPhone, the Mac, Linux and Windows get the title and nothing more.
- **`clear`** takes away everything this plugin posted or scheduled, from earlier runs too. It does
  not reach what the system copied to its history or to a watch. What is posted after it goes out
  after it. One that a full queue refused is sent again until it is taken.
- **An app that starts locked calls `clear` at its start too.** A new run removes nothing by itself,
  and an earlier one can have left something: a crash, a kill, or a removal that the system did not
  carry out before the app ended. An app that quits while it is unlocked is asked nothing, and its
  notifications stay.

The channel is sensitive, a waiting text is wiped when it is sent, replaced or dropped, and nothing
is logged. `Debug` shows lengths and numbers.

## What a system cannot do

`abilities` answers what the system the app runs on can do: hide a notification on a locked screen,
schedule one while the app is closed, tell which one was tapped, say that the user turned them off,
and ask for the permission. A system that schedules nothing answers
`NotificationError::NotOnThisSystem`.

A tap is a wish to go somewhere, never a proof: on Linux and Windows any program of the same user
can make one. It opens no lock.

## Limits

24 ids for shown and scheduled notifications together, titles of 96 bytes, texts of 192, 8 channels,
one show every 1.25 seconds with at most 8 waiting, and schedules of at most 30 days.

## Registering the plugin in an Android app

1. The app's Rust crate that holds its views depends on `framebind-plugin-notifications`.
2. The app module depends on the Kotlin half: the published artifact with
   `implementation("dev.framebind:plugin-notifications:<version>")`, or the Gradle module
   `:plugin-notifications` in the same build with
   `implementation(project(":plugin-notifications"))` and `include` and `projectDir` in its settings.
3. `framebind-app.properties` names the plugin and the permission:

   ```properties
   plugin.framebind-plugin-notifications.module = dev.framebind:plugin-notifications
   plugin.framebind-plugin-notifications.class = dev.framebind.plugin.notifications.NotificationsPlugin
   permission.android.permission.POST_NOTIFICATIONS = true
   ```

   For the published artifact, `.module` names its `group:name` with no version; the version
   stays in the app module's own dependency line. For a module in the same Gradle build,
   `.module` names its Gradle path, `:plugin-notifications`.

   The module's manifest declares `POST_NOTIFICATIONS`, so the build refuses an app without the
   permission key.
4. The activity's `plugins` list holds `NotificationsPlugin()`.
5. **The app asks the user.** From Android 13 on nothing shows until the user allowed it, and the
   plugin does not ask by itself: a `show` answers `NotificationsOff`. The app calls
   `request_access` from a tap of the user's, on a screen that says what the notifications are for.
6. The small icon is a ring around a dot until the app names its own, a drawable of which Android
   uses the shape alone. This goes inside `<application>` of the app's `AndroidManifest.xml`:

   ```xml
   <meta-data
       android:name="dev.framebind.plugin.notifications.icon"
       android:resource="@drawable/ic_notification" />
   ```

The Gradle plugin then checks that the plugin entry matches this crate, and its generated unit
test compares the channel, the message limit and the sensitive flag of `NotificationsPlugin` with
this crate's `[package.metadata.framebind]`.

## Registering the plugin in an app for the iPhone and the Mac

The app's Apple crate (`crates/<name>-apple` in an app of `framebind create`) depends on
`framebind-plugin-notifications-apple`, and its `app!` line registers the half:

```rust,ignore
framebind_apple::app!(|| {
    framebind_apple::AppConfig::new(my_app::app)
        .platform_half(framebind_plugin_notifications_apple::NotificationsHalf::new())
});
```

Nothing shows until the user allowed it: the app calls `request_access`, as on Android. What a locked
screen shows, and what stays after a `clear`, is in that crate's README.

## Registering the plugin in an app for Linux and Windows

The app's desktop crate (`crates/<name>-desktop` in an app of `framebind create`) depends on
`framebind-plugin-notifications-desktop`, and its `app!` line registers the half:

```rust,ignore
framebind_desktop::app!(|| {
    framebind_desktop::AppConfig::new(my_app::app)
        .platform_half(framebind_plugin_notifications_desktop::NotificationsHalf::new())
});
```

What else the app installs with its program on Linux, and what holds on Windows, is in that crate's
README.

## Repository-only tests

The package leaves out `tests/public_api.rs`, which reads files from the rest of the Framebind
repository. It runs there.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
