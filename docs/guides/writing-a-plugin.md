# Writing a plugin

A plugin gives the app a platform feature it does not have: a platform half that talks to the system, and a Rust crate that gives screens a typed API over it. The worked example is a battery plugin (read the charge level, and hear when it changes).

You need [Building an app](building-an-app.md) (signals, scopes, calling a plugin from a screen) and enough Kotlin to read [`DemoPlugin.kt`](../../plugins/demo/android/src/main/java/dev/framebind/plugin/demo/DemoPlugin.kt). The item docs are in `cargo doc` under `framebind_core::plugin`; how the channel works inside is in [`architecture.md`](../architecture.md).

## 1. What a plugin is, and when to write one

A plugin is a named **channel** between Rust and the platform, with two halves:

- the **platform half**: on Android a Kotlin class that implements `dev.framebind.host.plugin.Plugin`, in its own Gradle module, listed in the app's `HostActivity.plugins`; on other systems a type written in Rust (section 4);
- the **Rust half**: a small crate whose public functions encode requests, decode replies and check them, so screens never touch bytes.

Write one when the app needs something only the platform can do: sensors, system services, permissions, the camera, biometrics. Do not write one for work Rust can do itself (parsing, crypto, layout), or for text input and the clipboard, which the host handles.

Read these beside the guide:

- [`plugins/demo`](../../plugins/demo): channel `framebind.demo`, four methods and one event; method 4 asks for a permission (section 10).
- [`plugins/live-update`](../../plugins/live-update): permissions, a sensitive channel, an answer delayed with `PluginHost.schedule`, and updates while the app is in the background through a `UiSender` (see the docs of its `lib.rs`).
- [`plugins/https`](../../plugins/https): a blocking call from a worker thread with a `CancelToken`, a reply read as hostile input and fuzzed, and halves for Android, Apple systems, Linux and Windows.

## 2. The channel model

| Concept | What it is |
| --- | --- |
| `Channel` | A name, whether it carries secrets (`Channel::secret` or `Channel::plain`) and a message limit. Declare it once, as a `const` in the Rust crate. The Kotlin class's `channel` is the same string. |
| method | A `u32` you define. A **call** sends a method and a payload, and the platform answers it once. |
| event | A `u32` you define. The platform **emits** events while Rust **listens**. |
| payload | Bytes, written and read with the plugin codec (`Writer` and `Reader` in Rust, `MessageWriter` and `MessageReader` in Kotlin). |
| cancel | Rust drops interest in a call. The platform is told (`onCancel`) and the reply is discarded. |

**Your channel name** is your own namespace, such as `com.example.battery`: at least two parts of lower-case letters, digits, `_` or `-` joined by dots, at most 128 characters. Names that start `framebind.` belong to the framework's own `framebind-*` crates, and the Android build refuses them elsewhere.

### Choose first: plain or secret

`Channel::secret(name)` is for a channel that ever carries a password, a key, a token, or a user's own text or files, in either direction. `Channel::plain(name)` is for the rest. There is no default, in Rust or in Kotlin (`Plugin.sensitive`), because a wrong choice that both halves share shows no error:

- **Plain, but it carries a secret:** calls and replies are not wiped (events always are). The secret stays in memory after use: in the Kotlin arrays, and in Rust's freed memory where the app turned `zero_on_free` off, or a test or tool runs without `app!`.
- **Secret, but it carries none:** each message costs one pass of zeros, and its `Debug` output has no length.

When in doubt, take `Channel::secret`.

### Calls from the UI thread

```rust
pub const CHANNEL: Channel = Channel::plain("com.example.battery").max_message(64);

let handle: CallHandle = CHANNEL.call(METHOD, payload_bytes, move |result| { /* UI thread */ });
```

