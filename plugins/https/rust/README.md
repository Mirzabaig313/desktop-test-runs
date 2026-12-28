# framebind-plugin-https

The HTTPS plugin for Framebind apps. An app sends a request from a worker thread with a cancel token
and gets back a status, the response headers it asked for and a body, over the platform's own HTTPS
stack. This crate is the Rust half of the plugin.

## What it does and does not do

- **HTTPS only.** A request carries a full `https://` URL.
- **Allowed hosts.** A request goes only to a host and port the app lists in `HttpsConfig`. There is
  no wildcard, and an IP literal is refused.
- **Paths.** A path with a `.` or `..` segment, also written with `%2e`, is refused, as a URL parser
  can resolve it and send another path than the one checked. A dot inside a segment
  (`/.well-known/`) is accepted.
- **Headers.** A request that names `Host`, `Content-Length`, `Transfer-Encoding`, `Connection` or
  `Expect` is refused. The platform writes the first four itself. libcurl, which the Linux half
  uses, answers a server's 417 to an `Expect` by sending the request again with its body.
- **No redirects, no response cache and no cookie store.** The platform half refuses a call while
  the platform is set up to store cookies or responses.
- **Limits.** A bound for the connect step (DNS, TCP and the TLS handshake), a deadline for the
  whole request and a body cap, each set by the app within the framework's caps.
- **Cancellation.** A waiting call ends with `HttpsError::Cancelled` when its `CancelToken` is
  cancelled, for example on sign-out or lock. The request may have reached the server by then.
- **Wiped.** The Rust half wipes the URL, header values and bodies it holds, and refuses and wipes a
  reply that does not decode. The Android half overwrites the byte arrays it owns. The URL and
  header values it turns into `String`s cannot be wiped.
- **Nothing is logged.**

All of these checks run before any I/O, in this crate and again in the platform half.

## Platform halves

| Platform | Half |
| --- | --- |
| Android | The Kotlin class `dev.framebind.plugin.https.HttpsPlugin`, published as `dev.framebind:plugin-https`, over `HttpsURLConnection` |
| iPhone, Mac Catalyst, macOS | `framebind-plugin-https-apple`, over `NSURLSession` |
| Linux, Windows | `framebind-plugin-https-desktop`, over libcurl and WinHTTP |

With no half registered, `Https::send` returns `HttpsError::Unavailable`.

A half written in Rust uses the module `platform`, which an app does not call. `accept` reads a
request and repeats every check `Https::send` makes, against the half's own `AllowedHosts`.
`ReplyWriter` writes the reply, and `ErrorCode` names the error codes. Treat every request as
hostile, as any crate of an app can write to the channel.

## What an Android app has to know

- **Process-wide settings.** The process-wide TLS defaults
  (`HttpsURLConnection.setDefaultSSLSocketFactory`, `setDefaultHostnameVerifier`) decide the
  plugin's trust, and an installed `java.net.Authenticator` can answer a 401 with a second request
  that carries an `Authorization` header. Any code in the process can set them, a third-party SDK
  included. The plugin does not detect them, so an app must keep all three unset.
- **Headers the platform adds.** With no `User-Agent` in the request it sends one with the device's
  model and build, so set your own if that matters. With no `Accept-Encoding` it asks for gzip and
  decompresses the body, which hides `Content-Encoding` and `Content-Length` from the kept headers.
  On a `POST`, `PUT`, `PATCH` or `DELETE` with no body it sends `Content-Length: 0` and, unless the
  request names one, `Content-Type: application/x-www-form-urlencoded`.
- **Proxy.** The device's proxy settings apply. TLS stays end to end to the host.
- **Calls at once.** `HttpsPlugin` runs up to its `concurrency` calls at once (2 by default, 1 to
  8), and the wait for a free thread counts toward a call's deadline. A stalled DNS lookup holds its
  thread, also after a cancel, so as many stalled lookups as the concurrency hold up every later
  call.
- **Busy.** A call that has to wait is queued when no payload bytes wait, or when the waiting bytes
  plus its own encoded request stay within 16 MiB. Otherwise it is answered `HttpsError::Busy` at
  once, with nothing sent. With one 10 MiB upload waiting, a second one is `Busy`.
- **Memory.** One call holds up to about 4 times its body cap (about 134 MB at the 32 MiB cap),
  times the concurrency. Choose `HttpsConfig::max_body_bytes` and the concurrency to fit the app's
  Java heap.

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

   For the published artifact, `.module` is its `group:name` with no version, which stays in the app
   module's own dependency line. For a module in the same Gradle build, `.module` is its Gradle
   path, `:plugin-https`.

   The module's manifest declares `INTERNET`, so the build refuses an app without the permission
   key.
4. The app's manifest sets `android:networkSecurityConfig` and
   `android:usesCleartextTraffic="false"` on `<application>`.
5. The activity's `plugins` list holds `HttpsPlugin(setOf("api.example.com"))`.

The Gradle plugin then checks that the plugin entry matches this crate, and that both halves declare
the same channel, message limit and sensitive flag.

## Example

The example also needs `framebind-core` and `zeroize` as dependencies.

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

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
