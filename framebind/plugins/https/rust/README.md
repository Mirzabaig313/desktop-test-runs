# framebind-plugin-https

The HTTPS plugin for Framebind apps. An app sends a request from a worker thread with a cancel
token and gets back a status, the response headers it asked for and a body, over the platform's
own HTTPS stack.

This crate is the Rust half of the plugin. It holds the requests, their checks, the wire to the
platform half and the strict decoder of the platform half's reply.

## What it does and does not do

- HTTPS only: a request carries a full `https://` URL.
- Allowed hosts: a request goes only to a host and port the app lists in `HttpsConfig`, never to
  an IP literal, and an entry names one host with no wildcard.
- Paths: a path with a `.` or `..` segment, written plainly or with `%2e` (`/a/../b`,
  `/%2e%2e/b`), is refused before any I/O, since the platform's URL parser can resolve it and
  send another path than the one checked. A dot inside a segment (`/.well-known/`) is accepted.
- Headers: a request that names `Host`, `Content-Length`, `Transfer-Encoding`, `Connection` or
  `Expect` is refused before any I/O. Only the platform writes the first four; a server's 417 to
  an `Expect` makes libcurl, the Linux half's stack, send the request again with its body.
- No redirects, no response cache and no cookie store: the platform half refuses a call while
  the platform stores cookies or responses.
- A connect bound (DNS, TCP and the TLS handshake), a whole-request deadline and a body cap, each
  set by the app within the framework's caps.
- Cancellation: a call waiting for its reply ends with `HttpsError::Cancelled` when its
  `CancelToken` is cancelled, for example on sign-out or lock.
- A sensitive channel, `framebind.https`. The Rust half wipes the URL, header values and bodies
  it holds when they drop, and refuses and wipes a reply that does not decode. The Android half
  zero-fills the byte arrays it owns (the request, the body and the reply buffers); the URL and
  header values it turns into `String`s cannot be wiped.
- Nothing is logged, on either side.

## Platform halves

The Android half is the Kotlin class `dev.framebind.plugin.https.HttpsPlugin`, published as
`dev.framebind:plugin-https`. It uses the platform's `HttpsURLConnection` and its trust.

The crate's API names no platform. The channel, the wire, the platform half's error codes and
the shared wire vectors are one contract, and a half for another platform answers on the same
channel and wire. Where no half is registered, `Https::send` returns `HttpsError::Unavailable`.

### Writing a platform half in Rust

A platform half written in Rust uses the module `platform`, which an app does not call:
`decode_request` reads a request off the channel strictly, `WireRequest::check` repeats every
check `Https::send` makes against the half's own `AllowedHosts` and the framework's caps,
`WireRequest::url` gives the URL to send once the check passed, `ReplyWriter` hands the reply
on in one buffer and refuses a status, a kept value or a body the wire does not allow, and
`ErrorCode` names the codes 1 to 7 with their fixed messages. The half treats every request as
hostile, since any crate of an app can write to the channel: a request that does not decode or
fails the check is answered `ErrorCode::Refused` before any connection.

### What an Android app plans for

- **Process-wide settings.** The platform copies its process-wide TLS defaults
  (`HttpsURLConnection.setDefaultSSLSocketFactory`, `setDefaultHostnameVerifier`) into each
  connection, so they decide the plugin's trust, and an installed process-wide
  `java.net.Authenticator` can answer a 401 with a second request that carries an
  `Authorization` header. An app keeps all three unset (any code in its process can set them, a
  third-party SDK included); the plugin does not detect them.
- **Headers the platform adds.** A `User-Agent` with the device's model and build when the
  request names none, so an app that cares sets its own; `Accept-Encoding: gzip` when the
  request names none, with a decompression that hides `Content-Encoding` and `Content-Length`
  from the kept headers; and on a `POST`, `PUT`, `PATCH` or `DELETE` with no body,
  `Content-Length: 0` and, unless the request names one,
  `Content-Type: application/x-www-form-urlencoded`.
