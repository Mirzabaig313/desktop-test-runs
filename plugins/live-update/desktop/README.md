# framebind-plugin-live-update-desktop

The Live Updates plugin's platform half for desktop systems, in Rust: on Linux a notification of the
desktop portal (`org.freedesktop.portal.Notification`, over the session bus), on Windows an icon in the
notification area and the progress bar of the taskbar's button. It is the twin of the Android half, the
Kotlin class `dev.framebind.plugin.liveupdate.LiveUpdatePlugin`, and answers the Rust half
`framebind-plugin-live-update` on the same channel and wire.

## Registering the half in a desktop app

The app's crate depends on `framebind-plugin-live-update` (the Rust half, which asks) and on this
crate, and its `app!` line registers one `LiveUpdateHalf`:

```rust,ignore
framebind_desktop::app!(|| {
    use framebind_desktop::AppConfig;
    use framebind_plugin_live_update_desktop::LiveUpdateHalf;
    AppConfig::new(root).platform_half(LiveUpdateHalf::new())
});
```

On other systems the crate builds, and its half answers every call as with no half
(`PluginError::Missing`).

## On Linux

### What shows

| | A notification of the portal |
| --- | --- |
| Title, text | yes; a `<` shows as `‹` |
| Chip text, progress, countdown | no |
| Needs a permission | no; a sandboxed app's user can turn its notifications off |

A later show replaces the notification. The first is of normal priority and the later ones of low, for
which a desktop can leave the banner out.

With no session bus, no portal, or a portal that refuses the app, a show is answered as with
notifications off. A portal that does not start fails the first call too, since an earlier run's
notification may be on screen.

### What the app must install

**A desktop may show nothing and not say so:** the portal answers a post before the desktop took it. GNOME
Shell 47 to 50 drops every notification of a program that it does not know, and the show has succeeded
all the same. It knows a program by two things together:

- **A `.desktop` file named `<app id>.desktop`,** in `applications/` below `~/.local/share`, `/usr/share` or
  `/usr/local/share`, not in a folder below that. It has `Type=Application`, a `Name`, and an `Exec` whose
  program exists: an absolute path. It has no `Hidden=true` and no `DBusActivatable=true`.
- **The app id,** which the portal gives the desktop. The half tells the portal the id that the host set
  (`framebind_portal::set_app_id`), before each show and each end. The portal takes it from version 1.19.4
  on, for a program outside a sandbox, and only with that file installed. Without an id, or with an older
  portal, the portal takes the id from the systemd unit that the desktop started the program in. A program
  started from a terminal then has none, or the terminal's.

An app id has at least two parts split by dots, of letters, digits, `_` and `-`, none starting with a
digit, and 247 bytes at most.

### The lock screen

Linux has no certain way to keep one notification off the lock screen. **A live update left at
`LockScreen::Hidden`, the default, is posted, and a locked screen can show its title.** Its text, chip
text and countdown are not posted, so they show on the unlocked screen neither. A title that must not
show on a locked screen does not go in a live update.

| Mode | Posted | The hint with it |
| --- | --- | --- |
| `Hidden` | the title | `hide-on-lock-screen` |
| `ShownUnlessUserHidesContent` | the title and the text; `public_title` is not used | `hide-content-on-lock-screen` |
| `Shown` | the title and the text | none |

A desktop may ignore a hint: GNOME Shell 48 to 50 and the KDE portal up to 6.6 do not read them. A portal
of the interface's version 1 refuses a post that has one, so the half posts without it there. What a
locked screen shows is then the user's own setting for the desktop. GNOME's lock screen shows the app's
name and a count by default, no title and no text (GNOME Shell 48); the user can turn the details on for
each app.

### What an app does

- **At lock and at sign-out: `end_all()`.** The half asks the portal to remove the notifications, and once
  more a second later, since the portal can carry a removal out before the post ahead of it. **A
  notification that was posted just before stays for up to half a second more:** the GTK and the KDE portal
  lose one for good that is removed sooner. The call fails when the portal does not answer within 2
  seconds, when it left with something on screen, and while a post has no answer yet. The half then asks
  again until it succeeds, for as long as the app runs.
