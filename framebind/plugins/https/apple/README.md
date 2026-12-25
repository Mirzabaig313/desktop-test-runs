# framebind-plugin-https-apple

The HTTPS plugin's platform half for Apple systems (iPhone, Mac Catalyst and macOS), in Rust
over `NSURLSession`. It is the twin of the Android half, the Kotlin class
`dev.framebind.plugin.https.HttpsPlugin`, and answers the Rust half `framebind-plugin-https` on
the same channel and wire.

## Registering the half in an Apple app

The app's crate depends on `framebind-plugin-https` (the Rust half, which sends the requests)
and on this crate, and its `app!` line registers one `HttpsHalf`:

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
`Info.plist` key `dev.framebind.plugin.https.ALLOWED_HOSTS` (`ALLOWED_HOSTS_INFO_KEY`), a
string with the entries split at each `,`, at the first call. With no such key, or a value the
grammar refuses, every call is refused.

A sandboxed Mac app needs the entitlement `com.apple.security.network.client`. The plugin sends
`https` only; an app adds no App Transport Security exception for it.

Off Apple systems the crate builds with the same names, so an app crate that registers the half
compiles there; its half answers every call as with no half (`PluginError::Missing`).

## What it does and does not do

- Every call reads and checks the request again against the half's own allowed hosts and the
  framework's caps before any connection. A request that does not decode or fails the check is
  refused with no connection.
- One ephemeral `NSURLSession` per half, made at the first call that passes the checks, with no
  cookie store, no URL cache and no credential store. The half reads the three back after it
  makes the session, and refuses every call while one is set.
- Redirects are not followed: the 3xx and its body are the answer.
- Server trust is the system's evaluation with its host-name check; it also accepts a root the
  user or a device profile trusts.
- A request is sent once. For an HTTP authentication challenge (`WWW-Authenticate: Basic`,
  Digest, NTLM, Negotiate, and a proxy's 407), any answer but a cancel makes the platform send
  the request once more, body included (observed on macOS 27.3), so the half cancels the
  challenge and answers the 401's (or 407's) status and kept headers with an empty body; on
  Android the body comes too. A 401 with a scheme the platform does not handle (`Bearer`)
  raises no challenge and comes with its body. A challenge with no HTTP response (a client
  certificate) is refused.
- The request's deadline is the request's idle bound, which bounds the connect step too: no
  event of the platform marks the end of the connect step, so the connect bound of
  `HttpsConfig` is not used on Apple.
- The body cap counts the bytes the platform hands over, after it decodes a compressed body.
- A call blocks one of the host's pool threads until its task ends, so at most the half's
  concurrency (2 by default, 1 to 8) tasks run at once. A cancel from Rust cancels the task,
  and the host's close cancels every task and lets go of the session.
- The half wipes its own copies of the URL and the header values and the reply it builds, and
  lends the body to the platform with no copy, wiping it when the platform lets go. Foundation's
  own copies (the URL, the header values, the response with every header, each received chunk)
  cannot be wiped.
- Nothing is logged.

### What an Apple app plans for

- **Headers the platform adds** when the request names none: a `User-Agent` with the app's
  executable name and CFNetwork's and Darwin's versions, `Accept-Encoding: gzip, deflate, br`
  with transparent decoding, `Accept-Language` with the user's languages, `Accept: */*`, and
  `Content-Length: 0` on a `POST` or `DELETE` with no body. An app's own `User-Agent` and
  `Accept-Encoding` replace the platform's.
- **Kept headers.** After the platform decodes a compressed body, `Content-Encoding` and the
  compressed `Content-Length` stay in the response's headers, and a header the server sent twice
  reads as both values joined by `, `.
- **`Authorization`** is on Apple's list of headers the system may change or not send. A
  `Bearer` value set by an app arrives over HTTP/1.1 on this Mac's loopback; other cases are
  not verified.
- **Process-wide state.** A class registered with `NSURLProtocol` and the shared cookie store,
  URL cache and credential store do not reach the half's session. The system's proxy, VPN and
  DNS settings apply.

### The test-only trust

A build with `RUSTFLAGS="--cfg framebind_lab"` has `HttpsHalf::with_lab_anchor(host_port, der)`:
the half trusts one DER certificate as the only root for one host and port, host-name check
kept, and the system's trust for every other server. It is for a measure build and the loopback
tests only; a store build never sets the flag. It is a compiler flag and not a Cargo feature,
because any crate in an app's tree can turn a feature on, and none can set the flag.
It calls Security framework, so an app built with it links that framework too
(`scripts/build-apple.sh` does for a measure build of the gallery).

## Tests

`cargo test -p framebind-plugin-https-apple` runs the engine's tests with a fake session on
every host, and on a Mac the session's tests that need no network. The tests against a TLS
server on this Mac's loopback are ignored by default; they need `bun` and `openssl`:

```sh
RUSTFLAGS="--cfg framebind_lab" cargo test -p framebind-plugin-https-apple --test loopback -- --ignored
```

Each test makes a throwaway certificate and starts the server in a temporary folder of its own,
and deletes both when it ends.

## Repository-only tests

The package leaves out `tests/public_api.rs` and `tests/loopback/`, which read files from the rest
of the Framebind repository. They run there.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
