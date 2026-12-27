# Writing a plugin

After this guide you can give the app a platform feature it does not have: write the Kotlin half that talks to Android, the Rust crate that gives screens a typed API over it, register both, and test the Rust half without a phone. The worked example is a small battery plugin (read the charge level, and hear when it changes), both halves, end to end.

What you need first:

- [building-an-app.md](building-an-app.md), sections 2, 3 and 11 (signals, scopes, and how a screen calls a plugin).
- [`AGENTS.md`](../../AGENTS.md): its security rules apply to every plugin.
- Enough Kotlin to read [`plugins/demo/android/src/main/java/dev/framebind/plugin/demo/DemoPlugin.kt`](../../plugins/demo/android/src/main/java/dev/framebind/plugin/demo/DemoPlugin.kt).

How the channel is built inside (the bridge, its lock, JNI) is in [`docs/architecture.md`](../architecture.md). The item docs are in `cargo doc` under `framebind_core::plugin`.

## 1. What a plugin is, and when to write one

A plugin is a named **channel** between Rust and the platform, with two halves:

- the **native half**: a Kotlin class implementing `dev.framebind.host.plugin.Plugin`, in its own Gradle module, listed in the app's `HostActivity.plugins`;
- the **Rust half**: a small crate whose public functions encode requests, decode replies and check them, so screens never touch bytes.

Write one when the app needs something only the platform can do: sensors, system services, permissions, the camera, biometrics, files outside the app. Do not write one for work Rust can do itself (parsing, crypto, layout), and do not use one for text input or the clipboard: the host already handles those.

The demo plugin, [`plugins/demo`](../../plugins/demo), is the reference: channel `framebind.demo`, four methods and one event; its method 4 asks for a permission (section 10). Read it beside this guide.

A second, real plugin is the Live Updates plugin, [`plugins/live-update`](../../plugins/live-update) (channel `framebind.live_update`, Rust crate `framebind-plugin-live-update`, Gradle module `:plugin-live-update`). Read it for five things the demo does not show:

- **Permissions.** Its [manifest](../../plugins/live-update/android/src/main/AndroidManifest.xml) declares `POST_NOTIFICATIONS` and `POST_PROMOTED_NOTIFICATIONS`, and the gallery's [`framebind-app.properties`](../../android/gallery/framebind-app.properties) lists both. When Rust calls `request_notifications`, the Kotlin half asks for the first through `PluginHost.requestPermission`, and a refusal is an answer (`Access { notifications: false, .. }`), not an error.
- **A sensitive channel.** The `CHANNEL` in [`lib.rs`](../../plugins/live-update/rust/src/lib.rs) is `sensitive()` with `max_message(MAX_MESSAGE_BYTES)`, and the Kotlin `LiveUpdatePlugin` declares the same `sensitive` and `maxMessage`. The Kotlin half zero-fills a show's payload right after it decodes it, because the bridge wipes a background plugin's payload only when the call is answered.
- **A delayed answer.** The Kotlin half answers a show `MIN_UPDATE_INTERVAL_MS` after it posts the notification, from a block it hands to `PluginHost.schedule`. The Rust half sends the next show only when that answer arrives, so the pacing needs no Rust timer.
- **Stepping in the background.** A frame ticker or an `after` timer never runs while the app is in the background, because the Android host draws no frame there (`keep_text_in_background` aside). To go on updating a live update then, send a step from a thread through a `UiSender`: the receiver runs at the next delivery, frame or not. The crate's docs (`lib.rs`, "Updates while the app is in the background") have the code, and the gallery's card does it (`crates/framebind-gallery/src/plugins/live_update/stepper/mod.rs`).
- **A drop through `UiSender`.** A `LiveUpdate` handle's `Drop` cannot call the runtime, so it sends its id through the `UiSender` of the plugin's own `ui_channel`, and the receiver ends the live update at the next delivery (`handle.rs`, `registry/mod.rs`).

Both halves check the same rules, and one file of test vectors, [`wire-vectors.txt`](../../plugins/live-update/wire-vectors.txt), holds them to one message layout.

