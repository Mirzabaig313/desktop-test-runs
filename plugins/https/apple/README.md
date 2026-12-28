# framebind-plugin-https-apple

The HTTPS plugin's platform half for Apple systems (iPhone, Mac Catalyst and macOS), over
`NSURLSession`. It answers the Rust half `framebind-plugin-https`.

## Registering the half in an Apple app

The app's crate depends on `framebind-plugin-https` and on this crate, and its `app!` line registers
one `HttpsHalf`:

```rust,ignore
framebind_apple::app!(|| {
    use framebind_apple::AppConfig;
    use framebind_plugin_https_apple::{DEFAULT_CONCURRENCY, HttpsHalf};
    // The hosts are constants, so `expect` stops a misspelt one at the first start.
    let https = HttpsHalf::new(&["api.example.com"], DEFAULT_CONCURRENCY)
        .expect("each host is a name, or a name and a port");
    AppConfig::new(root).platform_half(https)
});
```

`HttpsHalf::from_info_plist(DEFAULT_CONCURRENCY)` reads the allowed hosts from the bundle's
`Info.plist` key `dev.framebind.plugin.https.ALLOWED_HOSTS` instead: a string with the entries
separated by `,` and no spaces. With no such key, or a malformed value, every call is refused.

A sandboxed Mac app needs the entitlement `com.apple.security.network.client`. The plugin sends
`https` only, so it needs no App Transport Security exception.

On other systems the crate builds with the same names, and its half answers every call as with no
half (`PluginError::Missing`).

## What it does and does not do

- Each request is checked again against the half's own allowed hosts and the framework's caps,
  before any connection.
- One ephemeral `NSURLSession` per half, made at the first call that passes the checks, with no
  cookie store, no URL cache and no credential store. The half refuses every call when one of the
  three is set after all.
- Redirects are not followed: the 3xx and its body are the answer.
- Server trust is the system's evaluation with its host-name check. It also accepts a root the user
  or a device profile trusts.
- A request is sent once. For an HTTP authentication challenge (Basic, Digest, NTLM, Negotiate, and
  a proxy's 407), any answer but a cancel makes the platform send the request once more, body
  included. So the half cancels the challenge and answers the 401's or 407's status and kept headers
  with an empty body, where Android delivers the body too. A 401 with another scheme (`Bearer`)
  comes with its body. A challenge with no HTTP response (a client certificate) is refused.
- The request's deadline is the platform's idle bound, which starts again whenever data arrives. It
  bounds the connect step too, so the connect bound of `HttpsConfig` is not used.
- The body cap counts the bytes after the platform decoded a compressed body.
- At most the half's concurrency (2 by default, 1 to 8) requests run at once. A cancel ends the
  request, and the host's close ends all of them.
- The half wipes its own copies of the URL and the header values, the body, and the reply it builds.
  Foundation's own copies (the URL, the header values, the response, each received chunk) cannot be
  wiped.
- Nothing is logged.

## What an Apple app has to know

- **Headers the platform adds** when the request names none: a `User-Agent` with the app's
  executable name and CFNetwork's and Darwin's versions, `Accept-Encoding: gzip, deflate, br` with
  transparent decoding, `Accept-Language` with the user's languages, `Accept: */*`, and
  `Content-Length: 0` on a `POST` or `DELETE` with no body. An app's own `User-Agent` and
  `Accept-Encoding` replace the platform's.
- **Kept headers.** After the platform decodes a compressed body, `Content-Encoding` and the
  compressed `Content-Length` stay in the response's headers. A header the server sent twice reads
  as both values joined by `, `.
- **`Authorization`** is on Apple's list of headers the system may change or not send. A `Bearer`
  value set by an app arrives over HTTP/1.1. Other cases are not verified.
- **Process-wide state.** A class registered with `NSURLProtocol` and the shared cookie store, URL
  cache and credential store do not reach the half's session. The system's proxy, VPN and DNS
  settings apply.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