- `call` runs on the UI thread, inside the runtime (a build, a handler, `App::update`). The callback runs once, on the UI thread, when the app delivers plugin work (each frame does).
- The call **belongs to a scope**: made in a build, to that view's; made in a handler, to the one the handler was registered in. When the scope ends, the call is cancelled and the callback never runs. `handle.cancel()` does the same earlier.
- Every failure arrives through the callback, never as a return of `call`.
- A call made before the host connected (in the root's first build) is held and sent then. With no native side at all, as in a test without a fake, the first delivery answers it `PluginError::Missing`. At most 256 calls are held (`MAX_HELD_CALLS`).
- `CHANNEL.call_signal(method, payload)` gives the result as a signal, `None` while pending.

### Calls from other threads

`CHANNEL.blocking()` (on the UI thread) returns a `BlockingChannel`, which is `Send + Sync + Clone`. Its `call(method, payload, timeout)` parks the calling thread until the reply, the timeout (`PluginError::TimedOut`) or shutdown. Never call it on the UI thread. It is never held: with no native side it fails at once with `Missing`.

A `CancelToken` ends a session's blocking calls from any thread, the UI thread included:

- Make one per session and pass it to `call_with(method, payload, timeout, &token)`. Call `cancel()` on sign-out or lock. A cancelled token stays cancelled.
- After `cancel()` returns, every waiting call of the token fails `Cancelled`, and a later one fails at once with nothing sent and its payload wiped. A call already answered keeps its answer.
- `cancel()` waits for no parked caller and no network, so it is safe on the UI thread.
- A token serves one `App`, the first it is used on. On another live one a call fails `Cancelled` in release builds and panics in debug builds.
- A native side must not use the token inside `NativeSide::send`: the token's lock is held across it.

```rust
use std::time::Duration;
use framebind_core::plugin::{CancelToken, PluginError};

// On the UI thread, when the session starts.
let token = CancelToken::new();
let api = CHANNEL.blocking();
let worker_token = token.clone();
std::thread::spawn(move || {
    match api.call_with(METHOD, request, Duration::from_secs(30), &worker_token) {
        Ok(reply) => { /* decode and hand the result to the UI thread */ }
        Err(PluginError::Cancelled) => { /* the session ended: stop */ }
        Err(other) => { /* report it */ }
    }
});

// On the UI thread, on sign-out or lock.
token.cancel();
```

### Events

```rust
CHANNEL.listen(move |event: u32, payload: &[u8]| { /* UI thread */ });
```

The listener lives as long as the calling scope, or until `stop()` on the returned `ListenHandle` (dropping the handle stops nothing). The first listener on a channel tells the platform (`onListen`), and the last one leaving tells it again (`onUnlisten`). A listener hears only events that arrive after it started. Listen in a build: a handler that listens on each tap adds a listener each time.

The UI thread holds at most 1,024 undelivered events (`MAX_PENDING_EVENTS`). Past that the oldest is dropped and the log gets one warning.

### Messages: the codec

A message is a sequence of values with no field names. Both sides must read exactly what the other wrote, in order.

| Rust `Writer` / `Reader` | Kotlin `MessageWriter` / `MessageReader` | Bytes |
| --- | --- | --- |
| `u8` | `u8(Int)` / `u8(): Int` | 1 |
| `u32` | `u32(Long)` / `u32(): Long` | 4, little-endian |
| `u64`, `i64` | `u64(Long)`, `i64(Long)` | 8, little-endian |
| `f64` | `f64(Double)` | 8 |
| `bool` | `bool(Boolean)` | 1 byte, 0 or 1 |
| `bytes` | `bytes(ByteArray)` | `u32` length, then the bytes |
| `str` | `str(String)` | `u32` length, then UTF-8 |
| `list_len` | `listLen` | `u32` count; the reader refuses one the remaining bytes cannot hold |
| `some()`, `none()` / `option()` | `some()`, `none()` / `option()` | 1-byte tag, then the value when present |

Writes chain (`w.u8(percent).bool(charging);` then `w.finish()`). Rust reads return `Result<_, DecodeError>`; Kotlin's throw `DecodeException`. **Always end a read with `finish()`**, which fails when bytes are left over. The layout is fixed by [`plugins/codec-vectors.txt`](../../plugins/codec-vectors.txt), which both codecs' tests read.

### Sensitive payloads and wiping

- **Rust,** on `Channel::secret`: every Rust buffer that held a payload is wiped once delivered or dropped. A reply is a `Payload` that wipes itself when dropped, and so does each clone. `into_vec` gives a `Zeroizing<Vec<u8>>`; a copy you make from it is yours to wipe. Build outgoing secrets with `Writer::sensitive()`.
- **Kotlin,** with `sensitive = true`: the bridge zero-fills each call's payload after use (a main-thread plugin's when `onCall` returns, a background one's when the call is answered; on a cancel at once, or after a running `onCall` returns) and each reply array once Rust copied it. An array given to `emit` is zero-filled for every plugin. Wipe your own copies. Build a large reply read from a stream with `ReplyArray`, which wipes the arrays it outgrows.

**When the two flags disagree,** every call fails with `PluginError::BadMessage` and the payload never reaches the platform half. The app's generated unit test compares the Kotlin `SENSITIVE` with the crate's `Cargo.toml`, not with the Rust `Channel`, so check that one yourself. A channel Rust only listens on shows no mismatch, but every event is wiped on both sides anyway; what your listener copies is yours to wipe.

### Size limits

The default is 1 MiB each way (`Channel::max_message`, `Plugin.maxMessage`). Set the smallest that fits, the same on both sides. The crate's own unit test ties the Rust `Channel` to its `Cargo.toml` table (`framebind_test::plugin::assert_channel_contract`), and the app's generated test ties the Kotlin constants to it; without both, the sides can disagree unnoticed. Past the limit:

| What | Sent by Rust | Sent by Kotlin |
| --- | --- | --- |
| A call's payload | Not sent; the callback gets `TooLarge` | Answered "too large" without reaching `onCall` |
| A reply | Becomes `TooLarge` | Not sent; the call is answered "too large" |
| An event | Dropped | Dropped by `emit` |

### Replies and errors

A `PluginCall` takes one answer; later ones are ignored.

| Kotlin | Rust receives |
| --- | --- |
| `call.reply(bytes)` | `Ok(Payload)` |
| `call.error(code, message)` | `PluginError::Plugin { code, message }`; the message is cut to 256 characters and must never hold a secret or a payload |
| `call.unknownMethod()` | `PluginError::UnknownMethod` |
| `call.badMessage()` | `PluginError::BadMessage` |
| `onCall` throws | `PluginError::Plugin` with code -1 and the exception's class name |

The framework adds `Missing` (no half for the channel), `TooLarge`, `HostGone` (the activity was destroyed with the call pending, or sending failed), `Busy` (a queue was full, so the call never reached the plugin; a later one may), `TimedOut` and `Cancelled` (blocking calls). The queue bounds are 4,096 pending calls in all, and 1,024 calls or 16 MiB of payload waiting for one plugin. Your Rust half adds `BadMessage` for a reply that does not decode.

## 3. The Kotlin side

The interface, with its threading rules in full, is [`Plugin.kt`](../../android/host/src/main/java/dev/framebind/host/plugin/Plugin.kt).

| Member | Meaning |
| --- | --- |
| `channel: String` | The channel name. |
| `runsOnMain` (default `true`) | Hooks run on the main thread, or on background threads (section 6). |
| `concurrency` (default `1`) | How many calls of a background plugin run at once. At 1 they run in arrival order. |
| `maxMessage` (default `1 shl 20`) | The message limit, equal to Rust's. |
| `sensitive` (no default) | `true` for `Channel::secret`. |
| `onAttach(host)` | First. Keep `host`. |
| `onCall(call)` | One call. Answer it once, now or later, from any thread. |
| `onCancel(callId)` | Stop that call's work if you can. It may name a call you never saw or already answered. |
| `onListen()`, `onUnlisten()` | Rust's first listener came, its last one left. Emit only in between. |
| `onForeground(foreground)` | The activity started or stopped. |
| `onUnrun(call)` | At shutdown: this call waited for a thread and never runs. Override it if something must still happen, such as taking text off the screen. |
| `onDetach()` | Last. Stop all your work and release what `onListen` took (a final `onUnlisten` may not come). |

**The three constants.** Declare `const val CHANNEL: String`, `const val MAX_MESSAGE_BYTES: Int` and `const val SENSITIVE: Boolean` in the `companion object`, and set `channel`, `maxMessage` and `sensitive` from them. The app's generated unit test reads the constants off the class and compares them with the crate's `channel`, `max-message` and `sensitive`; a missing one fails it. Test that the members equal the constants.

`PluginCall` has `id`, `method`, `payload`, `sensitive`, `isCancelled` and the four answers. Its `toString` never prints the payload.

`PluginHost` has:

- `activity` (main thread only, never after `onDetach`);
- `emit(event, payload)`: any thread; false when nobody listens, after detach or over the limit. The array is zero-filled either way, so pass a copy of one you still need;
- `requestPermission`, `permissionState`, `requestPermissionState` (section 10) and `startForResult`. Use these, not the activity's own: request codes 0x7000 to 0xFFFF belong to the bridge;
- `schedule(delayMs) { }`: runs a block once on `plugin-control`, for a deadline the plugin cannot bound itself. `cancel(false)` on the returned `Future` drops it. At most 1,024 wait per plugin; past that it throws `RejectedExecutionException`.

**Registration.** The app lists its plugins in its `HostActivity` subclass:

```kotlin
override val plugins = listOf(DemoPlugin(), BatteryPlugin())
```

**The permission list.** A plugin's manifest is merged into the app's. The app module applies the Gradle plugin `dev.framebind.app`, which reads the app's `framebind-app.properties` ([the gallery's](../../android/gallery/framebind-app.properties) is an example). Each permission the app may request is a line `permission.<full name> = true`, such as `permission.android.permission.CAMERA = true`. The build fails and names every permission of the merged manifest that has no line. A plugin adds the permission to its own manifest, and the app's developer adds the line only when they accept it.

