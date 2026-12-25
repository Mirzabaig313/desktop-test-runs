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
