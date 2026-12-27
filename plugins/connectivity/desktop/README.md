# framebind-plugin-connectivity-desktop

The connectivity plugin's platform half for desktop systems, in Rust: on Linux over the desktop
portal's `org.freedesktop.portal.NetworkMonitor`, on Windows over the network connectivity hint
(`GetNetworkConnectivityHint`). It is the twin of the Android half, the Kotlin class
`dev.framebind.plugin.connectivity.ConnectivityPlugin`, and answers the Rust half
`framebind-plugin-connectivity` on the same channel and wire.

## Registering the half in a desktop app

The app's crate depends on `framebind-plugin-connectivity` (the Rust half, which asks) and on this
crate, and its `app!` line registers one `ConnectivityHalf`, the same on Windows and Linux:

```rust,ignore
framebind_desktop::app!(|| {
    use framebind_desktop::AppConfig;
    use framebind_plugin_connectivity_desktop::ConnectivityHalf;
    AppConfig::new(root).platform_half(ConnectivityHalf::new())
});
```

The half needs no permission and no prompt. On other systems the crate builds, and its half
answers every call as with no half (`PluginError::Missing`).

## What the values mean

| Value | On Linux | On Windows |
| --- | --- | --- |
| `online` | the portal's connectivity is "full network" | the hint's level is "internet access" |
| `metered` | the portal's `metered` | the cost is fixed or variable, or the connection roams, is near its data limit or is over it |
| `kind` | `Other`: the portal names no kind | the type of the interface that carries the default route: Wi-Fi, wired (Ethernet), cellular (mobile broadband), else `Other` |

- A captive portal reads offline on both, as on Android.
- No network is always `online` false, `metered` false and kind `None`: on Linux no default route,
  on Windows the levels "none", "local access" and "hidden".
- On Windows a VPN that carries the default route reads `Other`, where Android reads the network
  beneath it.

## When the state is "not known"

A call then answers `PluginError::Missing` and no event goes out, so the signal of an app's `watch`
keeps its last value. It never reads as offline.

- **Linux:** there is no session bus or no portal, the portal gives no answer within 2,000 ms, it
  refuses (a sandbox with no network permission), or its answer has a wrong type, a value out of
  its range or a contradiction (the full internet with no route). A portal of the interface's
  version 1 is not read.
- **Windows:** Windows 10 before version 2004 (build 19041) has no connectivity hint: every call
  answers `Missing` there, for the reason `limit=connectivity_hint`. The half looks the functions
  up at run time, so an app that registers it starts there. Windows can also say that the level is
  unknown, for a short time after it started.

## When it runs

- **While the app listens** (`watch`), a call answers the last report, and a change sends an event
  when the state differs from the last one sent.
  - On Linux one thread, `framebind-connectivity`, holds one connection to the session bus and
    asks the portal again at each of its `changed` signals. Both end with the last listener or the
    host's close; a listen that follows at once takes the thread over. An answer that comes after
    the 2,000 ms is reported when it comes. When the portal leaves the bus the state is "not known"
    until a portal is on the bus again: a watch does not start one in its place, only a new listen
    or a call does. When the bus itself ends, the state stays "not known" until the next listen.
  - On Windows the system calls the half on threads of its own, at each change of the hint
    (`NotifyNetworkConnectivityHintChange`) and of an IP route (`NotifyRouteChange2`), since the
    network's kind can change with no change of the hint: a cable into a laptop on Wi-Fi. The half
    reads both anew at each call.
- **Otherwise** each call reads once: on Linux over a connection of its own that ends with the
  read, on Windows with one system call and two table reads.
- The half runs one call at a time. On Linux `zbus` starts no executor thread; `async-io`'s reactor
  thread is one per process, which the Linux host starts too.

## What leaves the app

Nothing. On Linux the portal sees on the session bus that the app asked. The half reads no network
name or address, and its replies and events carry only the three values. On Windows the lookup of
the default route names a documentation address (192.0.2.1, 2001:db8::1) and sends no packet.
Nothing is logged.

## Tests

`cargo test -p framebind-plugin-connectivity-desktop` runs the mappings and Windows' source over a
fake system on every host, and on Linux the half against a bus that never answers. The tests that
serve a portal need `dbus-daemon` and `setpriv` (util-linux) and are ignored by default, and so are
the ones that read a real machine's network:

```sh
# Linux, with a portal the tests serve on a private bus.
cargo test -p framebind-plugin-connectivity-desktop --lib -- --include-ignored
# Windows 10 version 2004 or later: the system's own hint, its registration and its stop.
cargo test -p framebind-plugin-connectivity-desktop --lib -- --include-ignored
# The machine's own network, on Windows or in a Linux desktop session; prints the three values.
cargo test -p framebind-plugin-connectivity-desktop --test system_network -- --ignored --nocapture
```

## Repository-only tests

The package leaves out `tests/public_api.rs`, which reads files from the rest of the Framebind
repository. It runs there. The unit tests read `plugins/connectivity/wire-vectors.txt`, which is
beside the crate in the repository and not in the package; on Linux they also include
`crates/framebind-portal/tests/fixture/mod.rs`, the private bus they share with the other halves.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
