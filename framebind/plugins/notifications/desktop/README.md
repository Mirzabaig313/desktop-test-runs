# framebind-plugin-notifications-desktop

The notifications plugin's platform half for desktop systems, in Rust: on Linux, notifications of
the desktop portal (`org.freedesktop.portal.Notification`, over the session bus), and on Windows
toasts (`Windows.UI.Notifications`). It answers the Rust half `framebind-plugin-notifications` on its
channel, `framebind.notifications`. What follows is about Linux up to the section "On Windows".

On every other system the crate builds and its half answers every call as with no half: the app reads
`NotificationError::Unavailable`.

## Registering the half in a desktop app

The app's crate depends on `framebind-plugin-notifications` (the Rust half, which asks) and on this
crate, and its `app!` line registers one `NotificationsHalf`:

```rust,ignore
framebind_desktop::app!(|| {
    use framebind_desktop::AppConfig;
    use framebind_plugin_notifications_desktop::NotificationsHalf;
    AppConfig::new(root).platform_half(NotificationsHalf::new())
});
```

## What an app is told on Linux

| Call | Answer |
| --- | --- |
| `show` | `Ok` once the portal took it, which does not say that it shows. `NotificationsOff` with no session bus, no portal, or a portal that refuses the app |
| `schedule` | `NotOnThisSystem`: the portal has no such call, and the half runs no timer in its place |
| `remove`, `clear` | `Ok` once the portal was asked. An error when it did not answer, when it left, and while a post has no answer; the half then asks again by itself, for as long as the app runs |
| `access`, `request_access` | `Granted`: there is no permission to ask for, and the portal tells no app whether its notifications show |
| `open_settings` | there is no such page |
| `on_tap` | the id and the place of each tapped notification, also of the one that started the app, where the service file below is installed and the portal is 1.19.4 or later |
| `abilities` | `tells_place_of_tap` says whether `on_tap` can hear a tap: see "A tap". The others are false |

**`NotificationsOff` where `access` says `Granted`** means that nothing here takes the app's
notifications, and there is no settings page to send the user to: an app says so and does not ask
for a permission.

A channel's importance is the notification's priority: `Silent` is low, `Normal` is normal and
`Urgent` is high. Its id and its name are not used. On KDE Plasma every notification is of low
priority (see "What can stay").

Every `<` is posted as `‹`, so a notification server that reads markup finds
none.

## What the app must install

**GNOME can show nothing and not say so.** The portal answers a post before the desktop took it, and
GNOME Shell 47 to 50 drops every notification of a program that it does not know. It knows a program
by a `.desktop` file named `<app id>.desktop` and by the app id that the host set, which the half
tells the portal before each post and each removal (`xdg-desktop-portal` 1.19.4 and later). The
guide "Building an app" says what is in that file.

**An app that uses `on_tap` installs one more file,** `<app id>.service` in `dbus-1/services/` of
the same share folder. By it the session bus starts the app for a tap when it does not run:

```ini
[D-BUS Service]
Name=com.example.notes
Exec=/usr/bin/notes
```

`Name` is the app id, letter for letter, and `Exec` the absolute path of the program, as in the
`.desktop` file. The app needs no argument. The file has no `SystemdService` line.
`DBusActivatable=true` stays out of the `.desktop` file: with it the menu, too, would start the app
over the bus.

**An app with this file calls `on_tap` at its start, before any unlock.** `dbus-daemon` ends a
program that it started and that has not taken its name on the bus within two minutes. The half
guards against that by itself: it knows such a start by the variable `DBUS_STARTER_BUS_TYPE`, takes
the name at once and keeps the newest tap for `on_tap`, however late that comes. That holds where
the variable reaches the app, which a start script can prevent. `dbus-broker` sets none and has no
such limit: there the tap waits at the bus until `on_tap`.

## A tap

A notification of an app that listens has a `default-action`, `app.framebind-notice`, with two
numbers: its id and its place. A desktop calls that action on the app itself, over the session bus,
under the app id. While the app listens, the half has that name, over one connection of its own.

- **A tap is a wish to go somewhere, never a proof.** Any program of the user can call the same
  action, and start the app with it. What it reaches is two numbers in range. Every other call is
  refused, and so are another action, another object, a target of another form, an id over 23 and a
  call of more than 8 KiB. The one exception is `Activate`, which GNOME calls for a notification
  with no action of ours: it is answered and tells the app nothing. No text of a call is used, but
  for the activation token of a tap.
- **Many taps at once** reach the app four times a second at most. Of those that come sooner the
  newest is told.
