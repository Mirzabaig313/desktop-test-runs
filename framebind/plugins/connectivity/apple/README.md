# framebind-plugin-connectivity-apple

The connectivity plugin's platform half for Apple systems (iPhone, Mac Catalyst and macOS), in
Rust over Network framework's path monitor (`nw_path_monitor`). It is the twin of the Android
half, the Kotlin class `dev.framebind.plugin.connectivity.ConnectivityPlugin`, and answers the
Rust half `framebind-plugin-connectivity` on the same channel and wire.

## Registering the half in an Apple app

The app's crate depends on `framebind-plugin-connectivity` (the Rust half, which asks) and on this
crate, and its `app!` line registers one `ConnectivityHalf`:

```rust,ignore
framebind_apple::app!(|| {
    use framebind_apple::AppConfig;
    use framebind_plugin_connectivity_apple::ConnectivityHalf;
    AppConfig::new(root).platform_half(ConnectivityHalf::new())
});
```

The app links Network framework itself: a static library's own link line does not reach the
`swiftc` link of an Apple app. The crate's manifest names it:

```toml
[package.metadata.framebind.apple]
frameworks = ["Network"]
```

The half needs no permission, no entitlement and no prompt. Off Apple systems the crate builds, so
an app crate that registers the half compiles there; its half answers every call as with no half
(`PluginError::Missing`).

## What the values mean

| Value | On Apple systems |
| --- | --- |
| `online` | The system has a usable route. Apple has no flag for a validated network: a captive portal's Wi-Fi with a route reads online, where Android reads it offline. A network that only a connection attempt would bring up reads offline |
| `metered` | The path is expensive (a cellular network, say) or constrained (Low Data Mode) |
| `kind` | The first of Wi-Fi, cellular and wired that the path uses, else `Other` |

- Offline is always `online` false, `metered` false and kind `None`, as Android with no default
  network.
- A VPN's path reads the network beneath only when the system lists that network's interface on
  the path, and `Other` when it lists the VPN's alone. Which of the two it does is not verified.
- A path the system calls invalid, or whose status this crate does not know, is "not known": a
  call answers `PluginError::Missing` and no event goes out.

## When it runs

- While the app listens (`watch`), one path monitor runs. Each change sends an event when the
  state differs from the last one sent, and a call answers the last path. The monitor ends with
  the last listener or the host's close.
- Otherwise each call starts a monitor, waits at most 2,000 ms for its first path and ends it.
  With no path in that time the answer is `PluginError::Missing`: "not known", never "offline".
- The half runs one call at a time. Its callbacks run on one serial dispatch queue,
  `framebind-connectivity`, which it makes at the first monitor; it starts no thread.

## What leaves the app

Nothing. The half reads no network name, address or interface name, and its replies and events
carry only the three values. Nothing is logged.

## Tests

`cargo test -p framebind-plugin-connectivity-apple` runs the mapping and the half with a fake
monitor on every host, and on a Mac the real monitor's lifetimes, which need no network. The test
that reads the machine's own network is ignored by default:

```sh
cargo test -p framebind-plugin-connectivity-apple --test system_monitor -- --ignored --nocapture
```

## Repository-only tests

The package leaves out `tests/public_api.rs`, which reads files from the rest of the Framebind
repository. It runs there. The unit tests read `plugins/connectivity/wire-vectors.txt`, which is
beside the crate in the repository and not in the package.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