- **Before it quits: `end_all()`, and wait for its answer.** The portal keeps a notification when its app
  ends. A close tries the removal once, up to 200 ms after the close, and waits for it for at most
  250 ms.
- **When it starts: `end_all()`.** It removes what an earlier run left, when the portal knows both runs by
  the same app id. The first live update call of a run does the same.

A show and an end each wait for the desktop at most 2 seconds, and up to half a second more for each
connection that they end.

### What can stay after an end

- **A desktop's own history.** The portal removes a notification, not a record of it: once one has
  expired, a server that keeps a history or a log can still list its title and text. A live update shows a
  status, never a secret.
- **On GNOME, what an app that did not end left.** GNOME Shell writes the title and the text of each
  notification to the disk, unencrypted, in `~/.local/share/gnome-shell/notifications`. An end takes them
  out. An app that was killed, or a computer that lost its power, leaves them in the file, and GNOME shows
  them again after the next login, until the app runs and calls `end_all()`.
- **What another app id posted.** The portal keeps notifications by app id and name, so an end reaches only
  those of its own id, and it succeeds without reaching the others. A run from the menu and one from a
  terminal have different ids unless the half can tell the portal the app's (see "What the app must
  install").
- **One whose notification server is slow.** With the GTK and the KDE portal, a post that the server took
  longer than half a second to answer, or longer than 200 ms at the close, loses its name to a removal that
  comes before that answer. It stays until it expires: 5 seconds by default on Plasma, and for ever on a
  server with no time limit, such as `mako` as it is installed.
- **On KDE Plasma** the portal makes a new notification for each show and removes the newest alone, so
  there the half removes the old one before each show, and each one pops up anew. Plasma keeps an expired
  notification in its history unless its priority is low, so there every one is of low priority; a user
  who has Plasma keep those too finds them there. The half knows Plasma by `KDE` in
  `XDG_CURRENT_DESKTOP`: with KDE's portal on another desktop, earlier shows can stay.
- **A portal or a notification server that restarted** may no longer know the notification. GNOME's does.
- **A post that lands as the app closes.** While the process lives, one that the portal held for longer
  than about 4 seconds comes after the last removal. An app that quits is gone about 250 ms after the
  close, so one that lands later than that stays. The first live update call of the next run removes it.

### Two programs with one name

The four notifications are named `framebind-live-update-<name>-0` to `-3`. `<name>` is the app id, else the
program's file name, with `_` for each character other than a letter, a digit, `.`, `_` and `-`, cut at
128 bytes. Two running copies of one app share the names, and so do two programs with no app id and the
same file name: the first call or an end in one removes the other's, and on Plasma an end can take away
the other's in place of its own, which then stays until it expires.

### What leaves the app

What the tables above show goes over the session bus to the portal and to the desktop's notification
server, which the half trusts. GNOME also writes it to the disk until the end. The texts are borrowed from the call, which is wiped, and a changed copy is
wiped too. The message that `zbus` builds from them is freed without a wipe. Nothing is logged.

There is one connection while a notification may be on screen, and none at rest. The thread that calls
runs it. The portal is told the app id over it. When the portal did not answer a post within 2,000 ms, the thread `framebind-live-late` waits for
that answer, so that a post which lands late is removed: one for each live update at most, until the
answer or the half's close.

## On Windows

Windows has no live status for a program that is not packaged, so the half uses two older surfaces
that need no registration, no permission and no prompt.

- **One icon in the notification area,** for every live update of the app: the program file's first
  icon, else Windows' own for a program. Its tooltip is the title of the live update that started
  last, up to 127 UTF-16 units. A new icon is in the overflow until the user moves it out.
- **The bar of the taskbar's button:** the progress of the last started live update that has any. A
  journey shows as its value of its whole length. Without a button, or in a high contrast theme,
  there is no bar, and the show is answered as shown.