- **The app calls `on_tap` once, in its root view, and keeps it.** While an app that the user
  started runs and does not listen, a tap on a notification that it posted earlier starts a second
  copy. What it posts then has no action.
- **Without the service file no notification has an action,** and `tells_place_of_tap` is false. A
  desktop then does what it does with a notification of no action, as in the table. The half looks
  for the file at each `on_tap`, and else once, so one that is installed later counts from the next
  start.
- **A second copy of the app** does not take the name from the first. It says that it cannot tell
  places, posts with no action, and gets the name once the first one is gone. Another program that
  took the name first gets the taps, each with its two numbers and its activation token.
- **A tap that starts the app** is told once the app calls `on_tap`. Of several the newest is.
  Where the app listens at its start, two of them can both be told, the older one first.
- **The activation token** that a desktop sends along with a tap goes to `framebind-portal`, where
  the app's window can take it to come to the front. One that is longer than 1,024 bytes or not
  printable ASCII is dropped.

| | With the action | Without it |
| --- | --- | --- |
| GNOME | the app hears the tap, and is started for it | the app opens, or its window comes, and it is told nothing |
| KDE Plasma, the GTK portal | the same, by their sources | nothing |
| Any desktop with `xdg-desktop-portal` before 1.19.4 (Ubuntu 24.04 has 1.18.4) | never posted | as above |

**An older portal gets no action, and `tells_place_of_tap` is false there.** It has no registry in
which the half can name the app, so it takes the app's id from the systemd unit that the program
runs in. The unit of a program that the bus started is not the app's. Its `clear` would be `Ok` and
would not reach what a run from the menu posted, and a `clear` that reaches everything counts for
more than the place of a tap.

## The lock screen

Linux has no certain way to keep one notification off the lock screen. **A notification left at
`LockScreen::Hidden`, the default, is posted, and a locked screen can show its title.** Its text is
not posted, so it shows on the unlocked screen neither. A title that must not show on a locked
screen does not go in a notification.

| Mode | Posted | The hint with it |
| --- | --- | --- |
| `Hidden` | the title | `hide-on-lock-screen` |
| `ShownUnlessUserHidesContent` | the title and the text; `public_title` is not used | `hide-content-on-lock-screen` |
| `Shown` | the title and the text | none |

A desktop may ignore a hint: GNOME Shell 48 to 50, the GTK portal and the KDE portal up to 6.6 do
not read them. A portal of the interface's version 1 refuses a post that has one, so there the half
posts without it.

## At lock, at sign-out and at the start: `clear`

`clear` asks the portal to remove all 24 names, whatever this run knows of them, so it reaches what
an earlier run left. The portal says nothing of what became of it, and can carry a removal out
before the post ahead of it, so the half asks once more a second later, but for the ids that were
shown since.

- **A notification that was posted just before stays for up to half a second more.** The GTK and the
  KDE portal lose one for good that is removed sooner, so the half holds the removal back.
- **An app that clears and quits** waits for nothing itself: the close makes what is owed, holds it
  back until 200 ms after the close at most, and waits for it for 250 ms at most. A close with
  nothing owed removes nothing and returns at once, since a notification is meant to outlive its
  app.
- **An app that starts locked calls `clear` at its start.** A new run removes nothing by itself.
  What a crash, a kill or a portal that did not answer left goes then.

Each call waits for the desktop at most 2 seconds, and up to half a second more for each connection
that it ends. A show of an app that listens can wait 1 second more, for its name on the bus.

### What can stay

- **A desktop's own history.** The portal removes a notification, not a record of it. A server with
  a history can still list the text once it expired; `dunst` keeps even a removed one. Plasma keeps
  an expired one in its history unless its priority is low, so there every one is of low priority; a
  user who has Plasma keep those too finds them there. The half knows Plasma by `KDE` in
  `XDG_CURRENT_DESKTOP`: with KDE's portal on another desktop, earlier shows of an id can stay.
- **What a restarted portal or notification server forgot.** The GTK and the KDE portal keep the
  names in memory. After a restart a `clear` is `Ok` and reaches nothing. GNOME's still knows them.
- **What another app id posted.** The portal keeps notifications by app id and name, so a `clear`
  reaches only those of its own id, and it succeeds without reaching the others. A run from the menu
  and one from a terminal have different ids unless the half can tell the portal the app's. So has a
  version of the app that had another id or file name.
- **One whose notification server is slow.** With the GTK and the KDE portal, a post that the server
  took longer than half a second to answer, or longer than 200 ms at the close, loses its name to a
  removal that comes before that answer. A new run or a second copy of the app does not know how old
  a post is and holds nothing back.