- **Proxy.** The device's proxy settings apply; TLS stays end to end to the host.
- **Calls at once.** `HttpsPlugin` runs up to its `concurrency` calls at once (2 by default, 1
  to 8). A DNS lookup that waits on the resolver holds its thread, and a disconnect does not end
  it, so as many stalled lookups as the concurrency hold every later call until one returns; the
  wait counts toward each call's deadline.
- **Busy.** A call that must wait while every thread is busy is queued when no payload bytes
  wait or when the waiting bytes plus its own encoded request stay within 16 MiB; otherwise it
  is answered `HttpsError::Busy` at once, with nothing sent. With one 10 MiB upload waiting, a
  second one is `Busy`.
- **Memory.** One call holds about 4 times its body cap at its worst (about 134 MB at the
  32 MiB cap), times the concurrency, with no budget shared across calls: size
  `HttpsConfig::max_body_bytes` and the concurrency to the app's Java heap.

## Registering the plugin in an Android app

1. The app's Rust crate that holds its views depends on `framebind-plugin-https`.
2. The app module depends on the Kotlin half: the published artifact with
   `implementation("dev.framebind:plugin-https:<version>")`, or the Gradle module
   `:plugin-https` in the same build with `implementation(project(":plugin-https"))` and
   `include` and `projectDir` in its settings.
3. `framebind-app.properties` names the plugin and the permission:

   ```properties
   plugin.framebind-plugin-https.module = dev.framebind:plugin-https
   plugin.framebind-plugin-https.class = dev.framebind.plugin.https.HttpsPlugin
   permission.android.permission.INTERNET = true
   ```

   For the published artifact, `.module` names its `group:name` with no version; the version
   stays in the app module's own dependency line, and the build adds no dependency from this
   key. For a module in the same Gradle build, `.module` names its Gradle path,
   `:plugin-https`.

   The module's manifest declares `INTERNET`, so the build refuses an app without the
   permission key.
4. The app's manifest sets `android:networkSecurityConfig` and
   `android:usesCleartextTraffic="false"` on `<application>`.
5. The activity's `plugins` list holds `HttpsPlugin(setOf("api.example.com"))`.

The Gradle plugin then checks that the plugin entry matches this crate, and its generated unit
test compares the channel, the message limit and the sensitive flag of `HttpsPlugin` with this
crate's `[package.metadata.framebind]`.

## Example

The example needs `framebind-core` and `zeroize` as dependencies beside this crate, and runs
inside a function that returns `Result<(), ConfigError>`, as its last line shows.

```rust,no_run
use std::thread;

use framebind_core::plugin::CancelToken;
use framebind_plugin_https::{ConfigError, Https, HttpsConfig, HttpsError, Method, Request};
use zeroize::Zeroizing;

// On the UI thread, inside the runtime: one client for the app, one token per session.
let https = Https::new(HttpsConfig {
    allowed_hosts: vec!["api.example.com".to_owned()],
    ..HttpsConfig::default()
})?;
let session = CancelToken::new();

// On a worker thread: the call parks it until the reply, the deadline or a cancel.
let token = session.clone();
let _worker = thread::spawn(move || -> Result<(), HttpsError> {
    let url = Zeroizing::new("https://api.example.com/v1/items".to_owned());
    let request = Request::new(Method::Get, url)
        .header("Accept", Zeroizing::new("application/json".to_owned()))
        .keep_header("ETag");
    let response = https.send(request, &token)?;
    let _status: u16 = response.status();
    let _body: &[u8] = response.body();
    Ok(())
});

// On sign-out or lock, from any thread: a call still waiting ends with
// `HttpsError::Cancelled`.
session.cancel();
# Ok::<(), ConfigError>(())
```

## Repository-only tests

The package leaves out `tests/public_api.rs`, which reads files from the rest of the Framebind
repository. It runs there.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
