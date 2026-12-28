# framebind-plugin-demo-desktop

The demo plugin's platform half for Windows and Linux: a small example of a half written in Rust. It
answers the Rust half `framebind-plugin-demo`. It is not published.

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
| `device_info`, the model | `/sys/class/dmi/id/product_name`. Most arm64 boards have none | The registry's `SystemProductName` |
| `device_info`, the OS version | `VERSION_ID` of `/etc/os-release`, or of `/usr/lib/os-release` when the first cannot be read. A rolling distribution has none | The registry's `DisplayVersion` (`24H2`). None before version 20H2 |
| `device_info`, the app's version | As given to `DemoHalf::new` | The same |
| `access`, `request_access` | `Granted`, with no dialog: there is no permission for posting notifications | The same |
| `fail`, `slow`, the tick | The shared engine's, the same on every platform | The same |

A value the system does not have is empty. Each is cut to 256 bytes at a character boundary. At most
64 KiB of a Linux file is read, and a registry text of over 511 UTF-16 units counts as not there.

Nothing leaves the app, and nothing is logged.
