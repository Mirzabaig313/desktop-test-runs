# framebind-plugin-connectivity

The connectivity plugin for Framebind apps: whether the device is online, whether its network is
metered, and the network's kind (none, Wi-Fi, cellular, wired or other).

This crate is the Rust half of the plugin. `connectivity` asks once and answers through a callback.
`watch` returns a signal that is `None` until the first answer and then follows every change while
the scope it was made in lives.

## What it reports

- **Online** means that the default network has internet access. On Android, Linux and Windows the
  system has checked it, so a network behind a captive portal reads offline. Apple systems do not
  tell, so it reads online there.
- **Metered** is the platform's own flag: the network's data may cost the user.
- **A blocked network reads as no network.** On Android, a network the system blocks for the app
  (data saver, a background data restriction) reports offline, not metered, kind none.
- **A VPN** on Android reports the first of Wi-Fi, cellular and wired beneath it, and
  `NetworkKind::Other` when the system names none. The READMEs of the other halves say what it
  reports there.
- **Nothing leaves the app.** The request has no payload, and the reply and the change events carry
  only the three values of `Connectivity`: no network name, address or other identifier. Nothing is
  logged.

## Platform halves

| Platform | Half |
| --- | --- |
| Android | The Kotlin class `dev.framebind.plugin.connectivity.ConnectivityPlugin`, published as `dev.framebind:plugin-connectivity` |
| iPhone, Mac Catalyst, macOS | `framebind-plugin-connectivity-apple` |
| Windows, Linux | `framebind-plugin-connectivity-desktop` |

With no half registered, `connectivity` answers `PluginError::Missing` and `watch` stays `None`.
Treat `Missing` and `None` as "not known", never as "offline".

### Writing a platform half in Rust

Implement `platform::NetworkSource` over the platform's calls (`read`, `start` with a change
callback, `stop`) and forward every method of `PlatformHalf` to a `platform::ConnectivityEngine`
over it. The engine starts the source at the first listener, stops it at the end of the last one or
at the host's close, and sends an event only when the state changed. A source whose platform does
not know the state reports `None`.

`start` and `stop` run on the one control thread every half shares, so they must return promptly and
wait for no I/O. A source that needs I/O does it on a thread of its own and reports through the
callback.

## Registering the plugin in an Android app

1. The app's Rust crate that holds its views depends on `framebind-plugin-connectivity`.
2. The app module depends on the Kotlin half: the published artifact with
   `implementation("dev.framebind:plugin-connectivity:<version>")`, or the Gradle module
   `:plugin-connectivity` in the same build with `implementation(project(":plugin-connectivity"))`
   and `include` and `projectDir` in its settings.
3. `framebind-app.properties` names the plugin and the permission:

   ```properties
   plugin.framebind-plugin-connectivity.module = dev.framebind:plugin-connectivity
   plugin.framebind-plugin-connectivity.class = dev.framebind.plugin.connectivity.ConnectivityPlugin
   permission.android.permission.ACCESS_NETWORK_STATE = true
   ```

   For the published artifact, `.module` is its `group:name` with no version, which stays in the app
   module's own dependency line. For a module in the same Gradle build, `.module` is its Gradle
   path, `:plugin-connectivity`.

   The module's manifest declares `ACCESS_NETWORK_STATE`, which Android grants at install with no
   prompt. The build refuses an app without the permission key.
4. The activity's `plugins` list holds `ConnectivityPlugin()`.

The Gradle plugin then checks that the plugin entry matches this crate, and that both halves declare
the same channel, message limit and sensitive flag.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
