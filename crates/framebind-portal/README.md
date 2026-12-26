# framebind-portal

The session-bus connection to the Linux desktop portal (`org.freedesktop.portal.Desktop`) that the
platform halves of Framebind's plugins share, over `zbus`. An app does not use it: it registers the
halves, which do.

- A connection is made to a Unix socket only. An address that names a program to run, or TCP, is not
  used.
- `zbus` starts no executor thread: the thread that uses a connection runs it.
- Every connection is ended by `end_connection`, which closes the socket and lets `zbus` finish its
  own clean-up, for at most 500 ms. Dropped in another way, a connection that listened to a signal
  stays open until the process ends.
- The app's id is one value for the process (`set_app_id`, which the host calls). With it, every
  connection first tells the portal who the app is (`org.freedesktop.host.portal.Registry`, portal
  1.19.4 and later), so that the desktop knows a program by the same id however it was started. The
  portal takes the id only when the app's `.desktop` file, `<app id>.desktop`, is installed. Without
  an id, or when the portal refuses it, the portal's own guess stands.
- `async-io`'s reactor thread is one per process and does not end.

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
