# framebind-plugin-connectivity

The connectivity plugin for Framebind apps: whether the device is online, whether its network is
metered, and the network's kind (none, Wi-Fi, cellular, wired or other).

This crate is the Rust half of the plugin. `connectivity` asks once and answers through a
callback; `watch` returns a signal that is `None` until the first answer and then follows every
change while the scope it was made in lives.

## What it reports

- **Online** means the default network has internet and the system has validated it, so a
  network behind a captive portal reads offline.
- **Metered** is the platform's own flag: the network's data may cost the user.
- **A blocked network reads as no network.** On Android, a network the system blocks for the app
  (data saver, a background data restriction) reports offline, not metered, kind none, as
  `ConnectivityManager.getActiveNetwork` reads null for it.
- **A VPN reports the network beneath it.** On Android a network with several transports (a VPN
  over Wi-Fi) reports the first of Wi-Fi, cellular and wired it has; a network reported with the
  VPN transport alone is `NetworkKind::Other`.
- **Nothing leaves the app.** The request has no payload, and the reply and the change events
  carry only the three values of `Connectivity`: no network name, address or other identifier.
  The channel, `framebind.connectivity`, is not sensitive. Nothing is logged, on either side.

## Platform halves

The Android half is the Kotlin class `dev.framebind.plugin.connectivity.ConnectivityPlugin`,
published as `dev.framebind:plugin-connectivity`. It reads `ConnectivityManager` and, while the
Rust half listens, registers a default network callback.

The crate's API names no platform. On a platform other than Android the half is written in Rust,
and the app registers it with `AppConfig::platform_half`.

Where no half is registered, the Android host answers a call with `PluginError::Missing`: there
`connectivity` answers `Missing` and `watch` stays `None`. The Apple, Windows and Linux hosts
queue the call with nothing to answer it, so the callback of `connectivity` does not run there and
`watch` stays `None`. An app treats `Missing` and `None` as "not known", never as "offline".

### Writing a platform half in Rust

The module `platform` holds what such a half shares with every other: the method and event
numbers, the request reader, the writer of the reply and the event, and `ConnectivityEngine`, a
`PlatformHalf` over a `NetworkSource`. The half implements `NetworkSource` over its platform's
calls (`read`, `start` with a change callback, `stop`) and hands its calls and hooks to the
engine. The engine answers the last reported state while the app listens and reads once otherwise,
starts the source at the first listener and stops it at the last one's end or the host's close,
and sends an event only when the state changed. A source whose platform does not know the state
reports `None`: a call then answers `PluginError::Missing`, no event goes out, and the signal of
`watch` keeps its last value. `start` and `stop` run on the one control thread every half shares,
so they return promptly and wait for no I/O; a source that needs I/O does it on a thread of its
own and reports through the callback. The engine holds no lock while `start` or `stop` runs, so
a platform whose stop waits for a running callback does not deadlock.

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

   For the published artifact, `.module` names its `group:name` with no version; the version
   stays in the app module's own dependency line. For a module in the same Gradle build,
   `.module` names its Gradle path, `:plugin-connectivity`.

   The module's manifest declares `ACCESS_NETWORK_STATE`, which Android grants at install with
   no prompt, so the build refuses an app without the permission key.
4. The activity's `plugins` list holds `ConnectivityPlugin()`.

The Gradle plugin then checks that the plugin entry matches this crate, and its generated unit
test compares the channel, the message limit and the sensitive flag of `ConnectivityPlugin` with
this crate's `[package.metadata.framebind]`.

## Repository-only tests

The package leaves out `tests/public_api.rs`, which reads files from the rest of the Framebind
repository. It runs there.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