- **A balloon at a live update's first show, on Windows 11 only,** and none at `LockScreen::Hidden`,
  the default. A click on the icon or the balloon does nothing.

| `LockScreen` | The balloon on Windows 11 |
| --- | --- |
| `Hidden` | none |
| `ShownUnlessUserHidesContent` | `public_title`, else the program file's name |
| `Shown` | the program file's name |

The text, the chip text and the countdown are not shown. Promotion is `Unsupported`.

**Why a balloon never has the title or the text.** What an app ends at a lock must be gone, and Windows
can keep a balloon:

- **On Windows 10** a balloon stays in the Notification Center until the user dismisses it, as
  Microsoft's page of `Shell_NotifyIconW` says, and no page names a call that takes it away. So there is
  none. The half reads the build from the registry (`CurrentBuildNumber`, 22000 or later raises one); one
  it cannot read counts as Windows 10.
- **On Windows 11** a balloon that was shown does not outlast its banner, by the same page. With "do
  not disturb" on, which can turn itself on, notifications go to the notification center without a
  banner. Whether a balloon does, and whether the end takes it out again, is not known. So a balloon
  holds only what the app wrote as public, or its name.

**A locked screen** shows the tooltip and the bar to nobody: both are on the user's desktop, and a
locked session shows another. Whether it can show a balloon is not documented; `Hidden` raises none.

**An end** takes the title out of the tooltip before it is answered as done, and the bar away. When
other live updates go on and no balloon was raised, the icon stays with the title of one of them. Else
the icon is deleted, and added again without a balloon for those that go on, so an end takes their
balloon too. Only calls that Windows carried out count: one it refuses says nothing, since it can refuse
for a moment what it could do, as when the computer wakes up. After a failure the plugin tries again by
itself, after a second and then at growing waits.

**With no visible window of the app** a first show is answered as `Refusal::NotificationsOff`: the icon
and the button belong to a window. That is so before the app's first frame too, so a live update starts
after it. A window that hides later keeps the icon.

### What Windows keeps

- **The tooltip of an icon that is gone.** Windows remembers each program's icon for its settings page,
  in the user's registry, as people who examined it describe; Microsoft does not. Windows 11 has the
  first tooltip (`HKCU\Control Panel\NotifyIconSettings`), Explorer the last one
  (`...\CurrentVersion\TrayNotify`), also after the program ended. So an icon is added with the
  program file's name, and has that name again, and no balloon, before it is deleted: no title is the
  first or the last thing Windows is told of it. The program's name, path and picture stay.
- **An app that is killed cannot do that.** Its icon stays until the pointer passes over it, or until
  Windows notices, and its last title can stay in the registry. An app calls `end_all()` when it
  starts, as on every system, but on Windows this half cannot reach an icon of an earlier run: it is
  known by a window that is gone. So the title itself is what an app can choose: one that may stay,
  such as "Uploading 3 files" and not a file's name.
- **A normal exit,** and the end of the user's session (a log-off or a shutdown), tries the removal once
  and waits for it 250 ms at most. An app calls `end_all()` and
  waits for its answer before it exits.
- **What others read.** A screen reader, and an app that may read notifications, keep what they read.
  Windows' notification database may keep a balloon's line.
- **Copies in memory.** Explorer has its own copy of the texts, which the half cannot wipe. It wipes its
  own.

A live update shows a status, never a secret.

### Limits

- **Explorer can hold a call for seconds** when it hangs: about 7, by a published study of the call and
  not by Microsoft's page, and one more to ask whether it answers. An end can wait for two such calls
  in a row, so 16 seconds. No limit is known for the call that sets the bar, so an end whose deletion had
  no answer leaves the bar to the next try. The calls run on a `framebind-plugin` thread or on
  `framebind-live-pace`, and the plugin's next calls wait for them. The app's window and the half's
  `close` do not.
- **A show that Windows refuses** is tried again at once, and once more after 500 ms. Then the plugin
  sends it again, up to three times. A Windows that refuses for longer ends the live update as
  `Refusal::Failed`.
