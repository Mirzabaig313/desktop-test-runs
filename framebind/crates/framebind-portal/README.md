# framebind-portal

The session-bus connection to the Linux desktop portal (`org.freedesktop.portal.Desktop`) that the
platform halves of Framebind's plugins share, over `zbus`. An app does not use it: it registers the
halves, which do.

- A connection is made to a Unix socket only. An address that names a program to run, or TCP, is not
  used.
- `zbus` starts no thread: the thread that uses a connection runs it (`drive`), and a connection that
  nobody runs does nothing. `zbus`'s own runtime is not built.
- Every connection is ended by `end_connection`, which closes the socket and lets `zbus` finish its
  own clean-up, for at most 500 ms. Dropped in another way, it is closed too, without that clean-up.
- A message whose header has a field or a flag that D-Bus does not have is read as any other. `zbus`
  before 6.9.0 stopped reading for good at one (RUSTSEC-2026-0724).
- A message that came is in one block of memory, which is freed with it: the connection keeps no copy
  and takes no file descriptors. The block is not wiped here; the allocator that `app!` installs does it.
- `error_name` gives the name of an answered error, which `zbus` keeps in one of two places.
- The greeting waits for the bus's answer to its first line. `zbus` 6 sends all of it at once, which
  `xdg-dbus-proxy` before 0.1.6, the filter of a Flatpak sandbox, does not take.
- The app's id is one value for the process (`set_app_id`, which the host calls). With it, every
  connection first tells the portal who the app is (`org.freedesktop.host.portal.Registry`, portal
  1.19.4 and later), so that the desktop knows a program by the same id however it was started. The
  portal takes the id only when the app's `.desktop` file, `<app id>.desktop`, is installed. Without
  an id, or when the portal refuses it, the portal's own guess stands.
- A half that talks to another service than the portal, as the secure store's does, connects with
  `connect_without_portal`, which tells the portal nothing.
- The host sets the id after the app made its halves. A half that needs it before its first call
  waits for it with `wait_for_app_id`.
- `async-io`'s reactor thread is one per process and does not end.

## The activation token

A desktop that calls the app for a tap sends a token with the call, by which the compositor lets the
app's window come to the front. The half that got the call keeps it here
(`keep_activation_token`), and the host takes it (`take_activation_token`). There is one for the
process, the newest. It is kept once and taken once. A text that is empty, longer than 1,024 bytes
or not printable ASCII is not kept. Any program of the user can send one, so it proves nothing.

## Notifications

The module `notification` posts and removes notifications through the portal's
`org.freedesktop.portal.Notification`, for the halves that do. A half makes one `Notices` with the
number of its notifications and the start of their names, and says what they hold and when they
show. A call waits at most 2 seconds, and makes a connection that was lost again within that time.

- **Names.** A notification is `<start>-<app>-<number>`, the same in every run, so a removal reaches
  what an earlier run left. Halves with different starts never reach each other's.
- **Removals.** `remove` takes slots side by side, `remove_each` any list of them, in one call with
  one time limit. A removal is held back until its post is 500 ms old, and once the half closed for
  no longer than 200 ms after the close: the GTK and the KDE portal lose a notification for good
  that is removed sooner. The answer to a removal proves nothing about the screen, so a half asks
  again a second later. The crate has no timer for that: `RemovalAnswer::Asked` has a value for the
  half to give back then. A second removal that finds no portal has failed, since the notification
  can be there when the portal is back. So has one that a portal got and did not answer, and every
  later one until a portal answers.
- **A portal that does not answer the registration of the app's id** gets no post: it could keep it
  under another app's id, where no removal reaches it. A removal goes out all the same, and has
  failed.
- **A post with no answer in time** can land later. The half waits for its `LateAnswer` on a thread
  of its own. Until then the slot posts nothing, and its removal fails.
- **Texts.** Every `<` is posted as `‹`. A changed copy is wiped. The message
  that `zbus` builds from a text is not.
- **A tap** calls the app itself when the post has a `TapAction`: a name, posted with `app.` in
  front, and two numbers. Without one the post has neither key, and neither has one to a portal with
  no registry for app ids (before 1.19.4): there an app that the bus started for a tap would have
  another id than one from the menu, and its removals would not reach what that one posted.
- **The connection** lives while something may be on screen, or for each call alone, as the half
  chooses (`ConnectionLife`).
- **One show of a slot at a time.** A second one beside it fails, and so does a removal of the slot,
  which could come too soon behind the post. Once the half closes the removal is made all the same.
- **A portal of the interface's version 1** refuses a hint about the lock screen, and gets the post
  without it.
- **On Plasma** each post is a new notification and a removal reaches the newest alone, so the old
  one is removed first, and every one is of low priority, which its history does not keep.

`notification::testing` is for the halves' tests: another bus, shorter waits and a lost connection.

The crate forbids `unsafe`, logs nothing and sends nothing of its own. On any system but Linux it is
empty.

## Tests

```sh
# Linux, with dbus-daemon and setpriv (util-linux).
cargo test -p framebind-portal -- --include-ignored
```

The package leaves out `tests/`: `public_api.rs` reads files from the rest of the Framebind
repository, and `fixture/` is the private bus that the plugin halves' tests share. They run there.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
