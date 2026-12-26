# framebind-plugin-demo-desktop

The demo plugin's platform half for desktop systems (Windows and Linux): a small example of a half
written in Rust, as an outside author would write one. It is the twin of the Android half, the
Kotlin class `dev.framebind.plugin.demo.DemoPlugin`, and answers the Rust half
`framebind-plugin-demo` on the same channel. It is not published.

## Registering the half in a desktop app

The line is the same on Windows and Linux. The app gives its own version, which no desktop system
keeps:

```rust,ignore
framebind_desktop::app!(|| {
    use framebind_desktop::AppConfig;
    use framebind_plugin_demo_desktop::DemoHalf;
    AppConfig::new(root).platform_half(DemoHalf::new(env!("CARGO_PKG_VERSION")))
});
```

On other systems the crate builds, and its half answers every call as with no half
(`PluginError::Missing`).

## What the calls answer

| Call | On Linux | On Windows |
| --- | --- | --- |
| `device_info`, the model | `/sys/class/dmi/id/product_name`; most arm64 boards have none | the registry's `SystemProductName` |
| `device_info`, the OS version | `VERSION_ID` of `/etc/os-release`, or of `/usr/lib/os-release` where the first is not there; a rolling distribution has none | the registry's `DisplayVersion` (`24H2`); none before version 20H2 |
| `device_info`, the app's version | as given to `DemoHalf::new` | the same |
| `access`, `request_access` | `Granted`, with no dialog: there is no permission for posting notifications | the same |
| `fail`, `slow`, the tick | the shared engine's, the same on every platform | the same |

A value the system does not have is empty. Each is cut to 256 bytes at a character boundary. At most
64 KiB of a Linux file is read, and a registry text of over 511 UTF-16 units counts as not there.

Nothing leaves the app, and nothing is logged.

## Tests

`cargo test -p framebind-plugin-demo-desktop` runs the half with a fake system, the reading of
Linux's files and Windows' values over a fake registry on every host. The registry of a real machine
is read by tests that are ignored by default. Run them on Windows:

```sh
cargo test -p framebind-plugin-demo-desktop --lib -- --include-ignored
```