- **An icon of a window that is gone** may take no more calls. When Windows refuses both its deletion
  and a change of nothing, it counts as gone.
- **After Explorer starts again** it knows no icon, and the next show adds it. While it does not run, an
  end with an icon up fails and is made again.
- **The icon's number** below the app's window is `0x4B7D`. An app that has an icon of its own on that
  window takes another.
- **COM:** the taskbar's object is made for each call, on the calling thread, and released before the
  call returns.

### Checking it on a Windows PC

The machine tests call this Windows and show an icon and a window for a moment. They need a desktop
with Explorer:

```sh
cargo test -p framebind-plugin-live-update-desktop --lib tray:: -- --include-ignored --skip by_hand --test-threads=1
cargo test -p framebind-plugin-live-update-desktop --lib tray::tests::by_hand -- --ignored --exact
```

The second runs for a minute and a half, with 15 seconds between its steps. Open the overflow of
the notification area and look:

1. After 15 s: an icon whose tooltip starts with "1:", a bar at 40 percent on the button, no balloon.
2. After 30 s: the tooltip starts with "2:". Windows 11 raises one balloon with the program's name,
   Windows 10 none.
3. After 45 s: the tooltip starts with "1:" again. Nothing of "2:" is left, and no balloon, also not
   in the Notification Center.
4. After 60 s: the tooltip starts with "3:", and Windows 11 raises a balloon.
5. After 75 s: no icon, no bar, no balloon, and nothing in the Notification Center.

Then run it again for each of these:

- **"Do not disturb" on, on Windows 11.** Look in the notification center at step 2, after step 3 and
  after step 5. If the balloon is never there, or is gone after each end, a balloon at `Shown` could
  have the title and the text: `balloon_text` in `src/tray_rules/mod.rs` is the place, and its docs, this
  section and the lock screen section of the Rust half's crate doc change with it. If one stays
  after an end, Windows 11 gets no balloon either: `raises_balloons` in the same file answers false.
- **Lock the screen** (Win+L) after step 1, and once more right after step 2's balloon. Nothing of "1:" may
  show on the locked screen. Write down whether the balloon does. Do it once with a hibernation in
  between, and look at the locked screen after the wake.
- **End `explorer.exe`** in the Task Manager after step 1 and start it again. Step 2 brings the icon back,
  and step 5 leaves nothing. Then end it after step 4 and start it again after step 5: nothing is left.
- **In an app:** close the window with a live update on screen. The icon goes at once, without the
  pointer.

**What stays in the registry,** on Windows 10 and on Windows 11. Explorer's list is binary, with its texts
as UTF-16 whose letters are turned by 13 places (ROT13), and Explorer writes it when it ends. A search
in the registry editor finds nothing in it. A script reads it, and prints where a title was found, never a
value:

1. `cargo test -p framebind-plugin-live-update-desktop --lib tray::tests::by_hand_control -- --ignored --exact`
   deletes an icon that still has a title, as no live update does.
2. Run `by_hand` to its end.
3. Sign out and in again.
4. `powershell -ExecutionPolicy Bypass -File tests\kept-titles.ps1`, in this crate's folder. It must find
   `fbcontrol` and not `fbtitle` (exit code 0). When it finds neither (2), it proves nothing on this
   Windows. When it finds `fbtitle` (1), a title stayed.

## Tests

`cargo test -p framebind-plugin-live-update-desktop` runs the rules of the Windows icon on every host, and
on Linux what each notification holds and the half against a bus that never answers. The names, the
texts and the wait before a removal have their tests in `crates/framebind-portal`. The tests that serve a portal need `dbus-daemon` and
`setpriv` (util-linux) and are ignored by default:

```sh
# Linux, with a portal the tests serve on a private bus.
cargo test -p framebind-plugin-live-update-desktop --lib -- --include-ignored
```

On Linux the unit tests include `crates/framebind-portal/tests/fixture/mod.rs`, the private bus they share
with the other halves.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