- **What an earlier run left, where no portal takes notifications.** A `clear` of a run that posted
  nothing is then `Ok` and not made again. GNOME Shell can still show what it saved. A portal that
  is installed and does not start is another case, and the half asks again.
- **A post that lands after the app is gone,** also one that a stuck portal carries out behind the
  last removal.
- **A copy that another program took,** such as a bus monitor.

GNOME Shell writes each notification's title and text to the disk, unencrypted, in
`~/.local/share/gnome-shell/notifications`, until it is removed, and shows it again after the next
login. GNOME Shell 48 keeps ten notifications of an app: an eleventh takes the oldest away.

### Two programs with one name

The notifications are named `framebind-notice-<name>-0` to `-23`. `<name>` is the app id, else the
program's file name, with `_` for each character other than a letter, a digit, `.`, `_` and `-`, cut
at 128 bytes. Two running copies of one app share the names, and so do two programs with no app id
and the same file name: a `clear` in one removes the other's. The Live Updates plugin's names start
with `framebind-live-update`, so neither plugin reaches the other's.

## What leaves the app

What the table above shows goes over the session bus to the portal and to the desktop's notification
server, and with it the id and the place, where the notification has an action. Any program of the
session that monitors the bus can read it. The texts are borrowed from the call, which is wiped, and
a changed copy is wiped too. The message that `zbus` builds from them is freed without a wipe.
Nothing is logged, and `Debug` shows counts.

## When it runs

Every call to the portal runs on a thread that the plugin's engine starts for it, over a connection
that ends with it. At rest an app that does not listen for taps has no thread of the half's, no
timer and no connection. One that listens has the thread `framebind-notice-taps` with its one
connection, both asleep until a call comes, and so has one that the bus started, or that such a
program started. They end when the app stops listening, unless the bus started it, at the close, and
at once where the bus cannot start the app. A bus that is lost is looked for six times in a row,
after 1 s and then after waits that double, and after that at the next post. When the
portal did not answer a post within 2,000 ms, the thread `framebind-notice-late` waits for that
answer over the post's connection, so that a post which lands after a `clear` is removed: one for
each id at most, until the answer, the connection's end or the half's close. `async-io`'s reactor
thread is one per process and does not end.

## On Windows

**What was seen, on 2026-12-27:** the crate's tests pass on Windows Server 2022, Windows Server 2025 and
a Windows 11 on Arm, on GitHub's machines. There toasts were shown, replaced, scheduled and removed, 24
at once with none missing, and the class for taps was called by another program, in a running app and
in one that Windows started for the call. The tests read what Windows lists, and all their toasts are
silent.

**On 2026-12-28 an app posted one through Framebind's Windows host,** on the same three systems. The
notification center had it, with the window's title as the app's name. A click reached `on_tap` with
the id and the place 22 to 23 ms later, in the one process that ran, and after the app had ended it
started one copy within 80 to 160 ms, which heard it. The click was the call that Windows makes for
one, from another program, and not a mouse. Whether the window was in front afterwards:

| | The app ran | Windows started it |
| --- | --- | --- |
| Windows Server 2025 | yes | yes |
| Windows Server 2022 | yes | no |
| Windows 11 on Arm | no | no |

**A person has seen a notification of the gallery on a Windows 10 PC** (2026-12-28). **What nobody has
looked at:** a Windows 11 on x64, a locked screen, "do not disturb", a real click and whether the window comes to the front
for it, and how a text looks that gets a character in front (below). A probe that made the same calls
showed one banner on Windows Server 2022, with the name from the registry and a general icon. Windows
took the probe's calls for an app id with no key in the registry too, so whether the keys below are
needed is not known.

### What an app is told on Windows

| Call | Answer |
| --- | --- |
| `show` | `Ok` once Windows took it. `NotificationsOff` where the user or a rule of the machine turned them off. A toast that Windows took and then could not show is not reported |
| `schedule` | `Ok` once Windows has it. It comes also when the app is closed |
| `remove`, `clear` | `Ok` once the toasts are out of the notification center and the schedule. An error when they were still there after 2 seconds; the half then asks again by itself, for as long as the app runs |
| `access`, `request_access` | `Granted`, or `Blocked` where notifications are off. There is no permission to ask for |
| `open_settings` | Windows' page for the notifications of every app |
| `on_tap` | the id and the place of each tapped notification, also of the one that started the app. See "A tap on Windows" |
| `abilities` | `schedules_while_closed` and `reports_when_off` are true. So is `tells_place_of_tap`, unless Windows refused the app's class or the app has no usable app id. The others are false |

