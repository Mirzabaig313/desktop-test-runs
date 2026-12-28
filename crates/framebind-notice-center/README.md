# framebind-notice-center

An Apple app's notification center (`UNUserNotificationCenter`), shared by the platform halves of
Framebind's plugins that post notifications on an iPhone, Mac Catalyst or the Mac. An app does not
use it directly.

A center has one delegate for the whole app, which decides what shows while the app is in front and
hears of taps. This crate owns it, so that several plugins can post in one app.

## What a half does

```rust,ignore
const NAMES: Names = Names::new("dev.framebind.example.", 4);

let notices = Arc::new(Notices::new(NAMES, Arc::new(Owner))?);
let late = Arc::clone(&notices);
// `landed` runs when the system takes the post, even after `show` gave up on it.
let landed = move || remove_if_nobody_wants_it(late);
notices.show(0, true, &Notice::new("Sync finished"), landed)?;
if notices.begin_removal(&[0]).finish()? == Removal::Asked {
    // Once more, `SECOND_REMOVAL_MS` later.
}
notices.close();
```

The crate's docs have a complete example.

- **Names.** A notification is `<prefix><slot>` in every run and version of the app, so a removal
  reaches what an earlier run left. The prefix is `dev.framebind.<plugin>.`, and any other form in a
  constant does not compile. Two plugins must not share a prefix, which nothing here can check.
- **The owner** (`NoticeOwner`) decides how a notification shows while the app is in front, and
  hears of taps. The newest half of a plugin that is not closed answers. The owner must not keep its
  half alive.
- **Earlier runs.** A notification that an earlier run left does not show while the app is in front,
  unless the owner says otherwise (`present_left`).
- **A show** waits at most 2 seconds, or 2.5 if it replaces a scheduled notification that is just
  due. The function passed to it runs when the system takes the post, even later, so that the half
  can still remove it. Of two shows of one slot at once, the second fails.
- **A removal** waits until the system no longer lists the notification. The system removes without
  an answer and delivers a post some time after it took it. A post that was never listed may
  therefore still arrive. The answer is then `Removal::Asked`, and the half removes again a second
  later. Only `Removal::Done` means that it is gone.
- **A schedule** is delivered by the system at its time, even if the app does not run. A slot can
  have one scheduled notification beside the one on screen. A plugin that schedules removes with
  `begin_scheduled_removal` and then `begin_shown_removal`, so that one whose time comes in between
  is found. `begin_removal` removes both, for a plugin that never schedules.
- **A tap** (`Tap`) has the slot, and the number the notice was posted with (`Notice::place`).
- **The sound.** The system asks the user once for the whole app, so `request_authorization`
  includes the sound if any plugin plays one (`plays_sound`).
- **The settings page** (`open_settings`) exists on an iPhone only.
- **At the close** the half calls `Notices::close` first. After that no show posts and no tap is
  reported.
- **Threads.** A call that waits panics on the main thread, which the system needs meanwhile.

## Background time on an iPhone

The crate holds one background task for the whole app: from a post until its answer, from a removal
until the second one, and 1.25 seconds more. App extensions and other systems have none.

- **A task ends with 10 of the 30 seconds left,** which gives an app about 20. The system's own
  warning comes on the main thread, and on a busy device too late.
- **After an expiry no task begins for 10 seconds,** unless the app comes to the front. In the iOS
  26.5 simulator the system granted such a task, never reported its end, and killed the app.
- **The time is shared** with the app's own tasks. A half with a task of its own asks `may_hold_app`
  first, and calls `background_time_ended` when that task expires.

A removal that the suspension cuts off is made when the app runs again.

## The delegate

The crate sets its own delegate only if the app has none: before a first show, and at
`Notices::claim_delegate`. To hear of the tap that starts the app, a half calls that on the main
thread before the launch ends. An app's own delegate stays, and one that it sets later replaces the
crate's. The app's delegate then decides about every notification, and no half hears of a tap.

A notification that no plugin has a name for does not show while the app is in front, as without a
delegate. An owner that panics counts as one that does not answer. At most 4 plugins of one app can
register.

## What leaves the app

The title, the text and the group's name go to the system, with the numbers of the run, the post and
the place, and the due time of a scheduled notification. Foundation's copies of the strings cannot
be wiped. The crate keeps no copy of a text, logs nothing, and returns no message of the system's.

`unsafe` is in the module `system` only, which is built for Apple targets. On other systems there is
no notification center, and the rest builds and is tested there.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
