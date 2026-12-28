# framebind-plugin-connectivity-apple

The connectivity plugin's platform half for Apple systems (iPhone, Mac Catalyst and macOS), over
Network framework's path monitor (`nw_path_monitor`). It answers the Rust half
`framebind-plugin-connectivity`.

## Registering the half in an Apple app

The app's crate depends on `framebind-plugin-connectivity` and on this crate, and its `app!` line
registers one `ConnectivityHalf`:

```rust,ignore
framebind_apple::app!(|| {
    use framebind_apple::AppConfig;
    use framebind_plugin_connectivity_apple::ConnectivityHalf;
    AppConfig::new(root).platform_half(ConnectivityHalf::new())
});
```

The app has to link Network framework itself. The crate's manifest names it:

```toml
[package.metadata.framebind.apple]
frameworks = ["Network"]
```

The half needs no permission, no entitlement and no prompt. On other systems the crate builds, and
its half answers every call as with no half (`PluginError::Missing`).

## What the values mean

| Value | On Apple systems |
| --- | --- |
| `online` | The system has a usable route. Apple has no flag for a validated network, so Wi-Fi behind a captive portal reads online, where Android reads it offline. A network that only a connection attempt would bring up reads offline |
| `metered` | The path is expensive (a cellular network, for example) or constrained (Low Data Mode) |
| `kind` | The first of Wi-Fi, cellular and wired that the path uses, else `Other` |

- Offline is always `online` false, `metered` false and kind `None`.
- A VPN reads as the network beneath it only when the system lists that network's interface on the
  path, and as `Other` when it lists the VPN's alone. Which of the two it does is not verified.
- A path the system calls invalid, or whose status this crate does not know, is "not known": a call
  answers `PluginError::Missing` and no event goes out.

## When it runs

- While the app listens (`watch`), one path monitor runs. An event goes out when the state differs
  from the last one sent, and a call answers the last path. The monitor ends with the last listener
  or the host's close.
- Otherwise each call starts a monitor, waits at most 2,000 ms for its first path and ends it. With
  no path in that time the answer is `PluginError::Missing`, which means "not known", never
  "offline".
- The half runs one call at a time and starts no thread. Its callbacks run on one serial dispatch
  queue.

## What leaves the app

Nothing. The half reads no network name, address or interface name, and nothing is logged.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