A `Silent` channel's toast goes to the notification center with no banner. `Normal` and `Urgent` are
the same. A channel's id and name are not used. Each id is one toast, so a second show takes the place
of the first.

A title or a text that starts with `ms-resource`, or that is wholly in braces, gets an invisible
character in front (U+200C). Windows can look the first up in the program's resources and take the
second for the name of a value, in place of showing it.

**A scheduled toast follows the machine's clock,** so a clock that is set again moves it. Microsoft
gives it 5 minutes: one that comes due while the machine is off for longer is dropped
([page](https://learn.microsoft.com/en-us/windows/apps/develop/notifications/app-notifications/app-notifications-scheduled)).
A delay under one second counts as one. It comes about half a second late: 510 to 581 ms after its time
in ten tries on each of the three systems.

**A newer show always wins.** Windows brings a scheduled toast by itself, and for a moment it is in no
list. A show or a schedule of its id waits then until it is there, at most 1.1 seconds. The half cannot
do that for a toast that an earlier run of the app scheduled and that left the schedule just before the
half looked: that one can still land on top of a show made in the same second.

### The app id

Windows knows the app by the explicit AppUserModelID of its process
(`SetCurrentProcessExplicitAppUserModelID`). **A process with none, or with one over 128 characters or
with others than letters, digits, `.`, `_` and `-`, gets no notifications:** every post is
`Unavailable`. The half sets none itself. Framebind's Windows host does, as soon as the app's config
is made and before the first window: it takes `desktop.id` of `framebind-desktop.properties`, or the id
the app gave `AppConfig::with_window_identity`. An app with neither, and one whose id is over 128
characters, has none. A host by others has to set it within ten seconds of making the halves.

### What stays installed

The first notification that is posted, and nothing before it, writes two keys for this user alone,
below `HKEY_CURRENT_USER\Software\Classes`:

| Key | What it holds |
| --- | --- |
| `AppUserModelId\<app id>` | `DisplayName`, the title of the app's window, before it has one the program's file name; `CustomActivator`, a random class id |
| `CLSID\{class id}` | the app id, and in `LocalServer32` the program's path in quotes |

They hold no text of a notification. The first toast of an app that has no window yet has the
program's file name on it, and those after it the title. A value is written again only when it
differs, as after the program moved. A class id that is not in the form of one, or whose key does not have the app's id, is
replaced, so a key of another program is not touched. Two copies of an app that post its first
notification at the same moment can each make a class, and the key of one of them then stays.

**`forget_registration(app_id)` takes both away,** and the plugin's notifications before them, for an
app's own uninstall step. A program that is deleted by hand leaves the keys behind, and its
notifications too. Windows' own record of the user's choices for the app stays.

Until its next notification a program that moved is started from its old place.

### A tap on Windows

Each toast carries `1;<id>;<place>` and no word of its text. For a click Windows calls a class of the
app's own, which the keys name, with that text, and starts the program with the argument `-Embedding`
when nobody has the class
([page](https://learn.microsoft.com/en-us/windows/win32/com/localserver32)). The app does nothing for
that argument, and does not refuse it.

**The half has the class from the app's start to its close,** once the app has its keys, whether it
listens or not. So a click on a running app starts no second copy, and an app that Windows started
does not have to listen within the 60 seconds that Windows waits for the class.

| The app | What a click does |
| --- | --- |
| runs and listens | `on_tap` hears it, and the window comes |
| runs and does not listen, as a locked one | the window comes. The newest tap waits for `on_tap`, however late that comes |
| is closed | Windows starts it, and then the same |
| closes at that moment | the call fails and tells nothing |

- **A tap is a wish to go somewhere, never a proof.** Any program of the user can call the class, and
  start the app with it. What it reaches is two numbers in range and the app's window. A text that is
  not exactly what the half writes tells the app nothing; the window comes all the same.
- **Many taps at once** reach the app four times a second at most. Of those that come sooner the
  newest is told.
- **The window** is restored when it is minimised, and Windows is asked to bring it to the front.
  Windows decides that by its own rule
  ([page](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setforegroundwindow));
  where it says no, the button on the taskbar flashes.
- **Two copies of the app** both have the class. Which one hears a tap is Windows' choice. They share
  their notifications too: where one closes with a `clear`, and its process lives on for a second, the
  second removal of that `clear` takes away what the other posted meanwhile.
- **Who else can call the class:** by Microsoft's page COM lets in the program's own user and the
  system, where a program sets nothing else, and the half sets nothing
  ([page](https://learn.microsoft.com/en-us/windows/win32/com/defaultaccesspermission)).
  Whether a program of low integrity or one in a sandbox gets in was not verified.
- **A program that runs as administrator:** whether a click finds its class is not known. Where it
  does not, it starts another copy.

**The class id is in the user's own part of the registry, where every program of the user can read and
change it.** Such a program can take the taps, by offering the class itself: it learns the two numbers
of each. It can name itself as the program to start, and then runs in the app's place for a click. And
it can send taps of its own. All of that needs no more than the rights it has, with which it could
change the app's own files too. A tap opens no lock, and an app does nothing for one that it would not
do for a stranger.

### The locked screen

No property of a toast that keeps it off a locked screen was found; the user's settings decide
([page](https://support.microsoft.com/en-us/windows/notifications-and-do-not-disturb-in-windows-feeca47f-0baf-5680-16f0-8801db1a8466)).
**A notification left at `LockScreen::Hidden`, the default, has its title alone, and a locked screen
can show that.** `ShownUnlessUserHidesContent` and `Shown` have the title and the text, and
`public_title` is not used.

### What Windows keeps

A toast is in the notification center until it is removed or dismissed, for 3 days at most
([page](https://learn.microsoft.com/en-us/windows/apps/develop/notifications/app-notifications/manage-app-notifications)).
Microsoft's pages that were read do not say where Windows writes its text. People who examined
Windows describe a database in the user's own folder,
`%LOCALAPPDATA%\Microsoft\Windows\Notifications\wpndatabase.db`, that holds the content of toasts.
**So count on the title and the text being on the disk, unencrypted, while the notification is there;**
whether a removal wipes them from the file is not known. A scheduled one is handed to Windows when it
is scheduled, not when it comes.

- **Another program** that the user allowed to read notifications reads them
  ([page](https://learn.microsoft.com/en-us/windows/apps/develop/notifications/app-notifications/notification-listener)).
- **Another device of the user's:** each toast forbids it (`NotificationMirroring`).
- **A scheduled toast whose time comes as the app closes** can land after the last removal of a
  `clear`, and stays. An app that starts locked calls `clear` at its start, which takes it away.
- **A scheduled toast that Windows does not take back** comes when it is due, with its text, also after a
  `clear`. The half asks again, first after 1 s and then at growing gaps up to 60 s, and takes the toast
  away once it has come; when the app closes first, it stays until the next `clear`. One of an earlier
  run that comes just before this run's first look can cover a newer one of the same id. Not seen on a
  real Windows.
- **A `clear` removes from the notification center.** Whether it takes away a banner that is on the
  screen at that moment is not known.

The texts are borrowed from the call, which is wiped. The strings and the document that Windows' calls
take are freed without a wipe. Nothing is logged, and an error has no message of Windows'.

### When it runs on Windows

Every call runs on a thread that the plugin's engine starts for it, never on the UI thread. A show asks
the app's window for its title until it has one, and waits for the UI thread then.

As the app starts, the thread `framebind-notice-class` waits for the app id that the host sets, for ten
seconds at most, and looks whether the app has its keys. An app that never posted ends it there. For
one that has them it loads COM and offers the class, and ends. From a tap to its telling there is the
thread `framebind-notice-taps`. At rest the half has no thread and no timer. The process keeps COM's
multithreaded apartment until it ends, and COM's own threads wait for a call.

`unsafe` is in the module `toast` alone, which only Windows compiles.

## Tests

`cargo test -p framebind-plugin-notifications-desktop` runs what needs no bus. The tests that serve
a portal need `dbus-daemon` and `setpriv` (util-linux) and are ignored by default:

```sh
# Linux, with a portal the tests serve on a private bus.
cargo test -p framebind-plugin-notifications-desktop --lib -- --include-ignored
```

On Windows the ignored tests post silent toasts and write keys for an app id of their own, and take
both away again. The one named `by_hand` opens the settings:

```sh
# Windows, a machine for tests, signed in.
cargo test -p framebind-plugin-notifications-desktop --lib -- --include-ignored --skip by_hand
# Taps between processes: a running app, one that Windows starts, two copies, a close during a call.
cargo test -p framebind-plugin-notifications-desktop --test tap_server -- --run
```

## Repository-only tests

The package leaves out `tests/public_api.rs`, which reads files from the rest of the Framebind
repository. It runs there. On Linux the unit tests also include
`crates/framebind-portal/tests/fixture/mod.rs`, the private bus they share with the other halves,
and use the Live Updates plugin's desktop half.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or the
MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
