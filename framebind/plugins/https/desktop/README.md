# framebind-plugin-https-desktop

The HTTPS plugin's platform half for desktop systems, in Rust: on Linux over the system's libcurl,
loaded at run time, and on Windows over WinHTTP, the system's own HTTPS client. It is the twin of
the Android half, the Kotlin class `dev.framebind.plugin.https.HttpsPlugin`, and answers the Rust
half `framebind-plugin-https` on the same channel and wire. On other systems the crate builds and
its half has no HTTPS client: every call is answered as with no half (`HttpsError::Unavailable`).

## Registering the half in a desktop app

The app's crate depends on `framebind-plugin-https` (the Rust half, which sends the requests)
and on this crate, and its `app!` line registers one `HttpsHalf`:

```rust,ignore
framebind_desktop::app!(|| {
    use framebind_desktop::AppConfig;
    use framebind_plugin_https_desktop::{DEFAULT_CONCURRENCY, HttpsHalf};
    // The hosts are constants, so `expect` stops a misspelt one at the first start.
    let https = HttpsHalf::new(&["api.example.com"], DEFAULT_CONCURRENCY)
        .expect("each host is a name, or a name and a port");
    AppConfig::new(root).platform_half(https)
});
```

On Linux, `HttpsHalf::new` loads libcurl, so it belongs in the `app!` closure, before the app
starts a thread of its own: a libcurl before 7.84.0 can only be initialised in a process with one
thread, and with more the half does not use it. On Windows it opens nothing; the first request
does.

A Linux app's package names libcurl as a dependency (`libcurl4` on Debian and Ubuntu). The half takes
`libcurl.so.4`, else `libcurl-gnutls.so.4`, from 7.54.0 on.

## What it does and does not do

- Every call reads and checks the request again against the half's own allowed hosts and the
  framework's caps before any I/O. A request that does not decode or fails the check is refused
  with nothing sent.
- `https` only, over TLS 1.2 or later. Redirects are not followed: the 3xx and its body are the
  answer.
- The server's certificate and its name are checked against the system's trust store (the
  distribution's, or Windows'), which includes a root an administrator added.
- No cookies. No challenge is answered and no credential of the user's is sent: a 401 comes with
  its body.
- Every option is set for every request. One that protects the request and that the client refuses
  fails the call with nothing sent.
- Every method but `GET` is sent once.
- The connect bound covers the name lookup, TCP and the TLS handshake; the deadline covers the
  whole request. On Windows, through a proxy, the connect bound can end when the proxy is reached.
- The body cap counts the bytes after a compressed body is decoded, while they are read.
- A body no longer than the length its response names is built in one buffer. One with no named
  length (HTTP/2 without `Content-Length`, or chunked), or longer once decoded, goes on in pieces of
  64 KiB that are moved into one buffer at the end, and each piece is given back once it is copied.
  How soon the system gets that memory is the allocator's choice: on Linux with glibc a process can
  hold up to twice such a body until the app drops the response.
- The response's header lines are capped at 300 KiB.
- A call blocks one of the host's pool threads until its request ended, so at most the half's
  concurrency (2 by default, 1 to 8) requests run at once.
- The half wipes its own copies of the URL, the headers and the body, and the reply it builds. The
  client's and the TLS library's own buffers are not wiped.
- Nothing is logged.

### What a Linux app plans for

- **Files.** The trust store and the TLS library's own configuration are read: no `.netrc`, no
  HSTS or alternative-service cache. None is written. A proxy reached over TLS is checked as the
  server is.
- **Decoding.** The body cap does not bound the memory decoding needs: libcurl undoes every encoding
  it was built with, up to 4 one over another, and sets no limit of its own on a zstd window, so an
  allowed server that is hostile can make a call use more memory than its cap. A request that names
  `Accept-Encoding: identity` gets no body libcurl decodes.
- **The header cap** is over every response of a call. Below libcurl 7.64.0 a proxy's lines are not
  counted.
