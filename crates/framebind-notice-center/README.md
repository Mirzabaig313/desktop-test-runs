# framebind-notice-center

An Apple app's notification center (`UNUserNotificationCenter`), for the platform halves of
Framebind's plugins that post notifications on an iPhone, Mac Catalyst or the Mac. An app does not
use it: it registers the halves, which do.

A center has one delegate for the whole app, which decides what shows while the app is in front and
hears of the taps. So one crate owns it, and two plugins that post can be in one app.

## What a half does

```rust,ignore
const NAMES: Names = Names::new("dev.framebind.example.", 4);

let notices = Arc::new(Notices::new(NAMES, Arc::new(Owner))?);
let late = Arc::clone(&notices);
// `landed` runs when the system takes the post, also after `show` gave up on it.
let landed = move || remove_if_nobody_wants_it(late);
notices.show(0, true, &Notice::new("Sync finished"), landed)?;
if notices.begin_removal(&[0]).finish()? == Removal::Asked {
    // Once more, `SECOND_REMOVAL_MS` later.
}
notices.close();
```

The crate's doc has the whole of it as an example that compiles.

- **Names.** A notification is `<prefix><slot>`, the same in every run and version of the app, so a
  removal reaches what an earlier run left. The prefix is the plugin's own, and each half pins its
  own in a test: nothing here can tell two plugins with one prefix apart. A prefix has one form,
  `dev.framebind.<plugin>.`, and a constant of any other does not compile, so no name of one prefix
  is one of another.
- **The owner** (`NoticeOwner`) answers for the plugin's names: how one that arrives while the app
  is in front shows, and what a tap does. It hears of no other notification, and is not asked about
  one that was removed. The newest half of the plugin that is not closed answers. An owner holds
  nothing that keeps its half alive.
- **One that an earlier run left** and that arrives while the app is in front does not show, unless
  the owner says how (`present_left`): what it showed can be out of date, and what it scheduled
  comes at the time it was meant for.
- **A show** waits at most 2 seconds, and one at the due time of what it replaces (below) 2.5 seconds,
  all its questions together. It hands nothing over after that. It is given a function that runs when the system takes the
  post, also after the show gave up: a notification that nobody wants by then stays unless the half
  removes it there. Of two shows of one slot at once, the second fails. So does one that the user's
  settings refuse in a slot that is owed a second removal.
- **A removal** is asked for at once, and `finish` looks at the system's list until the notification
  is gone. The system removes with no answer, and delivers some time after it took a post. So a post
  that was never seen in the list may still arrive: the answer is `Removal::Asked` then, and the
  half removes it once more a second later. A removal that comes sooner than that is answered with
  `Asked` again. `Removal::Done` says that it is gone for certain.
- **A schedule** (`schedule`) is delivered at its time by the system, also when the app does not
  run. A slot has one scheduled beside the one on screen, under the same name. A plugin that
  schedules removes the two apart: `begin_scheduled_removal`, and then `begin_shown_removal`, so
  that one whose time comes between the two is found by the second. One whose time has just come is
  in neither of the system's lists until it is on screen, so the second answers `Removal::Asked`
  until the list of the scheduled ones has been without it for a second. At the start of a run every
  slot counts as one that an earlier run scheduled. `begin_removal` takes both away, for a plugin
  that schedules nothing.
- **A show in the place of a scheduled one** that was removed as it came due waits until that one is
  on screen, or was refused by the delegate, and at most a second from its time. Then it posts. Only
  when the old one had not come by then does it look whether that is the one there, and post once
  more, quietly, if so. A scheduled one that a schedule replaced as it came due counts too. Any other show waits for
  nothing and asks for no list. The notification itself says when it is due, so this holds for one
  that an earlier run scheduled, as long as the system lists it.
- **What a tap tells** (`Tap`): the slot, and the number that the notice was posted with
  (`Notice::place`), read strictly: anything else there is none.
- **The sound.** The system asks the user once for the whole app, so `request_authorization` asks
  for the sound when an owner of any plugin says that it plays one (`plays_sound`).
- **The settings page** (`open_settings`) is an iPhone's. A Mac has none.
- **On an iPhone** the crate keeps the app awake once it left the screen, with one background task
  for the whole app, which `Notices` takes and ends by itself: from a post until its answer, and
  from a removal until the second one is made, and 1.25 seconds more. An app extension and every
  other system get none. **For 10 seconds after the system took the time back no task begins:** the
  system gives one, never says that it is over, and kills the app (seen on iOS 26.5). A removal in
  that time is made without one, and one that the suspension cuts off is made when the app runs
  again. A half with a background task of its own, as Live Updates has for ActivityKit, asks
  `may_hold_app` before it, and says `background_time_ended` when that one is taken back. **The limit
  is the app's:** one with tasks of its own shares the 30 seconds with these. **No task
  here is held with less than 10 of them left,** so an app gets about 20: the system is asked every
  two seconds, since its own word that the time is over comes on the main thread, and on a busy
  device too late to save the app. The rest of 10 seconds counts while the device is
  awake, and is over when the app comes back to the front.
- **At the close** the half calls `Notices::close` first. A show that waits posts nothing after
  that, and no tap is told to the half.
- **Threads.** A call that waits panics on the main thread, which the system needs meanwhile.

## The delegate

The crate sets its own only where the app has none: before a first show, and at
`Notices::claim_delegate`, which a half that wants the tap that starts the app calls on the main
thread before the launch ends. A delegate of the app's own stays in place, and one that the app sets
later takes the place of the crate's. Then the app's decides about every notification, and no half
hears of a tap.

A notification that no plugin has a name for gets the answer it has with no delegate: it does not
show while the app is in front, and nobody hears of its tap. An owner that panics counts as one that
does not answer. At most 4 plugins of one app register; a fifth is refused.

## What leaves the app

The title, the text and the name of the group go to notification services, and in `userInfo` the
numbers of the run, of the post and of the place, and of a scheduled one the time at which it is
due. The strings that Foundation holds of them cannot
be wiped; the crate copies no text of its own. It logs nothing, and an error holds no message of the
system's.

`unsafe` is in the module `system` alone, which is built for Apple targets. On any other system the
crate has no notification center: the rest builds and is tested there.

## Tests

```sh
cargo test -p framebind-notice-center
```

They post nothing. On a Mac they also read the requests and call the delegate with
UserNotifications' own objects. `testing::FakeCenter` is a center of a test's own, which the halves'
tests share. Real notifications are the plugins' to post:
`plugins/live-update/apple/tests/notices/run.sh`.

The package leaves out `tests/`, whose files read the rest of the Framebind repository. They run
there.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
