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

The crate's API names no platform. The Android host answers a call on a channel with no
registered half with `PluginError::Missing`: there `connectivity` answers `Missing` and `watch`
stays `None`. The Apple and desktop hosts of 0.1.0 carry no half of this plugin. The Apple and
Linux hosts queue such a call with nothing to answer it, so the callback of `connectivity` does
not run there and `watch` stays `None`. The Windows host starts no app: its `run` opens no
window. An app treats `Missing` and `None` as "not known", never as "offline".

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