- **Connections.** Each running call has a libcurl handle of its own, which the half keeps for later
  calls with its open connections after a request that got its whole response, and closes after any
  other.
- **`SSLKEYLOGFILE`.** A TLS library writes its keys to the file this environment variable names.
  Set when the half is made, it refuses every call for the life of the process
  (`HttpsError::PlatformStores`), and libcurl is not loaded. Set later, it refuses each call while
  it is set. Code of the app's own process that sets it between that check and the handshake is
  not caught.
- **Proxies.** libcurl reads `https_proxy`, `HTTPS_PROXY`, `all_proxy`, `ALL_PROXY`, `no_proxy` and
  `NO_PROXY`. TLS stays end to end to the server, and the request's headers go to the server only.
- **Headers libcurl adds:** `Host`, `Accept-Encoding` with transparent decoding when the request
  names none, and `Content-Length` on every method but `GET`. It adds no `User-Agent`. After it
  decodes a body, `Content-Encoding` and the compressed `Content-Length` stay in the response's
  headers.
- **Kept headers.** A header sent twice keeps its last value. A kept header folded over two lines
  fails the call.
- **A request with a body is sent once.** Every method but `GET` goes over HTTP/1.1 on a new
  connection, which is closed after, because libcurl sends a request again when a kept connection
  dies and when an HTTP/2 server refuses it. It does so after a 417 too when the request names
  `Expect`, which the plugin refuses on every platform (`RequestError::Header`). A server that offers
  HTTP/2 alone gets no such request. A `GET` can be sent again when a kept connection dies or an
  HTTP/2 server refuses it.
- **A stalled DNS lookup** below libcurl 8.20.0 holds one of the half's pool threads until the
  lookup returns, past the connect bound, the deadline and a cancel. The app still gets its timeout
  at the deadline, from `Https::send`; a connect bound that ends first is reported when the lookup
  returns. As many stalled lookups as the concurrency hold every later call until one returns. From
  8.20.0 on the call ends on time, and the lookup's threads, which belong to its libcurl handle,
  end when the lookup returns.
- **A cancel** reaches a stalled request within about a second.
- **The environment decides which code and which roots.** `LD_LIBRARY_PATH` and the program's
  `RUNPATH` decide which `libcurl.so.4` is loaded, and an empty entry in `LD_LIBRARY_PATH` means the
  current folder: a launcher script does not append to it when it is unset. `OPENSSL_CONF` names
  OpenSSL's configuration, which can load modules. A libcurl built to fall back on OpenSSL's default
  roots follows `SSL_CERT_FILE` and `SSL_CERT_DIR`. The half checks none of them.
- **`SIGPIPE`.** The half tells libcurl to leave signals alone, so libcurl does not ignore
  `SIGPIPE`. A Rust program's start-up does; a program with a C `main` ignores it itself.

### What a Windows app plans for

- **Windows 10 1809 or later**, as the framework itself.
- **TLS.** Where WinHTTP can hold a session to TLS 1.2 or newer itself
  (`WINHTTP_FLAG_SECURE_DEFAULTS`), the half asks for that, and which newer versions there are is
  Windows' choice. On an older Windows the half allows TLS 1.2 alone. A server with no version in
  common can end in `HttpsError::Io`, where Linux says `HttpsError::Tls`.
- **HTTP/1.1 only.** A server that offers HTTP/2 alone gets no request.
- **Trust.** Windows checks the certificate, its name, its dates and its use. The half does not ask
  for a revocation check, which WinHTTP leaves off by default.
- **Client certificates.** None is ever sent. A server that only asks for one, and would go on
  without, can end the call with `HttpsError::Tls`: WinHTTP can stop at the question.