## 4. The Rust wrapper crate

The pattern of `plugins/demo/rust/src/lib.rs`:

1. One `pub const CHANNEL: Channel`.
2. `const`s for the method and event numbers.
3. One public function per method, with a typed callback `impl FnOnce(Result<T, PluginError>) + 'static`, returning the `CallHandle`.
4. One `on_<event>` function per event, taking `impl FnMut(T) + 'static`, which skips events that do not decode.
5. Decoders that check lengths, ranges, UTF-8 and trailing bytes. A reply that fails is `PluginError::BadMessage`.
6. Docs on each function: wire format, limits, thread, and that it panics outside the runtime.
7. Tests with `TestNative` (section 8).

The crate needs `framebind-core`, plus a font or `framebind-test` for its tests, and can start with `#![forbid(unsafe_code)]`.

### A platform half written in Rust

Where the platform can be reached from Rust (an NDK or C API, a Rust library, Apple's frameworks through `objc2`), the platform half may be a type that implements `framebind_core::plugin::PlatformHalf`, in place of a Kotlin class. Apple systems, Linux and Windows take only this kind.

```rust
use framebind_core::plugin::{Channel, HalfCall, PlatformHalf, PluginError};

/// The channel the plugin's Rust half declares (its name, flag and limit).
pub const CHANNEL: Channel = Channel::plain("com.example.echo").max_message(1024);

pub struct EchoHalf;

impl PlatformHalf for EchoHalf {
    fn channel(&self) -> Channel {
        CHANNEL
    }

    fn call(&self, call: HalfCall) {
        match call.method() {
            0 => {
                let echo = call.payload().to_vec();
                call.reply(Ok(echo));
            }
            _ => call.reply(Err(PluginError::UnknownMethod)),
        }
    }
}
```

The app adds one line: `AppConfig::new(root).platform_half(EchoHalf)`.

- **Threads.** `call` runs on the half's own threads, at most `concurrency()` at once (1 by default, at most 8). It may block, or keep the reply (`HalfCall::into_reply`) and answer later with `HalfReply::send`. `cancel`, `listen`, `unlisten`, `unrun` and `close` share one control thread across all halves, so they must only signal and return.
- **What the host checks first.** An oversized call, a wrong sensitive flag or a full queue (1,024 calls or 16 MiB) is refused without reaching the half. A `call` that panics, or a reply dropped unanswered, answers `PluginError::Plugin` with code -1. Write error messages as fixed sentences.
- **Cancel.** A call cancelled while it waits never reaches the half. Once it runs, check `HalfCall::is_cancelled` in long work.
- **Sensitive payloads.** The payload is wiped when the `HalfCall` drops or answers. `take_payload` hands it out in a `Zeroizing<Vec<u8>>`. A copy you make is yours to wipe.
- **Registration.** At most 32 halves per app, one per channel name. The host refuses the rest at start with a fixed log line (`plugin_half_refused=...`), and their channels answer as if there were no half.
- **Close.** When the host goes, running calls get `cancel`, waiting ones get `unrun`, then `close` runs once. Override `unrun` if your half takes something off the screen, so that an app that locks and quits leaves no text behind: what a half shows outside the app's window has to be gone before `close` returns. On Windows, Linux and the Mac the host waits at most 500 ms for all halves' `close` together. Android, the iPhone and Mac Catalyst wait for nothing. No `close` runs in a process that is killed or ended by a signal.
- **Tests.** `framebind_test::plugin::half::HalfDriver` runs a half with no app (see `plugins/connectivity/rust/src/platform/tests.rs`). Share one `const CHANNEL` between the two Rust halves.

For halves on several systems, the demo keeps the wire and the decisions in the `platform` module of [its Rust crate](../../plugins/demo/rust/src/platform), and each system's crate holds only the platform calls.

## 5. Worked example: a battery plugin

Channel `com.example.battery`:

- method 1, `level`: no payload; replies `u8 percent (0..=100), bool charging`;
- event 1, level changed: `u8 percent`, each time the whole percent changes, while listened to.

No Android permission is needed.

The example is written to sit inside the framework's repository, with its package `dev.framebind.plugin.battery` and `path` dependencies. **In your own plugin** use your own Kotlin package, channel and crate name (not `framebind-*`, not `framebind.*`), depend on the crates by version, and on `dev.framebind:host` instead of `project(":host")`. A plugin outside the framework's repository has not been tried.

### 5.1 Files

```
plugins/battery/
  rust/
    Cargo.toml
    src/lib.rs
  android/
    build.gradle.kts
    src/main/AndroidManifest.xml
    src/main/java/dev/framebind/plugin/battery/BatteryPlugin.kt
```

### 5.2 The Rust half

`plugins/battery/rust/Cargo.toml`:

```toml
[package]
name = "plugin-battery"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
publish.workspace = true
license.workspace = true

# What the Android build reads. The values are those of
# `Channel::plain("com.example.battery").max_message(64)` and of the Kotlin companion constants.
# Outside the framework, the channel must not start `framebind.`.
[package.metadata.framebind]
kind = "plugin"
channel = "com.example.battery"
sensitive = false
max-message = 64

# The Kotlin half is `plugins/battery/android`.
[dependencies]
framebind-core = { path = "../../../crates/framebind-core" }

[dev-dependencies]
# Tests build an `App`, whose text painter needs a font.
framebind-text = { path = "../../../crates/framebind-text" }
```

`plugins/battery/rust/src/lib.rs` (not compiled here; modelled on `plugins/demo/rust`):

```rust
#![forbid(unsafe_code)]
//! The battery plugin's Rust half: a typed API over the `com.example.battery` channel. Its native
//! half is the Kotlin class `dev.framebind.plugin.battery.BatteryPlugin`.
//!
//! Method 1 ([`level`]): no payload; replies `u8 percent (0..=100), bool charging`.
//! Event 1 ([`on_level`]): `u8 percent`, each time it changes, while listened to.

use framebind_core::plugin::{CallHandle, Channel, Payload, PluginError, Reader};

/// The channel, plain: a charge level is no secret. The Kotlin `BatteryPlugin.CHANNEL` is the same
/// string, its `MAX_MESSAGE_BYTES` the same limit and its `SENSITIVE` false.
pub const CHANNEL: Channel = Channel::plain("com.example.battery").max_message(64);

const LEVEL: u32 = 1;
const LEVEL_CHANGED: u32 = 1;

/// What [`level`] answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    /// Charge, 0..=100.
    pub percent: u8,
    /// Whether a charger is connected and charging.
    pub charging: bool,
}

/// Method 1: the battery's charge now. A reply that does not decode, or a percent over 100,
/// is [`PluginError::BadMessage`]. UI thread, inside the runtime; the call belongs to the
/// calling scope (it is cancelled when that scope ends).
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as [`Channel::call`] does.
pub fn level(on_reply: impl FnOnce(Result<Battery, PluginError>) + 'static) -> CallHandle {
    CHANNEL.call(LEVEL, Vec::new(), move |r| on_reply(r.and_then(|p| decode(&p))))
}

/// Event 1: `f(percent)` each time the charge changes, for as long as the calling scope
/// lives. An event that does not decode is skipped.
///
/// # Panics
///
/// Outside [`Runtime::enter`](framebind_core::Runtime::enter), as [`Channel::listen`] does.
pub fn on_level(mut f: impl FnMut(u8) + 'static) {
    CHANNEL.listen(move |event, payload| {
        if event != LEVEL_CHANGED {
            return;
        }
        let mut r = Reader::new(payload);
        if let Ok(percent) = r.u8()
            && percent <= 100
            && r.finish().is_ok()
        {
            f(percent);
        }
    });
}

fn decode(payload: &Payload) -> Result<Battery, PluginError> {
    let mut r = Reader::new(payload);
    let percent = r.u8().map_err(|_| PluginError::BadMessage)?;
    let charging = r.bool().map_err(|_| PluginError::BadMessage)?;
    r.finish().map_err(|_| PluginError::BadMessage)?;
    if percent > 100 {
        return Err(PluginError::BadMessage);
    }
    Ok(Battery { percent, charging })
}

#[cfg(test)]
mod tests; // section 8
```

### 5.3 The Kotlin half

`BatteryPlugin.kt` below is compiled and tested. `build.gradle.kts` and the manifest are not: they are modelled on the demo's.

`plugins/battery/android/build.gradle.kts`:

```kotlin
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

// The battery plugin's native half (package dev.framebind.plugin.battery, channel "com.example.battery"); its Rust
// half is the `plugin-battery` crate beside it.
plugins {
    id("com.android.library")
}

android {
    namespace = "dev.framebind.plugin.battery"
    compileSdk = 36

    defaultConfig {
        minSdk = 30
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
    }
}

dependencies {
    // Plugin, PluginCall, PluginHost and the message codec.
    api(project(":host"))
}
```

`plugins/battery/android/src/main/AndroidManifest.xml`:

```xml
<?xml version="1.0" encoding="utf-8"?>
<!-- The battery plugin needs no permission and declares no component. -->
<manifest />
```

`plugins/battery/android/src/main/java/dev/framebind/plugin/battery/BatteryPlugin.kt`:

```kotlin
package dev.framebind.plugin.battery

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.BatteryManager
import android.os.Build
import dev.framebind.host.plugin.MessageWriter
import dev.framebind.host.plugin.Plugin
import dev.framebind.host.plugin.PluginCall
import dev.framebind.host.plugin.PluginHost

/**
 * The battery plugin's native half, on channel `com.example.battery`; its Rust half is the
 * `plugin-battery` crate, which documents the method and the event. Everything runs on the
 * main thread (the battery broadcast is delivered there too), so nothing needs locking.
 */
class BatteryPlugin : Plugin {
    override val channel = CHANNEL
    override val runsOnMain = true
    override val maxMessage = MAX_MESSAGE_BYTES
    override val sensitive = SENSITIVE

    private var host: PluginHost? = null
    private var receiver: BroadcastReceiver? = null

    /** The last percent emitted, so only changes are sent; -1 before the first. */
    private var lastPercent = -1

    override fun onAttach(host: PluginHost) {
        this.host = host
    }

    override fun onDetach() {
        stopWatching()
        host = null
    }

    override fun onCall(call: PluginCall) {
        when (call.method) {
            METHOD_LEVEL -> level(call)
            else -> call.unknownMethod()
        }
    }

    override fun onListen() = startWatching()

    override fun onUnlisten() = stopWatching()

    private fun level(call: PluginCall) {
        if (call.payload.isNotEmpty()) return call.badMessage()
        val activity = host?.activity ?: return call.error(1, "detached")
        val battery = activity.getSystemService(BatteryManager::class.java)
            ?: return call.error(2, "no battery service")
        val percent = battery.getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY)
        if (percent !in 0..100) return call.error(3, "level unknown")
        call.reply(MessageWriter().u8(percent).bool(battery.isCharging).finish())
    }

    private fun startWatching() {
        val activity = host?.activity ?: return
        stopWatching()
        lastPercent = -1
        val r = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                val level = intent.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
                val scale = intent.getIntExtra(BatteryManager.EXTRA_SCALE, -1)
                if (level < 0 || scale <= 0) return
                val percent = (level * 100 / scale).coerceIn(0, 100)
                if (percent == lastPercent) return
                lastPercent = percent
                host?.emit(EVENT_LEVEL_CHANGED, MessageWriter().u8(percent).finish())
            }
        }
        val filter = IntentFilter(Intent.ACTION_BATTERY_CHANGED)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            activity.registerReceiver(r, filter, Context.RECEIVER_NOT_EXPORTED)
        } else {
            activity.registerReceiver(r, filter)
        }
        receiver = r
    }

    private fun stopWatching() {
        val r = receiver ?: return
        receiver = null
        host?.activity?.unregisterReceiver(r)
    }

    companion object {
        /** The channel, the Rust `CHANNEL`'s; the app's generated unit test reads this constant. */
        const val CHANNEL = "com.example.battery"

        /** The Rust `Channel::max_message`. */
        const val MAX_MESSAGE_BYTES = 64

        /** The Rust half makes the channel with `Channel::plain`: it carries no secret. */
        const val SENSITIVE = false

        private const val METHOD_LEVEL = 1
        private const val EVENT_LEVEL_CHANGED = 1
    }
}
```

`ACTION_BATTERY_CHANGED` is a sticky broadcast, so the first event arrives right after Rust starts listening. A test compares this block with the file in `plugins/demo/android/src/test/`. The level and the broadcast reach Android services, so only a device runs them.

### 5.4 Register both halves

**With `framebind add`.** Put the two halves in one folder with a `framebind-plugin.properties` that has these four keys and no other:

```properties
plugin.crate = plugin-battery
plugin.rust = rust
plugin.android = android
plugin.class = com.example.battery.BatteryPlugin
```

In an app with an Android half, `framebind add --plugin <folder>` adds the crate to the app's views crate, the module to Gradle, the entries to `framebind-app.properties` and the class to `FramebindPlugins.kt`. It writes no permission key.

**By hand,** as in the framework's own repository:

1. `Cargo.toml` of the workspace: add `"plugins/battery/rust"` to `members`.
2. The app's views crate: `plugin-battery = { path = "../../plugins/battery/rust" }` under `[dependencies]`.
3. `android/settings.gradle.kts`:

   ```kotlin
   include(":plugin-battery")
   project(":plugin-battery").projectDir = file("../plugins/battery/android")
   ```

4. `android/gallery/build.gradle.kts`, in `dependencies`: `implementation(project(":plugin-battery"))`.
5. `MainActivity`: `override val plugins = listOf(DemoPlugin(), BatteryPlugin())`, with its import.
6. The app's `framebind-app.properties`: the module and class. The middle part of the key is the crate's package name, and the build fails for a plugin crate with no entry:

   ```properties
   plugin.plugin-battery.module = :plugin-battery
   plugin.plugin-battery.class = dev.framebind.plugin.battery.BatteryPlugin
   ```

7. The app module needs `testImplementation("junit:junit:4.13.2")`: the Gradle plugin generates a unit test that compares each listed class with its crate's `[package.metadata.framebind]`.

**A published plugin.** To give your plugin to others, publish the Rust crate to a Cargo registry and the Kotlin module to a Maven repository, under your own names and group. An app then registers it with no project path, as for the framework's HTTPS plugin:

1. The views crate depends on the crate by version: `framebind-plugin-https = "<version>"`.
2. The app module depends on the Kotlin half: `implementation("dev.framebind:plugin-https:<version>")`.
3. `framebind-app.properties` names the Maven `group:name` without a version, the class, and each permission:

   ```properties
   plugin.framebind-plugin-https.module = dev.framebind:plugin-https
   plugin.framebind-plugin-https.class = dev.framebind.plugin.https.HttpsPlugin
   permission.android.permission.INTERNET = true
   ```

The build adds no dependency from these keys. An app that requests `INTERNET` also needs a network security config and `usesCleartextTraffic="false"` ([requirements](../reference/framebind-android.md#manifest-requirements)). The activity lists `HttpsPlugin(setOf("api.example.com"))`; see [the plugin's README](../../plugins/https/rust/README.md). Registration from a Maven repository has not been tried.

### 5.5 Use it from a screen

In a screen's build, so the call and the listener belong to the screen:

```rust
let percent = signal(None::<u8>);
let _call = plugin_battery::level(move |r| percent.set(r.ok().map(|b| b.percent)));
plugin_battery::on_level(move |p| percent.set(Some(p)));
let line = text(move || match percent.get() {
    Some(p) => format!("Battery: {p}%"),
    None => "Battery: unknown".to_owned(),
});
```

When the screen is popped, a pending call is cancelled and the listener goes; the last listener leaving makes the Kotlin side unregister its receiver.

## 6. Threading rules

Rust:

- `call`, `call_signal`, `listen` and `blocking` run on the UI thread, inside the runtime. Callbacks and listeners run there too.
- `BlockingChannel::call` and `call_with` run on any other thread. `CancelToken` methods run on any thread.

Kotlin:

- `onAttach`, `onUnrun`, `onDetach` and `onForeground` run on the main thread.
- With `runsOnMain = true`, the other hooks do too, in one order. Do not block them: hand slow work to your own thread and answer from there.
- With `runsOnMain = false`, `onCall` runs on the plugin's own threads. `onCancel`, `onListen` and `onUnlisten` run on one `plugin-control` thread, shared by all background plugins and by `schedule` blocks, so **they must return promptly**.
- Those hooks are in order among themselves but **not ordered with `onCall`**. A call sent after a listen may reach `onCall` before `onListen` ran, and an `emit` made then is dropped. A listen that has not started when its unlisten arrives is dropped with it.
- **Cancel.** `onCancel` can run before the call's `onCall` started (which is then skipped) or while it runs. Work you keep per call: **register it, then check `call.isCancelled`**, and stop if true. The registry must be thread-safe.
- **Answering wipes.** On a sensitive call of a background plugin, any answer zero-fills the payload, even while `onCall` still reads it: read first, answer after, and never reply with `payload` itself.
- `onDetach` may run while a background `onCall` still runs: the bridge waits at most 2 s for all its threads together and interrupts nothing. Stop your own threads there.

## 7. Security rules

- **Validate every message on receipt,** on both sides: decode, `finish()`, check ranges, answer `badMessage()` for anything wrong. The other side is hostile until checked.
- **Never log payloads,** on either side, or anything decoded from them.
- **Error messages are not data.** A short fixed text, never a payload, a secret or user text.
- **Mark secret channels on both sides** (`Channel::secret`, `sensitive = true`), write secrets with `Writer::sensitive()`, and keep no copy of a secret `Payload`.
- **Least privilege.** Ask only for the permissions the feature needs, when it needs them.
- **Cap what you send.** A small `max_message`, and strings capped on the Kotlin side.

### Text that leaves the app

A plugin that hands text to the system (a notification, a live status) puts it where the lock screen, other apps and the system's history can show it. Say in the docs of each such field that it must hold no secret or private data.

- **Check each text on both sides:** `framebind_core::plugin::check_outside_text(text, max_bytes)` before sending, `OutsideText.checkOutsideText` after reading. A title also needs `shows_something` (`OutsideText.showsSomething`). Both sides refuse the characters listed in `plugins/outside-text-vectors.txt`.
- **Take a `LockScreen`** and keep its default, `Hidden`. Say what each mode does on each system. The enum may grow: give a `match` a last arm that does what `Hidden` does.
- **On Android,** build the notification from `NotificationParts` (and set `setLocalOnly(true)` yourself to keep it off a paired watch). Post and remove through `NotificationRemovals`: Android drops posts over its rate, and repeated cancels from Android 16 QPR2, without telling you. Make one for the process, not per activity. Its docs explain retries and the notification limit.

## 8. Testing the Rust half with `TestNative`

`framebind_core::plugin::TestNative` is a fake native side: install it on an `App`, answer calls, and read what Rust sent. These are the battery plugin's tests, in `src/tests.rs`:

```rust
use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::plugin::{Outgoing, PluginError, TestNative, Writer};
use framebind_core::{App, BuildCx, TextPainter, create_scope};
use framebind_text::Font;

use super::*;

// `framebind-text` ships no font: a crate's tests bring their own (see testing.md).
const FONT: &[u8] = include_bytes!("../../../../crates/framebind-text/tests/fixtures/MPLUS1p-Latin.ttf");

/// A real app with a bare root.
fn app() -> App {
    let font = Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses");
    App::new(TextPainter::new(font), || |cx: &mut BuildCx| cx.element())
}

fn reply(percent: u8, charging: bool) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(percent).bool(charging);
    w.finish()
}

#[test]
fn level_decodes_the_reply() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    native.answer(CHANNEL.name(), |method, payload| {
        assert_eq!((method, payload.len()), (1, 0));
        Ok(reply(73, true))
    });
    let seen: Rc<RefCell<Vec<Result<Battery, PluginError>>>> = Rc::default();
    let s = Rc::clone(&seen);
    app.update(|| level(move |r| s.borrow_mut().push(r)));
    assert!(seen.borrow().is_empty(), "nothing before the delivery");
    app.deliver_plugin();
    assert_eq!(*seen.borrow(), [Ok(Battery { percent: 73, charging: true })]);
}

#[test]
fn a_bad_reply_is_a_bad_message() {
    let mut trailing = reply(50, false);
    trailing.push(0);
    for bad in [reply(101, false), vec![50], trailing] {
        let mut app = app();
        let native = TestNative::install(&mut app);
        native.answer(CHANNEL.name(), move |_, _| Ok(bad.clone()));
        let seen: Rc<RefCell<Vec<Result<Battery, PluginError>>>> = Rc::default();
        let s = Rc::clone(&seen);
        app.update(|| level(move |r| s.borrow_mut().push(r)));
        app.deliver_plugin();
        assert_eq!(*seen.borrow(), [Err(PluginError::BadMessage)]);
    }
}

#[test]
fn events_arrive_while_the_scope_lives() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    let bridge = app.plugin_bridge();
    let seen: Rc<RefCell<Vec<u8>>> = Rc::default();
    let s = Rc::clone(&seen);
    let scope = app.update(|| create_scope(None));
    app.update(|| scope.run(|| on_level(move |p| s.borrow_mut().push(p))));
    assert_eq!(native.take(), [Outgoing::Listen { channel: "com.example.battery" }]);
    assert!(bridge.event("com.example.battery", 1, vec![80]));
    assert!(bridge.event("com.example.battery", 1, vec![200]), "taken, then skipped");
    app.deliver_plugin();
    assert_eq!(*seen.borrow(), [80]);
    app.update(|| scope.dispose());
    assert_eq!(native.take(), [Outgoing::Unlisten { channel: "com.example.battery" }]);
}

#[test]
fn a_reply_over_the_limit_is_too_large() {
    let mut app = app();
    let native = TestNative::install(&mut app);
    native.answer(CHANNEL.name(), |_, _| Ok(vec![0; 65]));
    let seen: Rc<RefCell<Vec<Result<Battery, PluginError>>>> = Rc::default();
    let s = Rc::clone(&seen);
    app.update(|| level(move |r| s.borrow_mut().push(r)));
    app.deliver_plugin();
    assert_eq!(*seen.borrow(), [Err(PluginError::TooLarge)]);
}
```

The font path points into this repository. In your own crate, add `framebind-test` as a dev-dependency and use its `painter()` or `TestApp`.

| Call | Effect |
| --- | --- |
| `TestNative::install(&mut app)` | Sets the fake as the app's native side (`Arc<TestNative>`). |
| `native.answer(channel, \|method, payload\| ..)` | Answers each later call on the channel with `Ok(bytes)` or `Err(PluginError)`. |
| `native.take()` | What Rust sent since the last take: `Outgoing::Call`, `Cancel`, `Listen`, `Unlisten`. |
| `app.plugin_bridge().reply(id, result)` | Answers one call by hand. |
| `app.plugin_bridge().event(channel, event, bytes)` | Plays an event; false when nobody listens. |
| `app.deliver_plugin()` | Runs waiting callbacks and listeners, as a frame does. |

`framebind-test` also has the checks every plugin crate needs (the channel table, the message limit, no logging, wire vectors): see [its reference](../reference/framebind-test.md#plugin-checks) and [Testing](testing.md#8-plugins).

**Calls made while the root is built.** `TestNative::install` sends the held calls at once, before you can set an `answer`. Take them and reply by hand:

```rust
let native = TestNative::install(&mut app);
let sent = native.take();
let [Outgoing::Call { id, .. }] = sent.as_slice() else { panic!("one call: {sent:?}") };
assert!(app.plugin_bridge().reply(*id, Ok(reply(73, true))));
app.frame(0); // the frame delivers it
```

Also test that a cancel reaches the native side, that a late reply is dropped, that a view's call is cancelled when the view goes, and the `Missing` path with no native side.

**Testing the Kotlin half.** `:host` has test fixtures that never reach the app. A plugin module adds:

```kotlin
dependencies {
    testImplementation(testFixtures(project(":host")))
    testImplementation("junit:junit:4.13.2")
}
```

or, taking the host from a Maven repository:

```kotlin
dependencies {
    testImplementation(testFixtures("dev.framebind:host:0.1.0"))
    testImplementation("junit:junit:4.13.2")
}
```

The fixtures, in `dev.framebind.host.plugin` (their docs have the details):

| Name | What it does |
| --- | --- |
| `PluginTesting.forTest(plugin, id, method, payload) { answer -> }` | A real `PluginCall`; its first answer reaches the lambda as a `PluginAnswer`. Sensitive arrays are wiped as the bridge wipes them. A payload over `maxMessage` throws `IllegalArgumentException`. |
| `PluginTesting.runOnCall`, `cancelForTest`, `unrunForTest` | What the bridge does to run, cancel or drop a call. After `cancelForTest`, call `plugin.onCancel` yourself; after `unrunForTest`, `plugin.onDetach`. |
| `PluginTesting.isZeroFilled(bytes)` | The check of a wiped array. |
| `TestPluginHost` | A `PluginHost` for `onAttach`: records events, permission and result requests (you answer them) and scheduled blocks (run by `runScheduled()`). `activity` throws. |
| `WireVectors` | Reads the plugin's `wire-vectors.txt`; apply `android/gradle/wire-vectors.gradle.kts`. |
| `MainSources` | A scan for logging calls in `src/main`. |
| `TestRetryTimer`, `TestGate`, `FakeNotifyingApp`, `FakeNotificationService` | Test time and a fake notification service. |
| `ReleasePublication` | Checks of a published module. |

An example, from `PluginFixturesExampleTest.kt` in `plugins/demo/android`, which declares `DoublerPlugin` and `answers`:

```kotlin
@Test
fun theDeadlineAnswersOnlyWhenTheTestRunsIt() {
    val host = TestPluginHost()
    val plugin = DoublerPlugin().apply { onAttach(host) }
    val call = PluginTesting.forTest(plugin, 2, 2, ByteArray(0)) { answers += it }
    PluginTesting.runOnCall(plugin, call)
    assertEquals(listOf(1_000L), host.scheduledDelays)
    assertTrue(answers.isEmpty())
    host.runScheduled()
    assertEquals(listOf<PluginAnswer>(PluginAnswer.Error(1, "deadline")), answers.toList())
}
```

The fixtures differ from the bridge: every `emit` is recorded (check `whileListening`; the bridge would drop one with it false, or over `maxMessage`), callbacks run on the test's thread, there is no detach, and `runScheduled()` runs every waiting block at once. Code that touches Android classes cannot run on the JVM, so check it on a device.

## 9. Known limits

- **Hand-written encoding.** Both halves encode and decode by hand, so they can drift. Shared test vectors are the guard.
- **Only the crate's table is compared automatically** with the Kotlin constants. Tying the table to the Rust `Channel` is a test you write.
- **A Kotlin half is for Android only.** Apple systems, Linux and Windows need a half written in Rust.
- **No embedded native views** (a map, a web view).

## 10. A plugin that needs a permission

A runtime permission belongs to the plugin that needs it: the plugin declares it in its manifest and asks from its Kotlin half. The Rust half reads a `framebind_core::plugin::PermissionState`: `Granted`; `Denied` (a request may show the system's dialog); `Blocked` (only the app's settings page changes it); `NotDeclared` (missing from the merged manifest, a build mistake). The demo's method 4 does this for `POST_NOTIFICATIONS`.

**The manifest line,** as in [the demo's](../../plugins/demo/android/src/main/AndroidManifest.xml):

```xml
<uses-permission android:name="android.permission.POST_NOTIFICATIONS" />
```

**The `permission.*` key** goes in the app's `framebind-app.properties` (section 3), or the build fails.

**The two Kotlin methods** of `PluginHost` answer a code: `GRANTED` 1, `DENIED` 2, `BLOCKED` 3, `NOT_DECLARED` 4 (the Kotlin object `PermissionState`).

- `permissionState(permission)` reads without asking. It never answers `BLOCKED`, because Android does not tell a permission never asked for from a blocked one.
- `requestPermissionState(permission) { state -> }` shows the dialog when needed and answers once on the main thread, never after `onDetach`. It reads `BLOCKED` from Android's rationale flag and a small record of earlier refusals.

The limit: a permission blocked in the system settings, and never refused through `requestPermissionState`, reads `DENIED`, also from that request. A grant seen only through `permissionState` leaves an earlier refusal in the record, so after a later revoke a dismissed dialog can read `BLOCKED`.

From `plugins/demo/android/src/main/java/dev/framebind/plugin/demo/DemoPlugin.kt`:

```kotlin
private fun notificationsAccess(call: PluginCall) {
    val ask = try {
        MessageReader(call.payload).run { bool().also { finish() } }
    } catch (e: DecodeException) {
        return call.badMessage()
    }
    val host = host ?: return call.error(1, "detached")
    if (sdkLevel < RUNTIME_PERMISSION_API) {
        // The permission does not exist there, and notifications post without it.
        return call.reply(stateReply(PermissionState.GRANTED))
    }
    if (!ask) return call.reply(stateReply(host.permissionState(POST_NOTIFICATIONS)))
    host.requestPermissionState(POST_NOTIFICATIONS) { state -> call.reply(stateReply(state)) }
}
```

`stateReply(state)` is `MessageWriter().u8(state).finish()`. A test compares this block with the file.

**A permission newer than the app's minimum API.** `POST_NOTIFICATIONS` exists from API 33, and the template's `minSdk` is 30. Below 33 a request is refused without a dialog, although notifications post by default. Branch on the API level first, as the demo does, or answer from the capability's own setting there.

**Reading it in Rust.** `PermissionState::from_wire` refuses any other byte as `BadMessage`. The enum is `#[non_exhaustive]`, so end a `match` with `_`.

**On `Blocked`,** show a way to the app's settings page. `framebind_core::open_app_settings()` opens it (it fails with `ActionError::Background` in the background):

```rust
let access = signal(None::<PermissionState>);
let _call = framebind_plugin_demo::request_access(move |r| access.set(r.ok()));
// In the handler of a button shown while `access` reads Some(PermissionState::Blocked):
let _ = framebind_core::open_app_settings();
```

Ask again when the user comes back.

**Apple and desktop halves** map their own authorization status to the same states; a system with no runtime permissions answers `Granted`. Where no half serves a channel, calls answer `PluginError::Missing`.
