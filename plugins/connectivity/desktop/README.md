# framebind-plugin-connectivity-desktop

The connectivity plugin's platform half for desktop systems: on Linux over the desktop portal's
`org.freedesktop.portal.NetworkMonitor`, on Windows over the network connectivity hint
(`GetNetworkConnectivityHint`). It answers the Rust half `framebind-plugin-connectivity`.

## Registering the half in a desktop app

The app's crate depends on `framebind-plugin-connectivity` and on this crate, and its `app!` line
registers one `ConnectivityHalf`, the same on Windows and Linux:

```rust,ignore
framebind_desktop::app!(|| {
    use framebind_desktop::AppConfig;
    use framebind_plugin_connectivity_desktop::ConnectivityHalf;
    AppConfig::new(root).platform_half(ConnectivityHalf::new())
});
```

The half needs no permission and no prompt. On other systems the crate builds, and its half answers
every call as with no half (`PluginError::Missing`).

## What the values mean

| Value | On Linux | On Windows |
| --- | --- | --- |
| `online` | The portal's connectivity is "full network" | The hint's level is "internet access" |
| `metered` | The portal's `metered` | The cost is fixed or variable, or the connection roams, is near its data limit or is over it |
| `kind` | `Other`, as the portal names no kind | The type of the interface that carries the default route: Wi-Fi, wired (Ethernet), cellular (mobile broadband), else `Other` |

- A captive portal reads offline on both, as on Android.
- No network is always `online` false, `metered` false and kind `None`: on Linux no default route,
  on Windows the levels "none", "local access" and "hidden".
- On Windows a VPN that carries the default route reads `Other`, where Android reads the network
  beneath it.

## When the state is "not known"

A call then answers `PluginError::Missing` and no event goes out, so the signal of an app's `watch`
keeps its last value. It never reads as offline.

- **Linux:** there is no session bus or no portal, the portal gives no answer within 2,000 ms, it
  refuses (a sandbox with no network permission), or its answer has a wrong type, a value out of its
  range or a contradiction (the full internet with no route). Version 1 of the portal's interface is
  not supported.
- **Windows:** Windows 10 before version 2004 (build 19041) has no connectivity hint, so every call
  answers `Missing` there. An app that registers the half still starts. Windows can also say that
  the level is unknown, for a short time after it started.

## When it runs

- **While the app listens** (`watch`), a call answers the last report, and an event goes out when
  the state differs from the last one sent.
  - On Linux one thread, `framebind-connectivity`, holds one connection to the session bus and asks
    the portal again at each of its `changed` signals. Both end with the last listener or the host's
    close. An answer that comes after the 2,000 ms is reported when it comes. When the portal leaves
    the bus the state is "not known" until a portal is there again. A watch does not start one in
    its place. Only a new listen or a call does. When the bus itself ends, the state stays "not
    known" until the next listen.
  - On Windows the system calls the half on threads of its own, at each change of the hint and of an
    IP route. The network's kind can change with no change of the hint, as when a cable goes into a
    laptop on Wi-Fi.
- **Otherwise** each call reads once, on Linux over a connection of its own that ends with the read.
- The half runs one call at a time.

## What leaves the app

On Linux the portal sees on the session bus that the app asked. Nothing else leaves the app, and
nothing is logged. The half reads no network name or address. On Windows the lookup of the default
route names a documentation address (192.0.2.1, 2001:db8::1) and sends no packet.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