- **Proxies.** WinHTTP reads the system's and the user's proxy settings, automatic detection
  included. A proxy that asks for a sign-in is not used, and no Windows credential is sent. A
  proxy's own answer is never the server's: the half reads an answer only when WinHTTP says that it
  is no proxy's and holds the server's certificate, and any other is `HttpsError::Io`.
- **Headers WinHTTP adds:** `Host`, `Accept-Encoding: gzip, deflate` with transparent decoding when
  the request names none, `Content-Length` with a body, and `Connection: close` where the connection
  is not kept. The half adds `Content-Length: 0` to a request with no body that is not a `GET`.
  There is no `User-Agent`. A kept `Content-Length` or `Content-Encoding` can be missing after a
  body WinHTTP decoded.
- **A request with a body is sent once.** The half hands WinHTTP the body piece by piece, 64 KiB at
  a time, so WinHTTP never has a body to send again. Every method but `GET` goes through a WinHTTP
  session that no `GET` uses and asks for a connection that is closed after, since a request can go
  out again when a kept connection is dead. WinHTTP's own retries are turned off where Windows takes
  that setting. When WinHTTP reports that it sends such a request again all the same, once all of it
  was out, the half closes it in that report and answers `HttpsError::Io`.
- **A `GET` can go out twice.** When the server closed a kept connection and answers nothing, WinHTTP
  can send the `GET` again by itself, or report an error. The half then sends it once more, within
  the same deadline and asking for a new connection.
