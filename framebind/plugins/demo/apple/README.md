# framebind-plugin-demo-apple

The demo plugin's platform half for Apple systems (iPhone, Mac Catalyst and macOS): a small example
of a half written in Rust, as an outside author would write one. It is the twin of the Android half,
the Kotlin class `dev.framebind.plugin.demo.DemoPlugin`, and answers the Rust half
`framebind-plugin-demo` on the same channel. It is not published.

## Registering the half in an Apple app

```rust,ignore
framebind_apple::app!(|| {
    use framebind_apple::AppConfig;
    use framebind_plugin_demo_apple::DemoHalf;
    AppConfig::new(root).platform_half(DemoHalf::new())
});
```

The app links UserNotifications itself; the crate's manifest names it under
`[package.metadata.framebind.apple]`. Off Apple systems the crate builds, and its half answers every
call as with no half (`PluginError::Missing`).

## What the calls answer

| Call | On Apple systems |
| --- | --- |
| `device_info` | The hardware's identifier (`iPhone17,1`, `Mac16,12`), the OS version, and the bundle's `CFBundleShortVersionString`, empty with none |
| `access` | Whether the app may post notifications: `Denied` before the user was asked, `Blocked` after a refusal, `Granted` when authorized, also provisionally. `PluginError::Missing` in a program with no bundle identifier, or when the system does not answer within 2,000 ms |
| `request_access` | The same after the system's dialog, which shows the first time only. It waits for the user with no deadline and holds one of the half's four threads, also after a cancel |
| `fail`, `slow`, the tick | The shared engine's, the same on every platform |

Nothing leaves the app, and nothing is logged.

## Tests

`cargo test -p framebind-plugin-demo-apple` runs the half with a fake system on every host, and on a
Mac the kernel's and the process's values. No test asks UserNotifications anything: a test program
has no bundle.
