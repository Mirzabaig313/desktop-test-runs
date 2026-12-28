# framebind-portal

The session-bus connection to the Linux desktop portal (`org.freedesktop.portal.Desktop`) that
Framebind's Linux host and the platform halves of its plugins share, over `zbus`. An app does not
use it directly.

- **Unix sockets only.** An address that names a program to run, or TCP, is not used.
- **No thread of its own.** A connection makes progress only while its thread runs `drive`. The one
  extra thread is `async-io`'s reactor, one per process, which never ends.
- **Clean end.** `end_connection` closes the socket and lets `zbus` clean up, for at most 500 ms.
- **Nothing kept.** A received message is in one block of memory, freed with it. The block is not
  wiped here. The allocator that `app!` installs does that.
- **Robust reading.** A message with an unknown header field or flag is read like any other. `zbus`
  before 6.9.0 stopped reading for good at one (RUSTSEC-2026-0724).
- **Old Flatpak sandboxes.** The greeting waits for the bus's answer to its first line, which
  `xdg-dbus-proxy` before 0.1.6 requires.

`connect_without_portal` is for a half that talks to another service, such as the secure store's.

## The app's id

The host sets the id once with `set_app_id`, and every connection registers it with the portal
(`org.freedesktop.host.portal.Registry`, portal 1.19.4 and later). The desktop then knows the
program by the same id however it was started. The portal accepts the id only if `<app id>.desktop`
is installed. Otherwise its own guess stands.

An app makes its halves before the host sets the id. A half that needs it early waits for it with
`wait_for_app_id`.

## The activation token

When the user taps a notification, the desktop sends the app a token that lets its window come to
the front. The half that gets it calls `keep_activation_token`, and the host takes it with
`take_activation_token`. Only the newest one is kept. A token that is empty, longer than 1,024 bytes
or not printable ASCII is refused. Any program of the user can send one, so it proves nothing.

## Notifications

The module `notification` posts and removes notifications through
`org.freedesktop.portal.Notification`. A half makes one `Notices` with its number of notifications
and the start of their names. A call waits at most 2 seconds, and opens a lost connection again
within that time.

- **Names.** A notification is `<start>-<app>-<number>` in every run, so a removal reaches what an
  earlier run left.
- **Removals.** A removal waits until its post is 500 ms old, but at most 200 ms once the half has
  closed. The GTK and the KDE portal lose a notification for good if it is removed sooner. The
  answer to a removal does not prove that the notification is gone, so a half removes again a second
  later, with the value in `RemovalAnswer::Asked`.
- **Failed removals.** A second removal without a portal has failed, since the notification can
  still be there when the portal is back. So has one that a portal did not answer.
- **No post without registration.** A portal that does not answer the registration of the app's id
  gets no post: it could file it under another id, where no removal reaches it.
- **Late answers.** A post without an answer in time can still land. The half waits for its
  `LateAnswer` on a thread of its own. Until then the slot posts nothing and its removal fails.
- **One show at a time.** A second show of a slot fails while the first runs, and so does its
  removal, unless the half has closed.
- **Texts.** Every `<` is posted as `‹`, since some servers read markup. The changed copy is wiped.
  The message that `zbus` builds is not.
- **Taps.** With a `TapAction` a tap calls the app. It is left out on portals without a registry,
  where an app started for the tap would have another id and could not remove earlier posts.
- **Connection.** It lives while something may be on screen, or for one call (`ConnectionLife`).
- **Old portals.** Version 1 of the interface refuses the lock screen hint and gets the post without
  it.
- **Plasma** adds a new notification for every post and removes only the newest. So the old one is
  removed first, and every post has low priority, which keeps it out of Plasma's history.

`notification::testing` is for the halves' tests.

The crate forbids `unsafe` and logs nothing. On any system but Linux it is empty.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