- **Kept connections.** The half keeps a `GET`'s connection for the next `GET` only where a write is
  kept off it. Windows 11 and Windows Server 2025 have options for that, which Microsoft documents:
  a request that asks for a connection by a mark, or a pool of connections for each session. Windows
  10 from 2004 on and Windows Server 2022 have neither; there the separate sessions keep reads and
  writes apart, which is measured (on Windows 10 2004 and 20H2 and on Server 2022) and not
  documented. Microsoft says that Windows 10 2004 to 22H2 have
  [the same system files](https://support.microsoft.com/help/5015684). On Windows 10 1809 to 1909
  and Windows Server 2019 sessions share their connections, so the half keeps none: each request
  first pays one round trip to the server for TCP and one or two for TLS 1.2.
- **A write that would go out on a kept connection.** On every Windows 10 and on Windows Server 2019
  and 2022 the half reads WinHTTP's reports of each write. When WinHTTP is about to send
  one on a connection it did not make for it, the half closes the write in that report, answers
  `HttpsError::Io` and does not send it again. As with every `HttpsError::Io`, the server may have
  got it: a close asks WinHTTP to stop, and Microsoft says that the send can complete all the same.
  Through a proxy, the request for the tunnel has left by then; it names the server's host and
  port. The half itself leaves a write no such connection.
- **A write that ends while its connection is being made**, by a timeout or a cancel. WinHTTP can
  finish that connection and hand it to a later request. So a session for writes has one call at a
  time and is closed when that call got no whole response; the next write goes through another. That
  one pays for a new session, and can pay for a whole TLS handshake where the one before could have
  resumed.
- **Windows 10 1809 to 1909 and Windows Server 2019: a write can fail for a connection it did not
  make.** Sessions share connections there. A library of the app that uses WinHTTP too, with the
  same server, can leave one that a write of the half is given, and so can a request of the half
  that ended while its connection was being made. The write then fails as above, with `HttpsError::Io`,
  and the app decides whether to send it again.
- **An address that does not answer.** WinHTTP tries a server's addresses one after the other. Each
  gets half of the connect bound, and a first IPv6 address 300 ms where Windows knows that setting.
- **A body cut short** of its `Content-Length` is `HttpsError::Io`. Three kinds of body have no length
  the half can compare: a chunked one, one that WinHTTP decoded (gzip, deflate), and one that ends
  with its connection. For those the half has WinHTTP's word alone that the body ended, and
  Microsoft's pages do not say that a cut one is an error. Someone on the network cannot change
  such a body, and can cut it. An app to which that matters names `Accept-Encoding: identity`, has
  its server send a length, or puts the length in the body.
- **A large body and an early answer.** A server can answer before it read the whole body, a 401 or a
  413, and close. The half then asks for that answer; the system can lose it, and the call is
  `HttpsError::Io`.
- **A cancel** wakes the request at once. WinHTTP then lets go of the request's 64 KiB buffer in its
  own time, and the buffer is wiped at that moment.
- **What stays in memory.** WinHTTP keeps its own copies of the URL and the headers, and WinHTTP and
  Windows' TLS keep their buffers; none is wiped.
- **Tracing.** An administrator can turn WinHTTP's tracing on for the machine, which can record
  requests. The half does not turn it on or look for it.
- **`winhttp.dll`** is loaded as any library a program links: Windows can look in the program's own
  folder first. Install the program where only an administrator can write.

### The test-only trust

A build with `RUSTFLAGS="--cfg framebind_lab"` has `HttpsHalf::with_lab_anchor(host_port, der)`: the
half trusts one DER certificate as the only root for one host and port, host-name check kept, and
the system's trust for every other server. It needs a libcurl of 7.77.0 or later built with a TLS
library that takes a certificate from memory (OpenSSL does, GnuTLS does not). On Windows it changes
nothing: WinHTTP takes another root only with its own check turned off, which the half never does,
so the server needs a certificate that Windows trusts. It is for a measure build and the loopback
tests only; a store build never sets the flag. It is a compiler flag and not a Cargo feature, because
any crate in an app's tree can turn a feature on, and none can set the flag.

## Tests

`cargo test -p framebind-plugin-https-desktop` runs the engine's tests with a fake transfer, and
the tests of both clients' option tables, texts and steps, on every host; on Linux it runs the tests
that call the machine's libcurl too, which reach no network. The tests against a TLS server on the
machine's loopback are ignored by default; they need `bun` and `openssl`. On Linux:

```sh
RUSTFLAGS="--cfg framebind_lab" cargo test -p framebind-plugin-https-desktop --test loopback -- --ignored
```

Each test makes a throwaway certificate and starts the server in a temporary folder of its own,
and deletes both when it ends.

On Windows the tests that call the machine's WinHTTP are ignored by default too. Run both sets, one
test at a time:

```sh
cargo test -p framebind-plugin-https-desktop --lib winhttp::tests -- --ignored
RUSTFLAGS="--cfg framebind_lab" cargo test -p framebind-plugin-https-desktop --test loopback -- --ignored --test-threads=1
```

Run them on two versions, Windows Server 2022 and 2025: the settings they know can differ, and with
them the paths a run takes. For Windows 10 the containers of Windows Server 2019 (1809), 1909, 2004
and 20H2 run the `winhttp`, `once`, `given_up` and `other_user` tests; on the first two without
`ten_reads_use_one_connection_and_ten_writes_ten`, since the half keeps no connection there.

Each loopback test puts its server's certificate among the current user's trusted roots with
`certutil` and takes it away when it ends; Windows can ask at the screen to confirm each, and
`certutil` is stopped after a minute with no answer. The certificate names one host under
`localhost`, cannot sign another and ends after a day; its key is deleted as soon as the server has
read it. On a throwaway machine with nobody at it, run as an administrator with the environment
variable `FRAMEBIND_LOOPBACK_ROOTS=machine`: the certificate then goes into the machine's store.

A certificate that could not be taken away is named in a line that starts with `WARNING`. A run that
was killed leaves its certificate with no such line; the next run takes it away first, and so does
`certutil -user -delstore Root framebind-loopback-test`, without `-user` for the machine's store.

## Repository-only tests

The package leaves out `tests/public_api.rs`, `tests/loopback/` and `tests/direct/`, which read files
from the rest of the Framebind repository. They run there. `tests/direct/` is a measurement: the half
beside a direct call of libcurl or WinHTTP, in turns, against the loopback server.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