A third is the HTTPS plugin, [`plugins/https`](../../plugins/https) (channel `framebind.https`, Rust crate `framebind-plugin-https`, Gradle module `:plugin-https`, Kotlin class `dev.framebind.plugin.https.HttpsPlugin`; [D-PLUGIN-18](../decisions.md#d-plugin-18), [D-PLUGIN-20](../decisions.md#d-plugin-20)). Read it for four more things:

- **A blocking call from a worker thread.** `Https::send` runs on any thread but the UI thread and parks in `BlockingChannel::call_with` with the caller's `CancelToken` and a deadline; a cancel or the deadline sends the Kotlin half a cancel, whose `onCancel` disconnects the call's connection. Start such a thread after the host has set its native side: a blocking call made while the root view is built fails `PluginError::Missing` at once (`AGENTS.md`, "Common traps").
- **A hostile reply.** The Rust half reads the Kotlin half's reply as outside input (`plugins/https/rust/src/wire/decode.rs`), refuses a reply that does not decode whole, and wipes it; the decoder has a fuzz target, `https_reply` ([testing guide](testing.md) section 15).
- **One contract for every platform.** The crate's API names no platform. The channel, the wire, the platform half's error codes 1 to 7 and [`plugins/https/wire-vectors.txt`](../../plugins/https/wire-vectors.txt) are what every platform half implements: the Kotlin half on Android, `framebind-plugin-https-apple` on Apple systems and `framebind-plugin-https-desktop` on Linux and Windows. Where no half is registered, `Https::send` answers `HttpsError::Unavailable`. A half for another platform is added beside them and changes nothing published ([D-PLUGIN-19](../decisions.md#d-plugin-19)).
- **A published framework plugin.** Its crate is set up for crates.io and its Kotlin half for Maven Central as `dev.framebind:plugin-https`; an app outside this repository registers it by version and by Maven coordinate (section 5.4, "A published plugin"). Its README, `plugins/https/rust/README.md`, lists the steps for an app.

## 2. The channel model

| Concept | What it is |
| --- | --- |
| `Channel` | A name (`"com.example.battery"`), whether it carries secrets (`Channel::secret` or `Channel::plain`) and a message limit. Declare it once, as a `const` in the Rust crate. The Kotlin plugin's `channel` is the same string, declared as the companion constant `CHANNEL`. |
| method | A `u32` your plugin defines. A **call** sends a method and a payload; the native side answers it exactly once. |
| event | A `u32` your plugin defines. The native side **emits** events while Rust **listens**. |
| payload | Bytes, written and read with the plugin codec (`Writer`, `Reader` in Rust; `MessageWriter`, `MessageReader` in Kotlin). |
| cancel | Rust drops interest in a call; the native side is told (`onCancel`) and its reply is discarded. |

### Choose first: plain or secret

`Channel::secret(name)` is for a channel that ever carries a password, a key, a token, or a user's own text or files, in either direction. `Channel::plain(name)` is for the rest: a battery level, a network state. There is no third constructor and no default, in Rust or in Kotlin (`Plugin.sensitive`), because a wrong choice that both halves share shows no error:

- **Plain, and it carries a secret:** the framework wipes neither the calls nor the replies (events it always wipes). The secret's bytes stay in memory after their use, in the Kotlin arrays, and in Rust's freed memory where the app turned `zero_on_free` off or a test or tool runs without `app!`. A memory dump or a bug that reads memory can find them there.
- **Secret, and it carries none:** each message costs one pass of zeros, and its `Debug` output has no length.

When in doubt, take `Channel::secret`. What it wipes is under [Sensitive payloads and wiping](#sensitive-payloads-and-wiping).

### Calls from the UI thread

```rust
pub const CHANNEL: Channel = Channel::plain("com.example.battery").max_message(64);

let handle: CallHandle = CHANNEL.call(METHOD, payload_bytes, move |result| { /* UI thread */ });
```

- `call` is made on the UI thread, inside the runtime (a build, a handler, `App::update`). The callback runs once, on the UI thread, when the app delivers plugin work (each frame does).
- The call **belongs to a scope**: made in a build, to that view's scope; made in a handler, to the scope the handler was registered in. When that scope ends, the call is cancelled: the native side gets a cancel and the callback never runs.
- `handle.cancel()` cancels earlier, with the same effect. Cancelling a call that has already been answered does nothing.
- Every failure is delivered through the callback, never returned from `call`, even one known at once (a payload over the limit).
- A call made before the host has connected the native side (in the root view's first build) is held and sent once it connects. If nothing ever connects (a test with no fake native side), the first delivery answers it `PluginError::Missing`.
- `CHANNEL.call_signal(method, payload)` is the same call as a `Signal<Option<Result<Payload, PluginError>>>`: `None` while pending.

### Calls from other threads

`CHANNEL.blocking()` (on the UI thread) returns a `BlockingChannel`, which is `Send + Sync + Clone`. Its `call(method, payload, timeout)` parks the calling thread until the reply, the timeout (`PluginError::TimedOut`, and the native side gets a cancel) or the host's shutdown. Never call it on the UI thread (a debug assertion). Unlike a UI call, it is never held: while no native side is set it fails at once with `Missing`.

A session's blocking calls can also be ended from another thread, the UI thread included, with a `CancelToken` (`framebind_core::plugin::CancelToken`; milestone 2.5 part B, 2026-11-17):

- Make one token per session (`CancelToken::new()`, any thread) and pass it to each of that session's calls: `call_with(method, payload, timeout, &token)`. `cancel()` it on sign-out or lock. A cancelled token stays cancelled; make a new one for the next session.
- After `cancel()` returns, every call of the token that is waiting wakes and fails `PluginError::Cancelled`, and every later call with it fails `Cancelled` at once with nothing sent and its payload wiped. A call already answered keeps its answer. Each woken caller sends the native side its own cancel, on its own thread, after its call; the cancelling thread sends nothing.
- `cancel()` allocates nothing on its thread, calls no native side and waits for no parked caller or network, so it is safe on the UI thread. It may wait for one call of the token whose message is being handed to the native side (a queue push on Android).
- `Cancelled` means the app cancelled the token. `HostGone` means the bridge closed (the activity was destroyed, the `App` dropped) or its native side was replaced or failed; `Busy` means a queue on the way to the plugin was full (see `Busy` further down this section). A call with a cancelled token is `Cancelled` even on a closed bridge.
- A token serves one bridge (one `App`): the first it is used on, until that bridge is closed or gone. A call on another live bridge fails `Cancelled` in release builds, nothing sent and its payload wiped; debug builds panic ("a `CancelToken` serves calls on one bridge"). In release that refusal is the same `Cancelled` a cancelled token gives: a caller that must tell them apart checks `token.is_cancelled()` first.
- A native side must not use the token from inside `NativeSide::send`: the token's lock is held across that send, so on the same thread it would wait for ever (debug builds panic instead).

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

The listener lives as long as the calling scope, or until `stop()` on the `ListenHandle` that `listen` returns. Dropping the handle stops nothing, so a listener that lives as long as its view needs no code for it. `stop` works from inside the listener too, and does nothing once the scope ended. The first listener on a channel tells the native side (`onListen`); the last one leaving tells it again (`onUnlisten`). A listener hears only events that arrive after it started. Made in a handler, a listener belongs to the handler's registering scope, so a handler that listens on every tap adds a listener per tap: listen in a build.

The UI thread's inbox holds at most `MAX_PENDING_EVENTS` (1,024) events; past that the oldest is dropped and the log gets one `PluginEventsDropped` warning. At most `MAX_HELD_CALLS` (256) calls are held waiting for a native side; later ones are answered `Missing`.

### Messages: the codec

A message is a sequence of values with no field names and no framing beyond what the values carry. Both sides must read exactly what the other wrote, in order.

| Rust `Writer` / `Reader` | Kotlin `MessageWriter` / `MessageReader` | Bytes |
| --- | --- | --- |
| `u8` | `u8(Int)` / `u8(): Int` | 1 |
| `u32` | `u32(Long)` / `u32(): Long` | 4, little-endian |
| `u64`, `i64` | `u64(Long)`, `i64(Long)` | 8, little-endian |
| `f64` | `f64(Double)` | 8 |
| `bool` | `bool(Boolean)` | 1 byte, 0 or 1; anything else fails to decode |
| `bytes` | `bytes(ByteArray)` | `u32` length, then the bytes |
| `str` | `str(String)` | `u32` length, then UTF-8 |
| `list_len(n)` / `list_len(min_item_bytes)` | `listLen(n)` / `listLen(minItemBytes)` | `u32` count; the reader refuses a count the remaining bytes cannot hold |
| `some()`, `none()` / `option()` | `some()`, `none()` / `option()` | 1-byte tag, then the value when present |

Writing chains: `w.u8(percent).bool(charging);` then `w.finish()` returns the `Vec<u8>`. Reading returns `Result<_, DecodeError>` (`Truncated`, `BadBool`, `BadTag`, `BadUtf8`, `TooLong`, `Trailing`); always end with `r.finish()`, which fails when bytes are left over. Kotlin's reader throws `DecodeException`. The wire layout is fixed by the shared vectors in [`plugins/codec-vectors.txt`](../../plugins/codec-vectors.txt), which both codecs' tests read.

### Sensitive payloads and wiping

For a channel that carries secrets (a biometric-protected key, a password):

- Rust: `Channel::secret("com.example.vault")`. Every Rust buffer that held one of its payloads is wiped once delivered or dropped. A reply arrives as a `Payload` that wipes itself when dropped, and so does each clone; `Payload::into_vec` takes the bytes out in a `Zeroizing<Vec<u8>>` (re-exported from `framebind_core::plugin`), which wipes them when it drops; a copy you make from it is yours to wipe. Build outgoing secrets with `Writer::sensitive()`, whose buffer is wiped when it grows and when dropped.
- Kotlin: `override val sensitive = true` (the member has no default: a plugin that does not say it does not compile). The bridge then zero-fills each call's payload once it has been used (when `onCall` returns for a main-thread plugin, when the call is answered for a background one, when it is cancelled: at once if `onCall` had not started, else once `onCall` returns), and each reply array once Rust has copied it. An array given to `emit` is zero-filled for every plugin, sensitive or not. Copy what you must keep, and wipe your copy yourself. A large reply read from a stream (a response body, a file) is built with `ReplyArray` (`dev.framebind.host.plugin`), as the HTTPS and file picker plugins build theirs: you write a fixed-length prefix, `readBody` reads the stream into the same array under your cap, and `take` hands on the reply; every array it outgrows or trims is zero-filled, and `wipe` clears it on any other end ([reference](../reference/framebind-android.md)).
- The two flags must match. The Kotlin class declares its flag as the companion constant `SENSITIVE`, and the app's generated unit test compares it with the crate's `sensitive` (section 5.4, step 7).

**When the two halves disagree.** At run time a call that shows it is refused, whichever half says what. The generated unit test finds one kind before the app runs: a Kotlin flag that differs from `sensitive` in the crate's `Cargo.toml`. It does not read the Rust `Channel`, so check that one yourself.

| Rust | The platform half | What happens |
| --- | --- | --- |
| `Channel::plain` | `sensitive = true` in Kotlin, or a `PlatformHalf` on a `Channel::secret` | Every call fails with `PluginError::BadMessage`. The half's copy of its payload is zero-filled and never reaches `onCall` (or the half's `call`). Rust's own buffer is cleared by the app's `zero_on_free` allocator only, as the channel says plain. |
| `Channel::secret` | `sensitive = false` in Kotlin, or a `PlatformHalf` on a `Channel::plain` | The same, and Rust wipes its own buffer too. |

The flag is checked before the size, so a mismatched call over the limit is `BadMessage` too. A new plugin whose every call answers `BadMessage` has this mismatch, or a payload its half cannot decode: compare the two flags first.

**What is not seen: a channel Rust only listens on.** Starting to listen sends the channel's name and no flag, so a Rust half that makes no call shows no mismatch, and its events arrive. In Kotlin the bridge zero-fills every array given to `emit`, whatever `sensitive` says. In Rust the bridge wipes every event's buffer once each listener has seen it, whatever the channel says. So an events-only plugin whose halves disagree leaves no event unwiped in a buffer of the framework; what your listener copies is yours to wipe.

### Size limits

The default limit is 1 MiB each way (`Channel::max_message` in Rust, `Plugin.maxMessage` in Kotlin). Set the smallest that fits your messages, and set the same value on both sides. The build reads `max-message` from the plugin crate's `Cargo.toml` metadata and checks only that it is a whole number from 1 to 2,147,483,647 (Kotlin's `Int`). The Kotlin class declares its limit as the companion constant `MAX_MESSAGE_BYTES` (its `maxMessage` returns it), and the app's generated unit test compares that constant with `max-message` (section 5.4, step 7). The crate's own unit test ties the Rust side to its `Cargo.toml` table: it reads `Channel::message_limit` and `Channel::is_sensitive`, or sends a message at the limit and one byte over it, as `the_channel_is_not_sensitive_and_takes_one_mebibyte` does in `plugins/demo/rust/src/tests.rs`. Each side enforces its own limit at run time, so a plugin without those two checks can disagree unreported. Past the limit:

| What | Rust side | Kotlin side |
| --- | --- | --- |
| A call's payload | Not sent; the callback gets `TooLarge` | Answered "too large" without reaching `onCall` |
| A reply | Becomes `TooLarge` | Not sent; the call is answered "too large" |
| An event | Dropped | Dropped by `emit` |

### Replies and errors

The Kotlin `PluginCall` has four answers; exactly one takes effect, the rest are ignored:

| Kotlin | Rust receives |
| --- | --- |
| `call.reply(bytes)` | `Ok(Payload)` |
| `call.error(code, message)` | `Err(PluginError::Plugin { code, message })`; the message is cut to 256 characters and must never hold a secret or a payload |
| `call.unknownMethod()` | `Err(PluginError::UnknownMethod)` |
| `call.badMessage()` | `Err(PluginError::BadMessage)` |
| `onCall` throws | `Err(PluginError::Plugin { code: -1, message: <the exception's class name> })` |

Other `PluginError` variants come from the framework: `Missing` (no plugin registered under the channel name), `TooLarge` (see above), `HostGone` (the activity was destroyed with the call pending, or the native side failed while sending it), `Busy` (a queue on the way to the plugin was full, so the call never reached it; the host is still there, and a later call may go through: 4,096 calls pending on the bridge, `MAX_PENDING_CALLS`; 1,024 messages or 16 MiB of payload waiting for the Kotlin pump; or 1,024 calls or 16 MiB of payload waiting for one plugin, on its threads or on the main thread), `TimedOut` (a blocking call's timeout), `Cancelled` (a blocking call made with a `CancelToken` that was cancelled, or, in release builds, refused because the token serves another bridge). Your Rust half adds its own `BadMessage` for a reply that does not decode or holds a bad value. A cancelled UI call's callback never runs, so a UI call never sees `Cancelled`.

## 3. The Kotlin side

The interface is [`android/host/src/main/java/dev/framebind/host/plugin/Plugin.kt`](../../android/host/src/main/java/dev/framebind/host/plugin/Plugin.kt):

| Member | Meaning |
| --- | --- |
| `val channel: String` | The channel name, as in Rust; return the companion constant `CHANNEL` (see "The three constants" below). One plugin per channel; a channel starting `framebind.` is the framework's own: the build refuses it for a plugin crate whose name does not start with `framebind-` (the plugin-list check). That check reads only the crate's name: it stops a plugin from taking a framework channel name by mistake and proves nothing about where a crate comes from. Two `framebind-*` crates with one channel in one build are refused; across builds nothing checks. Name yours after your own namespace (`com.example.notes.locale`). |
| `val runsOnMain: Boolean` (default `true`) | `onCall`, `onCancel`, `onListen` and `onUnlisten` run on the main thread, in arrival order, when true. When false, `onCall` runs on this plugin's own threads (`plugin-bg`), and `onCancel`, `onListen` and `onUnlisten` on the bridge's one `plugin-control` thread (section 6). |
| `val concurrency: Int` (default `1`) | How many of this plugin's calls may run at once when `runsOnMain` is false; read once at start-up. Calls past it wait in arrival order, at most 1,024 of them (`MAX_QUEUED_CALLS`) holding at most 16 MiB of payload between them (`MAX_QUEUED_BYTES`; a lone waiting call may hold more, up to `maxMessage`); a call past either is answered `Busy` in Rust without reaching `onCall`, its payload zero-filled when the call or plugin is sensitive. A main-thread plugin's calls waiting for the main thread have the same two bounds. At 1 the calls run one at a time in arrival order, and the plugin's one thread stays parked until the activity is destroyed; above 1 no order is promised and idle threads end after 30 s. A value below 1 fails start-up. |
| `val maxMessage: Int` (default `1 shl 20`) | The message limit, read once at start-up. Equal to the Rust `max_message`; return the companion constant `MAX_MESSAGE_BYTES`. |
| `val sensitive: Boolean` (no default) | Read once at start-up. `true` for a Rust `Channel::secret`, `false` for a `Channel::plain`; return the companion constant `SENSITIVE`. |
| `onAttach(host: PluginHost)` | First. Keep `host` to emit events and reach the activity. Main thread. |
| `onUnrun(call: PluginCall)` | The activity is destroyed and `call` waited for a thread: it never runs. Each such call comes once, in the order they came, before any `onDetach`. By default it is dropped. A plugin that has to do something all the same, as one that takes text off the screen, notes it here and does it in `onDetach`. Return at once. No reply counts, and the payload is zero-filled as this returns. Main thread. |
| `onDetach()` | Last, when the activity is destroyed. Stop all your work here. Main thread. |
| `onForeground(foreground: Boolean)` | The activity started or stopped. Main thread. |
| `onCall(call: PluginCall)` | One call. Answer it once, now or later, from any thread. |
| `onCancel(callId: Long)` | Rust dropped the call: stop its work if you can. For a background plugin it runs on `plugin-control`, possibly before the call's `onCall` started (`onCall` then never runs) or while it runs. The call is already `isCancelled`. It may name a call this plugin never saw or has answered: ignore those. |
| `onListen()`, `onUnlisten()` | Rust's first listener came; its last one left. Emit only in between. They come as balanced pairs, in that order, until the activity is destroyed: at shutdown a Listen that ran may get no Unlisten, so release in `onDetach` whatever `onListen` took. A Listen after a Listen, or an Unlisten with no Listen before it, never reaches a plugin. A main-thread plugin gets every other Listen and Unlisten, never merged. For a background plugin, a Listen that has not started when its Unlisten arrives is dropped together with it, so a quick subscribe then unsubscribe may reach the plugin as a pair or not at all; an unsubscribe then a subscribe always reaches it as both (section 6). |

**The three constants.** Every plugin class declares its channel, message limit and sensitive flag in its `companion object`, as `const val CHANNEL: String`, `const val MAX_MESSAGE_BYTES: Int` and `const val SENSITIVE: Boolean`, and sets `channel`, `maxMessage` and `sensitive` from them (`override val channel = CHANNEL`). Each name is the Rust twin's in SCREAMING_SNAKE (`Channel::name`, `Channel::is_sensitive`), and the limit's name ends in its unit, `_BYTES`, for `Channel::max_message`; each value is the crate's `[package.metadata.framebind]` key of the same meaning (`channel`, `max-message`, `sensitive`). The app's generated unit test reads the constants off the class by reflection, so it builds no plugin and needs no constructor of a particular shape. A class without a constant, with a plain `val`, or with a constant of another type fails that test, naming the class and the constant. The `Plugin` interface has no members for the constants: a companion cannot be part of an interface, and the Gradle plugin reads the class by its name in `framebind-app.properties`. Keep the instance members equal to the constants by setting them from the constants, and test that, as `DemoPluginTest` does.

`PluginCall` has `id`, `method`, `payload` and `sensitive`, `isCancelled`, and the four answer methods above. Its `toString` prints the channel, id, method and length, never the payload. `isCancelled` (any thread) is true once Rust cancelled the call or the bridge shut down with it pending, and is set before `onCancel` runs.

`PluginHost` (given to `onAttach`) has `activity` (main thread only, never after `onDetach`), `emit(event, payload)` (any thread; dropped outside listening, after detach and over the limit, and then false; true when Rust had a listener and took it; the array is zero-filled either way, so pass a copy of one you still need), `requestPermission(permission) { granted -> }`, `permissionState(permission)` and `requestPermissionState(permission) { state -> }` (section 10), `startForResult(intent) { resultCode, data -> }` and `schedule(delayMs) { }`. Use the request methods instead of the activity's own: request codes 0x7000 to 0xFFFF belong to the bridge. At most 36,864 permission requests and activity results are pending at once, all plugins together (`MAX_PENDING_REQUESTS`, one per code); past that, `requestPermission` answers at once with `false`, `requestPermissionState` with `DENIED`, and `startForResult` with `RESULT_CANCELED` and null data, and nothing is asked or started. `schedule(delayMs: Long, block: () -> Unit): Future<*>` (any thread) runs `block` once on `plugin-control` after `delayMs` milliseconds (a negative delay runs as 0): a deadline for work the plugin cannot bound itself, such as a network connect. `cancel(false)` on the returned `Future` drops a block that has not run; the activity's destruction drops every block that has not started, and a `schedule` after that returns a `Future` already cancelled. A plugin has at most 1,024 blocks waiting (`MAX_SCHEDULED_BLOCKS`: scheduled, not started, not cancelled); with that many waiting, `schedule` throws `java.util.concurrent.RejectedExecutionException` and schedules nothing, and the blocks already waiting are kept. A block stops counting as it starts, so a block may schedule the next one. A main-thread plugin's block runs on `plugin-control` too; it posts to the main thread itself if it needs to. `PluginHost.schedule` is an abstract member added in milestone 2.5 part B, and `permissionState` and `requestPermissionState` are abstract members too: a class of your own that implements `PluginHost` must implement them (the only one in this repository is the test fixture `TestPluginHost`, section 8).

**Registration.** The app lists its plugins in its `HostActivity` subclass:

```kotlin
override val plugins = listOf(DemoPlugin(), BatteryPlugin())
```

**The permission list.** A plugin's manifest is merged into the app's. The app module applies the Gradle plugin `dev.framebind.app` (in `android/build-logic`), which reads the app's manifest file, [`android/gallery/framebind-app.properties`](../../android/gallery/framebind-app.properties). Each permission the app may request is one key there, `permission.<full name> = true` (for example `permission.android.permission.CAMERA = true`). For each build variant the plugin registers two checks: `checkPermissions<Variant>` (`checkPermissionsDebug`, `checkPermissionsRelease`), a transform of the variant's merged manifest, so every task that uses that manifest runs it first; and `checkFinalManifest<Variant>`, which reads the final merged manifest, after every transform. Each fails the build naming every permission the merged manifest requests (`uses-permission`, `uses-permission-sdk-23`, `uses-permission-sdk-m`) that no `permission.*` key lists. Today the file lists four: the two notification permissions of the Live Updates plugin (`POST_NOTIFICATIONS` and `POST_PROMOTED_NOTIFICATIONS`), `HIDE_OVERLAY_WINDOWS`, and `INTERNET` for the HTTPS plugin. A plugin that needs a permission adds it to its own manifest and a `permission.*` key to the app's `framebind-app.properties`.

## 4. The Rust wrapper crate

The pattern of `plugins/demo/rust/src/lib.rs`:

1. One `pub const CHANNEL: Channel`, made with `Channel::secret` or `Channel::plain` (section 2).
2. `const`s for the method and event numbers: private, or public in the crate's `platform` module when a platform half written in Rust needs them, as the demo's are.
3. One public function per method, taking a typed callback `impl FnOnce(Result<T, PluginError>) + 'static` and returning the `CallHandle`. It encodes the request, calls `CHANNEL.call`, and decodes the reply with `r.and_then(decode)`.
4. One public `on_<event>` function per event, taking `impl FnMut(T) + 'static`, that skips events that do not decode.
5. Decoders that check everything: lengths, ranges, UTF-8, no trailing bytes. A reply that fails a check is `PluginError::BadMessage`.
6. Docs on each function: the wire format, the limits, which thread, and that it panics outside the runtime.
7. Tests with `TestNative` (section 8).

The crate depends on `framebind-core` only, with `framebind-text` as a dev-dependency (the test `App` needs a font; the demo has it as a dependency, since its tick thread drops a caught panic's payload with `framebind_text::unwind::drop_panic_payload`), and starts with `#![forbid(unsafe_code)]`.

### A platform half written in Rust

Where a platform capability is reachable from Rust (an NDK or C API, a Rust library, or Apple's frameworks through `objc2`), the plugin's platform half may be Rust too, in place of a Kotlin or Swift class: a type that implements `framebind_core::plugin::PlatformHalf`. The app registers it on its config, and the host runs it on threads of its own; every other channel goes where it went before (on Android, to the Kotlin plugins).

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

- **Threads.** `call` runs on one of the half's `framebind-plugin` threads, at most `concurrency()` at once (1 by default, at most `MAX_HALF_THREADS`, 8; at 1, in arrival order). It may block, or keep the call's reply (`HalfCall::into_reply`) and answer later from any thread with `HalfReply::send`. `cancel(id)`, `listen(events)`, `unlisten()` and `close()` run on the host's one `framebind-plugin-control` thread. `channel()` and `concurrency()` are read once each, on the UI thread, when the host starts; no other method runs on the UI thread. An idle `framebind-plugin` thread ends after 30 s.
- **What the host checks first.** A call over the half's `channel()` limit is refused `TooLarge`, one whose sensitive flag differs from the half's `BadMessage`, and one that finds the half's queue full (1,024 calls or 16 MiB) `Busy`, each without reaching the half. A reply over the limit becomes `TooLarge`, an event over it is dropped, and a `PluginError::Plugin` message is cut to 256 chars; write it as a fixed sentence, never from a payload.
- **Failures.** A `call` that panics answers `PluginError::Plugin { code: HALF_FAILED_CODE, message: "panicked" }` (the code is -1, as the Kotlin bridge answers for an `onCall` that threw), and a reply dropped unanswered answers the same code with "no reply". The thread goes on to the next call. A panic in another hook is ignored.
- **Cancel.** A call cancelled while it waits for a thread never reaches the half. Once it runs, its `HalfReply` answers nothing and `cancel(id)` runs on the control thread; check `HalfCall::is_cancelled` in long work.
- **Sensitive payloads.** On a sensitive channel the call's payload is wiped when the `HalfCall` drops, answers or hands its reply on; `take_payload` takes it out in a `Zeroizing<Vec<u8>>`, which wipes it when it drops. A copy the half makes is the half's to wipe.
- **Registration.** At most `MAX_PLATFORM_HALVES` (32) halves per app, one per channel name, each with a `concurrency()` of 1 to 8. The host refuses the rest when it starts, logging a fixed line with no channel name (`plugin_half_refused=too_many`, `duplicate` or `concurrency`, or `panicked` for a half whose `channel()` or `concurrency()` panics), and their channels answer as channels with no half.
- **Close.** When the host goes, each running call's `cancel(id)` runs, then `unrun(call)` for each call that still waited for a thread, then `close()`, once. By default `unrun` drops the call. A half that takes something off the screen overrides it: it notes there what the app asked for, and does it at its `close`, or an app that locks and quits leaves its text behind. A running `call` keeps its thread until it returns, and its reply is dropped. On Windows, Linux and the Mac the process ends soon after, and the host waits for the `close()` calls, at most 500 ms for all halves of the app together: they run on one thread, in the order the app registered the halves, so a slow one uses up the time of those behind it. What a half shows outside the app's window has to be gone before its `close` returns. The host writes `plugin_half_close=late` when the time ran out and `plugin_half_close=refused` when the system gave it no thread and no `close` ran. Android, the iPhone and Mac Catalyst wait for nothing. No `close` runs in a process that is killed or that a signal ends.
- **Tests.** Tie the half's channel to the Rust half's: `CHANNEL.name()`, `CHANNEL.is_sensitive()` and `CHANNEL.message_limit()`, or one shared `const` as above.

#### The demo's halves in Rust

The demo plugin keeps what its Rust halves share in one place, the `platform` module of its Rust half crate ([`plugins/demo/rust/src/platform`](../../plugins/demo/rust/src/platform)), and a half crate holds only its platform's calls:

- **The wire once:** the method and event numbers (`DEVICE_INFO`, `TICK`), a strict reader for each request (`read_slow_request`, `read_access_request`) and a writer for each reply (`write_device_info`, `write_access`, `write_tick`), beside the decoders of the typed API.
- **The decisions once:** `DemoEngine<S>` implements `PlatformHalf` over the trait `DemoSource`, which has one method per value the platform gives. It answers `fail` and `slow` itself, waits for a cancel with a timeout in place of a sleep, and runs the tick thread, which the first `listen` starts and `unlisten` or `close` ends.
- **One line per platform:** a half crate implements `DemoSource` over its platform's calls and hands each `PlatformHalf` method on to the engine.

```rust
use framebind_core::plugin::{PermissionState, PluginError};
use framebind_plugin_demo::DeviceInfo;
use framebind_plugin_demo::platform::{DemoEngine, DemoSource};

struct MyPlatform;

impl DemoSource for MyPlatform {
    fn device_info(&self) -> Result<DeviceInfo, PluginError> {
        Ok(DeviceInfo {
            model: "My device".to_owned(),
            os_version: "1".to_owned(),
            app_version: "1.0".to_owned(),
        })
    }

    fn notifications_access(&self, _ask: bool) -> Result<PermissionState, PluginError> {
        Ok(PermissionState::Granted)
    }
}

// In the app's config: `.platform_half(DemoEngine::new(MyPlatform))`.
```

Two rules of the engine hold for any half. It calls its source, a reply and the event sender with none of its locks held, since each may run code that takes one. And a hook only signals: `cancel`, `listen`, `unlisten`, `unrun` and `close` of every half share one thread, so the waiting is done on the call's own thread; the demo's `listen`, `unlisten` and `close` wait only for a tick being sent, so none of an earlier listen goes out after them. Its tests ([`platform/tests.rs`](../../plugins/demo/rust/src/platform/tests.rs)) run it under `framebind_test::plugin::half::HalfDriver` with a fake source and a clock the test moves.

## 5. Worked example: a battery plugin

Channel `com.example.battery`:

- method 1, `level`: no payload; replies `u8 percent (0..=100), bool charging`;
- event 1, level changed: `u8 percent`, each time the whole percent changes, while listened to.

No Android permission is needed: `BatteryManager` and the battery broadcast are open to every app.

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

# What the app's build reads: the channel, whether its messages are sensitive, and the largest
# message. It checks each value's form and matches the crate against the manifest's `plugin.*`
# entries. The build compares the values with the Kotlin class only in a generated unit test
# (section 5.4, step 7). The values are the Rust half's:
# `Channel::plain("com.example.battery").max_message(64)`; the Kotlin
# `BatteryPlugin` declares the same three as its companion constants (section 5.3). The
# `framebind.` channel prefix is reserved for the framework's own crates, whose names start with
# `framebind-`, so an outside plugin uses its own.
[package.metadata.framebind]
kind = "plugin"
channel = "com.example.battery"
sensitive = false
max-message = 64

# The battery plugin's Rust half: a typed API over the `com.example.battery` channel. Its native half is
# `plugins/battery/android` (Kotlin `dev.framebind.plugin.battery.BatteryPlugin`).
[dependencies]
framebind-core = { path = "../../../crates/framebind-core" }

[dev-dependencies]
# Tests build an `App`, whose text painter needs a font.
framebind-text = { path = "../../../crates/framebind-text" }
```

`plugins/battery/rust/src/lib.rs` (not compiled: no `plugins/battery` exists in the workspace; modelled on `plugins/demo/rust`):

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

`BatteryPlugin.kt` below is compiled and tested (see the end of this section). `build.gradle.kts` and the manifest are not compiled: they are modelled line by line on the demo's. Build the module with `scripts/build-android.sh debug` before you rely on it.

`plugins/battery/android/build.gradle.kts`, as the demo's with its own namespace:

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

`ACTION_BATTERY_CHANGED` is a sticky broadcast, so the receiver gets the current level at once: the first event arrives right after Rust starts listening.

This class is compiled and tested: `:plugin-demo`'s tests hold it word for word (`plugins/demo/android/src/test/java/dev/framebind/plugin/battery/BatteryPlugin.kt`), and `BatteryPluginGuideTest` beside it checks it against this block, then answers an unknown method, a level call with a payload and a level call after `onDetach` through the test fixtures of §8. The level and the broadcast reach Android services, so only a device runs them.

### 5.4 Register both halves

These are build-configuration changes. For a plugin in this repository, agree them in an issue first (rule 4 in `AGENTS.md`).

1. `Cargo.toml`: add `"plugins/battery/rust"` to the workspace `members`.
2. The app's views crate: `plugin-battery = { path = "../../plugins/battery/rust" }` under `[dependencies]`.
3. `android/settings.gradle.kts`, beside the demo plugin:

   ```kotlin
   include(":plugin-battery")
   project(":plugin-battery").projectDir = file("../plugins/battery/android")
   ```

4. `android/gallery/build.gradle.kts`, in `dependencies`: `implementation(project(":plugin-battery"))`.
5. `MainActivity`: `override val plugins = listOf(DemoPlugin(), BatteryPlugin())`, with `import dev.framebind.plugin.battery.BatteryPlugin`.
6. `android/gallery/framebind-app.properties` (or your app's own file), beside the demo's two `plugin.*` lines: the plugin's Gradle module and Kotlin class. The build's plugin-list check matches each plugin crate against these keys and fails when one has no entry:

   ```properties
   plugin.plugin-battery.module = :plugin-battery
   plugin.plugin-battery.class = dev.framebind.plugin.battery.BatteryPlugin
   ```

   The key's middle part is the crate's package name (`plugin-battery`). For a Kotlin half published to a Maven repository, `.module` names its `group:name` without a version (`plugin.framebind-plugin-https.module = dev.framebind:plugin-https`), and the app module declares the dependency itself (`implementation("dev.framebind:plugin-https:<version>")`); the build adds no dependency from this key. There is no `permission.*` key to add here. A plugin that needs a permission adds its key (`permission.<full name> = true`, section 3).

7. The app module's `build.gradle.kts`: `testImplementation("junit:junit:4.13.2")`, if it has none. For each `plugin.*` entry the Gradle plugin generates a unit test (`generatePluginMetadataDebug`, run by `:<module>:testDebugUnitTest`) that the Kotlin class loads, implements `Plugin`, and declares the constants `CHANNEL`, `MAX_MESSAGE_BYTES` and `SENSITIVE` (section 3) equal to the crate's `[package.metadata.framebind]` values (a generated `FramebindPluginMetadata` object holds those as constants, and `FramebindPluginMetadataCheck.assertMatches` makes the comparison). It reads the constants off the class, so `BatteryPlugin` is compared with no code from you, and so is a plugin whose constructor takes arguments (an allowed host, say). A plugin class without the constants fails the test, naming the class and the constant. An app that has plugin entries and does not declare JUnit fails `testDebugUnitTest` before the tests run, naming the entry. The generator writes no plugin code and no plugin list; step 5 stays by hand ([reference](../reference/framebind-android.md#manifest-requirements)).

**A published plugin.** A plugin whose halves come from registries, such as the HTTPS plugin, is registered with the same files and no project path:

1. The app's views crate depends on the crate by version: `framebind-plugin-https = "<version>"`.
2. The app module's `build.gradle.kts` depends on the Kotlin half by its coordinate: `implementation("dev.framebind:plugin-https:<version>")`. Gradle's `settings.gradle.kts` includes nothing for it.
3. `framebind-app.properties` names the coordinate without a version, the class, and the permission the module's manifest declares:

   ```properties
   plugin.framebind-plugin-https.module = dev.framebind:plugin-https
   plugin.framebind-plugin-https.class = dev.framebind.plugin.https.HttpsPlugin
   permission.android.permission.INTERNET = true
   ```

   The build checks the key's form (a Gradle project path such as `:plugin-https`, or a Maven `group:name` whose two parts each start with a letter or digit) and adds no dependency from it; the version stays in the app module's own line. `checkPluginList` finds the crate in `cargo metadata` whether it comes by path or from a registry.
4. An app that requests `INTERNET` names a network security config on `<application>` and sets `android:usesCleartextTraffic="false"`; `checkNetworkConfig<Variant>` checks the file (no clear text, no user CAs outside a debuggable variant's `debug-overrides`; [reference](../reference/framebind-android.md#manifest-requirements)).
5. The activity lists `HttpsPlugin(setOf("api.example.com"))`, or `HttpsPlugin()`, which reads the allowed hosts from a `<meta-data android:name="dev.framebind.plugin.https.ALLOWED_HOSTS" android:value="api.example.com"/>` inside the app manifest's `<application>` (entries split at `,`); the Rust side's `HttpsConfig::allowed_hosts` lists the same hosts.

The generated metadata test reads `CHANNEL`, `MAX_MESSAGE_BYTES` and `SENSITIVE` off the class named by `.class`, from the unit tests' classpath. In this repository the HTTPS plugin is registered by project path; no build here takes it from a Maven repository.

### 5.5 Use it from a screen

In a screen's build (so the call and the listener belong to the screen):

```rust
let percent = signal(None::<u8>);
let _call = plugin_battery::level(move |r| percent.set(r.ok().map(|b| b.percent)));
plugin_battery::on_level(move |p| percent.set(Some(p)));
let line = text(move || match percent.get() {
    Some(p) => format!("Battery: {p}%"),
    None => "Battery: unknown".to_owned(),
});
```

When the screen is popped, the call (if still pending) is cancelled and the listener goes; the last listener leaving makes the Kotlin side unregister its receiver.

## 6. Threading rules

Rust:

- `Channel::call`, `call_signal`, `listen` and `blocking` run on the UI thread, inside the runtime. Callbacks and listeners run on the UI thread, inside the scope the call belongs to.
- `BlockingChannel::call` and `call_with` run on any thread but the UI thread. `CancelToken::new`, `cancel` and `is_cancelled` run on any thread, the UI thread included.
- `PluginBridge` (from `App::plugin_bridge`) is thread-safe; tests use its `reply` and `event` to play the native side.

Kotlin:

- `onAttach`, `onUnrun`, `onDetach` and `onForeground` run on the main thread.
- With `runsOnMain = true`, `onCall`, `onCancel`, `onListen` and `onUnlisten` run on the main thread too. Do not block it: hand slow work to a thread of your own and answer from there (`PluginCall` and `PluginHost.emit` are safe from any thread).
- With `runsOnMain = false` (milestone 2.5 part B), each plugin has threads of its own, named `plugin-bg`, at most `concurrency` at once, so a plugin blocked in `onCall` holds back no other plugin. Its `onCancel`, `onListen` and `onUnlisten` run on the bridge's one `plugin-control` thread, shared by every background plugin and by every `PluginHost.schedule` block.
- **The order that holds for one background plugin.** With `concurrency` 1 its `onCall`s run one at a time, in arrival order; a call that blocks still holds back this plugin's later calls. Above 1 its `onCall`s have no order among themselves. In both cases its `onCancel`, `onListen` and `onUnlisten` run in arrival order among themselves, and `onListen` and `onUnlisten` as balanced pairs until the activity is destroyed (at shutdown a Listen that ran may get no Unlisten; `onDetach` is where to release what `onListen` took): a Listen that has not started on `plugin-control` when its Unlisten arrives is dropped together with it, so the plugin sees neither, and a Listen after a Listen or an Unlisten with no Listen before it is dropped (this keeps at most two of a plugin's listen and unlisten tasks waiting, `MAX_QUEUED_LISTEN_HOOKS`). A main-thread plugin gets every other Listen and Unlisten, never merged. They are **not ordered with its calls**: a hook can run before, during or after any `onCall`. So a call Rust sent after a listen may reach `onCall` before `onListen` has run, and an `emit` made there is then dropped. A main-thread plugin keeps one order for all four.
- **Hooks and scheduled blocks share one thread and must return promptly.** One plugin's slow hook or block delays every other plugin's cancels and listens; nothing enforces it. Slow work goes to the plugin's own threads.
- **Cancel and `onCall`.** `onCancel` can run before the call's `onCall` started; that `onCall` is then skipped and, on a sensitive call (or any call of a sensitive plugin), its payload wiped at once. If it runs while `onCall` runs, the payload stays intact until `onCall` returns, then a sensitive payload is wiped. The call is already `isCancelled` when `onCancel` runs. Work kept per call for `onCancel` to stop: **register it, then check `call.isCancelled`**, and stop at once if it is true (a cancel that came before the registration has already run its `onCancel`). That registry is used from the pool thread and from `plugin-control` at once, so it must be thread-safe (a `ConcurrentHashMap`, say).
- **Answering wipes.** On a sensitive call (or any call of a sensitive plugin), any answer of a background plugin (`reply`, `error`, `unknownMethod`, `badMessage`) zero-fills the payload as it is sent, even while `onCall` still reads it: finish reading the payload before you answer, and reply with a copy, never with `payload` itself. The "never under a running `onCall`" rule covers cancels and shutdown only.
- `onDetach` may run while a background `onCall` is still running (the bridge waits at most 2 s for all its threads together, `plugin-control` included, and holds the main thread for that time, so an `onCall` that blocks can delay the end of an activity by as long). Make `onDetach` stop your own threads. The bridge does not interrupt an `onCall`: one that never returns keeps its payload, and a hook or block stuck on `plugin-control` past the budget leaves its daemon thread behind.

## 7. Security rules

- **Validate every message on receipt**, on both sides. In Kotlin, decode the payload in a `try` around `MessageReader`, call `finish()`, check ranges, and answer `badMessage()` for anything wrong. In Rust, check lengths, ranges and trailing bytes and turn failures into `BadMessage`. The other side is hostile until checked.
- **Never log payloads**, on either side, nor anything decoded from them. Kotlin never logs at all in this project. `Debug` of anything holding a payload shows lengths only, and no length for a payload that knows it is sensitive.
- **Error messages are not data.** `call.error(code, message)` carries a short fixed text, never a payload, a secret or user text.
- **Say on both sides that a channel carries secrets** (`Channel::secret`, `sensitive = true`), write secrets with `Writer::sensitive()`, and do not copy a secret `Payload` into a `Vec` or `String` you keep.
- **Least privilege.** Request only the Android permissions the feature needs, at the moment it needs them, through `PluginHost.requestPermissionState` (section 10) or `requestPermission`. A new permission needs a `permission.*` key in the app's `framebind-app.properties`.
- **Cap what you send.** Choose a small `max_message` and cap strings on the Kotlin side so a reply never fails the Rust checks (the demo cuts each string to 256 UTF-8 bytes).

### Text that leaves the app

A plugin that hands text to the system (a notification, a live status) puts it outside the app, where the lock screen, other apps and the system's own history can show it. The docs of each such field say so, and say never to put secret or private data in it.

- **Check each text on both sides.** In Rust, `framebind_core::plugin::check_outside_text(text, max_bytes)` before the text is sent; in Kotlin, `OutsideText.checkOutsideText(text, maxBytes)` after it is read, answering `badMessage()` for a fault. A title also needs `shows_something` (`OutsideText.showsSomething`). Both sides refuse the same characters, listed in `plugins/outside-text-vectors.txt`.
- **Take a `LockScreen`** (`framebind_core::plugin::LockScreen`) and leave its default, `Hidden`. Say in the plugin's docs what each mode does on each system. The enum may grow, so a `match` on it has a last arm, which does what `Hidden` does.
- **On Android, build the notification from `NotificationParts`** (`dev.framebind.host.plugin`): the app's icon from the manifest entry you name, the intent that opens the app, and the lock screen's part. It does not call `setLocalOnly(true)`, which keeps a notification off a paired watch: set it on the builder.
- **On Android, remove a notification through `NotificationRemovals`** (`dev.framebind.host.plugin`) when your plugin promises that nothing stays. From Android 16 QPR2 a `NotificationManager` drops a repeated cancel without a word, so `TaggedNotifications` posts through the application's one manager and takes a new one for each removal. `NotificationRemovals` keeps a removal owed until its cancel returned, and `RemovalRetry` makes a failed one again, on a thread you name. Do not ask the system's list whether one is gone: it keeps a cancelled one that the user snoozed. Make one of each for the process, not for each activity.
- **On Android, post a notification through `NotificationRemovals.post`.** Android drops an update without a word when the app, with all its plugins, posts more than 5 a second. `PostGate` spaces the posts of the process; `post` returns before one that waits, so your plugin's next call is not held up, and tells you when it was made. Ask `hasRoomFor(id)` before a new one: past 25 (Android 11) or 50 of an app Android shows nothing, and says nothing.

## 8. Testing the Rust half with `TestNative`

`framebind_core::plugin::TestNative` is a fake native side: install it on an `App`, answer calls with a function, and read what Rust sent. Tests live in the crate, in `src/tests.rs` (declared with `mod tests;` in `lib.rs`). These are the battery plugin's tests, run against the current API:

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

`framebind-test` (a dev-dependency) has the checks every plugin crate repeats: `plugin::assert_channel_contract` ties the crate's `[package.metadata.framebind]` table to its `Channel`, `plugin::assert_channel_limit` checks the message limit, `plugin::assert_no_logging` scans the crate's sources for printing and logging calls, and `wire_vectors` reads a `wire-vectors.txt` with one strict hex rule. `TestApp::bare`, `install_announcing_native`, `deliver_plugins`, `plugin::sent_calls` and `plugin::delivered` cover the set-up. The battery plugin's tests above build their `App` by hand to show what `TestNative` does; [testing.md, section 8](testing.md#8-plugins) and the [`framebind-test` reference](../reference/framebind-test.md#plugin-checks) show the checks, and the crates under `plugins/` use them.

What each piece does:

| Call | Effect |
| --- | --- |
| `TestNative::install(&mut app)` | Sets the fake as the app's native side and returns it (`Arc<TestNative>`). |
| `native.answer(channel, \|method, payload\| ..)` | Answers every later call on that channel at once with `Ok(bytes)` or `Err(PluginError)`. |
| `native.take()` | What Rust sent since the last take: `Outgoing::Call { id, channel, method, sensitive, payload }`, `Cancel { id, channel }`, `Listen { channel }`, `Unlisten { channel }`. |
| `app.plugin_bridge().reply(id, result)` | Answers one call by hand (for a call you took, or a late reply after a cancel). |
| `app.plugin_bridge().event(channel, event, bytes)` | Plays an event; false when nobody listens. |
| `app.deliver_plugin()` | Runs the waiting callbacks and listeners, as each frame does. Nothing reaches a callback before it. |
| `app.update(\|\| ..)` | Runs code inside the runtime: calls, `scope.dispose()`, `handle.cancel()`. |

**Calls made while the root is built.** `App::new` builds the root view before any native side exists, so calls made in that build are held. `TestNative::install` sends them at once, before you can set an `answer`: they are recorded but not answered. Take them and reply by hand, as `examples/widget-pack/src/tests/mod.rs` does for its badge:

```rust
let native = TestNative::install(&mut app);
let sent = native.take();
let [Outgoing::Call { id, .. }] = sent.as_slice() else { panic!("one call: {sent:?}") };
assert!(app.plugin_bridge().reply(*id, Ok(reply(73, true))));
app.frame(0); // the frame delivers it
```

Without any native side, the first delivery answers held calls `Missing`; test that path too.

Also test: a cancel reaches the native side (`handle.cancel()` inside `app.update`, then `native.take()` holds `Outgoing::Cancel`) and a late reply after it is dropped (`slow_sends_its_duration_and_cancel_reaches_the_native_side` in `plugins/demo/rust/src/tests.rs`); and that a view's call is cancelled when the view goes (`device_badge_cancels_its_call_when_dropped_early` in `examples/widget-pack/src/tests/mod.rs`).

**Testing the Kotlin half.** `:host` ships test fixtures (a `testFixtures` source set; decision 23 of the milestone 2.5 spec, R-PKG-5) that exist only for tests and never in the app. A plugin module adds two test dependencies to its `build.gradle.kts`:

```kotlin
dependencies {
    testImplementation(testFixtures(project(":host")))
    testImplementation("junit:junit:4.13.2")
}
```

The host's Maven publication, `dev.framebind:host`, includes the fixtures. A build that takes the host from a Maven repository instead of a `:host` project names them by the host's coordinates:

```kotlin
dependencies {
    testImplementation(testFixtures("dev.framebind:host:0.1.0"))
    testImplementation("junit:junit:4.13.2")
}
```

The fixtures, all in package `dev.framebind.host.plugin`:

| Name | What it does |
| --- | --- |
| `PluginTesting.forTest(plugin, id, method, payload) { answer -> }` | A real `PluginCall`, built as the bridge builds one for `plugin`: it reads the plugin's `runsOnMain`, `sensitive`, `maxMessage` and `channel`. Its first answer reaches the lambda as a `PluginAnswer`, on the answering thread; later answers are ignored. A sensitive call's payload and reply array are zero-filled as the bridge does it (on the answer for a background plugin, after `onCall` for a main-thread one, on a cancel, never under a running `onCall`). A payload over `maxMessage` throws `IllegalArgumentException`: the bridge answers that call "too large" without running `onCall`. |
| `PluginTesting.runOnCall(plugin, call)` | Runs `onCall` as the bridge does: not at all when the call was cancelled first (returns false); a throw answers a plugin error, code -1, with the exception's class name. Run it on a thread of your own to cancel while `onCall` runs. |
| `PluginTesting.unrunForTest(plugin, call)` | What the bridge does as it shuts down with `call` still waiting for a thread: runs `onUnrun`, drops any answer and zero-fills the payload. Then call `plugin.onDetach()` yourself. |
| `TestRetryTimer` | A `RetryTimer` for a `RemovalRetry` whose time is the test's: `delays`, `runDue()`. |
| `TestGate`, `FakeNotifyingApp`, `FakeNotificationService` | A `PostGate` on the test's time (`fill()` makes the next post wait, `run()` makes what waits), and Android's notification service with its rate, its most notifications and the client's throttle. |
| `PluginTesting.cancelForTest(call)` | What the bridge does before `onCancel`. An unanswered call becomes `isCancelled`, later answers are dropped, a sensitive payload is wiped; an answered call does not change, as the bridge has forgotten it. Then call `plugin.onCancel(call.id)` yourself. |
| `PluginAnswer` | `Reply(payload)` (a copy taken before the wipe; equal when the bytes are; `toString` shows the length only), `Error(code, message)`, `UnknownMethod`, `BadMessage`, and `TooLarge` (a reply over `maxMessage`, which the bridge does not send). |
| `WireVectors.text()` | The text of the plugin's shared vectors, `wire-vectors.txt` beside its `android/` folder, read as UTF-8 from the path in the system property `framebind.wireVectors` (`WireVectors.PROPERTY`). A plugin module in this repository sets it by applying `android/gradle/wire-vectors.gradle.kts` after its `plugins` block, with `apply(from = "../../../android/gradle/wire-vectors.gradle.kts")`; the script also declares the file as an input of the module's test tasks, so an edit of it runs the tests again. Without the script it throws `IllegalStateException`. The Live Updates, HTTPS, connectivity and file picker plugins read their vectors this way. |
| `WireVectors.sections(text = text())` | The vectors in the three-part form: `Sections(valid, invalid)` of `Line(method, middle, last)`; a line with another number of parts throws `IllegalArgumentException`. |
| `WireVectors.hexBytes(hex)` | Plain lowercase hex to bytes; empty is no bytes; no `-` or `{n}`. |
| `WireVectors.hexField(value)` | Hex that may hold `-` for none, and `{n}` after a byte for that byte n times in all, up to `MAX_EXPANDED_BYTES` (64 MiB). |
| `WireVectors.hexText(bytes)` | Bytes to lowercase hex, `-` for none. |
| `PluginTesting.isZeroFilled(bytes)` | Whether every byte is 0: the check of a wiped array. |
| `MainSources` (`files()`, `loggingCalls()`, `loggingIn()`, `stripComments()`) | The no-logging scan of the module's `src/main` (guideline 70): a `NoLoggingSourceTest` asserts `loggingIn(files())` is empty. |
| `ReleasePublication(...)` | A published module's Maven Central checks (its listing and POM), reading the system properties `android/gradle/release-publication.gradle.kts` sets. |
| `TestPluginHost(scheduleLimit = 1_024)` | A `PluginHost` for `onAttach`. `activity` throws `UnsupportedOperationException`. `listen(plugin)` and `unlisten(plugin)` do what the bridge does when Rust's first listener comes and its last one leaves (`isListening`, then `onListen` or `onUnlisten`). `emit` records each event in `events` with a copy and `whileListening`, whether Rust was listening at that moment (and zero-fills your array, as the bridge does). `requestPermission` and `startForResult` record each request in `permissionRequests` and `activityResultRequests` for the test to `answer`. `permissionState` answers what `setPermissionState(permission, state)` scripted (`DENIED` when nothing is; `BLOCKED`, which no check answers, throws `IllegalArgumentException`), and `requestPermissionState` records each request in `permissionStateRequests` for the test to `answer(state)`: the bridge's declared check and `BLOCKED` rule are not played. `schedule` records the block, and throws `RejectedExecutionException` with `scheduleLimit` blocks waiting (a constructor parameter, 1,024 by default, as the bridge's `MAX_SCHEDULED_BLOCKS`); `scheduledDelays` lists the waiting ones, and they run only when the test calls `runScheduled()`, shortest delay first, skipping any whose `Future` was cancelled. |

This test from `plugins/demo/android/src/test/java/dev/framebind/plugin/demo/PluginFixturesExampleTest.kt` is copied here word for word; `DoublerPlugin` (a background, sensitive plugin whose method 2 sets a 1 s deadline with `schedule`) and the `answers` queue are declared in that file:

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

Where the fixtures differ from the bridge:
- Every `emit` is recorded. The bridge drops one while Rust is not listening, and one over `maxMessage`. Check `whileListening` on each event: an event emitted with it false (in `onAttach`, say) is lost on a device.
- Callbacks run on the test's thread, not the main thread.
- There is no activity and no detach: after `onDetach`, `schedule` still records blocks and `runScheduled()` runs them, where the bridge drops them.
- `runScheduled()` runs every waiting block at once, so a test checks the order of deadlines, not the time between them.

Code that touches Android classes cannot run on the JVM, where `android.jar`'s stubs throw. `DemoPlugin` creates its main-looper `Handler` lazily, so `DemoPluginTest` covers its failure method, its two bad-message cases, its method 4 (through `setPermissionState` and `permissionStateRequests`), an unknown method and a cancel of an unknown id. Its device info, its slow reply with a valid duration and its tick post to that `Handler`, so they are checked on a device. See [testing.md](testing.md) for the full check list.

## 9. Known limits and what is planned

- **Hand-written encoding.** Both halves encode and decode by hand, so they can drift. A code generator that writes both halves from one interface description is planned (roadmap item 3).
- **Only the plugin crate's table is compared automatically.** The generated unit test compares the Kotlin class's constants with the crate's `[package.metadata.framebind]`; a Rust unit test of the crate ties the table to its `Channel`, and nothing writes that test for you.
- **One platform half for each system.** This guide's example has the Kotlin half for Android. On the iPhone, the Mac, Linux and Windows the half is written in Rust ("A platform half written in Rust" in section 4; the HTTPS plugin's Apple half is the example).
- **No embedded native views** (a map, a web view) (roadmap item 4).

The roadmap with each item's plan is `2026-11-13-components-plugins-future`.

## 10. A plugin that needs a permission

A runtime permission belongs to the one plugin that needs it: the plugin declares it in its own manifest, so an app carries only the permissions of the plugins it adds, and asks for it from its Kotlin half. Its Rust half reads the answer as a `framebind_core::plugin::PermissionState`: `Granted`; `Denied` (not granted, and a request may show the system's dialog); `Blocked` (refused, and the system shows no dialog any more: only the app's settings page changes it); `NotDeclared` (the app's merged manifest lacks the permission: a build mistake, answered without asking). The demo plugin's method 4 is the worked example, for `POST_NOTIFICATIONS`.

**The manifest line.** The plugin's `AndroidManifest.xml` declares the permission, as [the demo's](../../plugins/demo/android/src/main/AndroidManifest.xml) does:

```xml
<uses-permission android:name="android.permission.POST_NOTIFICATIONS" />
```

**The `permission.*` key.** The app's `framebind-app.properties` lists it, or the build fails (section 3, "The permission list"); the gallery's file has `permission.android.permission.POST_NOTIFICATIONS = true`.

**The two Kotlin methods.** `PluginHost` (in `dev.framebind.host.plugin`) has two methods that answer a `PermissionState` code (`GRANTED` 1, `DENIED` 2, `BLOCKED` 3, `NOT_DECLARED` 4; the constants of the Kotlin object `PermissionState`, listed once in `plugins/permission-states.txt`, which the Rust and Kotlin tests both read):

- `permissionState(permission): Int` (any thread) reads the state without asking: `NOT_DECLARED` when the app's merged manifest does not request the permission (the bridge reads the requested set once, as it starts), else `GRANTED` or `DENIED`. It never answers `BLOCKED`: Android does not tell a permission never asked for from one refused for good without a request.
- `requestPermissionState(permission) { state -> }` (any thread; the result runs once on the main thread) answers `NOT_DECLARED` without asking, `GRANTED` at once when the permission is granted, and otherwise shows the system's dialog and answers `GRANTED`, `DENIED` or `BLOCKED`. It reads `shouldShowRequestPermissionRationale` before and after the request: a refusal reads `BLOCKED` when the rationale reads false after it and either read true before it (a second refusal) or the host's record holds an earlier refusal of the permission; any other refusal reads `DENIED`, a dialog dismissed on the first ask and an interrupted request among them. The record is one entry per refused permission name in a private preferences file of the host (names only, gone with an uninstall), so a permission blocked before a restart reads `BLOCKED` at its next request; a grant clears its entry. The result never runs after `onDetach`, and while every request code is pending it runs at once with `DENIED`.

The limit: a permission the user blocked in the system settings, and never refused through `requestPermissionState` (a refusal through the older `requestPermission`, which answers a `Boolean`, is not recorded), reads `DENIED` until one request answers it, and that request, which shows no dialog, reads `DENIED` too. A grant seen only through `permissionState` leaves an earlier refusal in the record, so after a later revoke in the system settings a dismissed dialog reads `BLOCKED`.

The demo's Kotlin half answers method 4 with them, its payload `bool ask` and its reply one byte, the state's code. From `plugins/demo/android/src/main/java/dev/framebind/plugin/demo/DemoPlugin.kt`:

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

`stateReply(state)` is `MessageWriter().u8(state).finish()`. `DemoPluginTest` checks that this block is the file's code word for word. **A permission newer than the app's minimum API.** `POST_NOTIFICATIONS` exists from API 33, and the template's `minSdk` is 30. Below API 33 Android does not know the permission and refuses a request for it without a dialog, so the base would read a refusal there while notifications post by default. A plugin branches on the API level before it reads or asks: the demo answers `GRANTED` without asking below API 33 (`sdkLevel < RUNTIME_PERMISSION_API`, its first check after the payload and the host; `sdkLevel` is `Build.VERSION.SDK_INT`, taken as a constructor parameter so a JVM test can set it). A plugin whose capability has a setting of its own on older versions answers from that setting there instead (the Live Updates plugin reads `areNotificationsEnabled` below API 33).

**`PermissionState::from_wire`.** The Rust half offers `access(on_reply)` and `request_access(on_reply)`, each replying `Result<PermissionState, PluginError>`, and reads the byte with `PermissionState::from_wire`, which refuses every other byte, 0 among them, as `PluginError::BadMessage` (see `plugins/demo/rust/src/lib.rs`, `decode_state`). `PermissionState` is `#[non_exhaustive]`, so a `match` on it ends with a `_` arm.

**`open_app_settings()` on `Blocked`.** Only the app's settings page changes a blocked permission. Show a way there, such as a button whose handler calls `framebind_core::open_app_settings()`, which queues the host's request to open the app's page of the system settings (it answers `ActionError::Background` in the background):

```rust
let access = signal(None::<PermissionState>);
let _call = framebind_plugin_demo::request_access(move |r| access.set(r.ok()));
// In the handler of a button shown while `access` reads Some(PermissionState::Blocked):
let _ = framebind_core::open_app_settings();
```

When the user comes back, ask again with `access` (a read) or `request_access`.

**What an Apple and a desktop half answer.** iOS has no permission names: an Apple half maps its capability's own authorization status to the same four states. A platform with no runtime permissions answers `Granted`, as a desktop half does. The demo plugin's halves do both (`plugins/demo/apple`, `plugins/demo/desktop`). Where no half serves a channel, its calls answer `PluginError::Missing`.
