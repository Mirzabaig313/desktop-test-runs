# framebind-plugin-https-desktop

The HTTPS plugin's platform half for desktop systems: on Linux over the system's libcurl, loaded at
run time, and on Windows over WinHTTP, the system's own HTTPS client. It answers the Rust half
`framebind-plugin-https`. On other systems the crate builds, and its half answers every call as with
no half (`HttpsError::Unavailable`).

## Registering the half in a desktop app

The app's crate depends on `framebind-plugin-https` and on this crate, and its `app!` line registers
one `HttpsHalf`:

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

On Linux, `HttpsHalf::new` loads libcurl, so it belongs in the `app!` closure, before the app starts
a thread of its own. A libcurl before 7.84.0 can only be initialised in a process with one thread,
and is not used otherwise. On Windows the first request opens WinHTTP.

A Linux app's package should name libcurl as a dependency (`libcurl4` on Debian and Ubuntu). The
half takes `libcurl.so.4`, else `libcurl-gnutls.so.4`, from 7.54.0 on.

## What it does and does not do

- Each request is checked again against the half's own allowed hosts and the framework's caps,
  before any I/O.
- `https` only, over TLS 1.2 or later. Redirects are not followed: the 3xx and its body are the
  answer.
- The server's certificate and its name are checked against the system's trust store, which includes
  a root an administrator added.
- No cookies. No challenge is answered and no credential of the user's is sent: a 401 comes with its
  body.
- When the client refuses an option that protects the request, the call fails with nothing sent.
- Every method but `GET` is sent once.
- The connect bound covers the name lookup, TCP and the TLS handshake, and the deadline the whole
  request. On Windows, through a proxy, the connect bound can end when the proxy is reached.
- The body cap counts the bytes after a compressed body is decoded, while they are read. The
  response's header lines are capped at 300 KiB.
- A body whose response names its length is built in one buffer. Any other is in memory about once
  while it is read. On Linux with glibc the process can keep up to twice such a body until the app
  drops the response.
- At most the half's concurrency (2 by default, 1 to 8) requests run at once.
- The half wipes its own copies of the URL, the headers and the body, and the reply it builds. The
  buffers and copies of the client and the TLS library are not wiped.
- Nothing is logged.

## What a Linux app has to know

- **`SSLKEYLOGFILE`.** A TLS library writes its keys to the file this environment variable names.
  When it is set as the half is made, every call is refused for the life of the process
  (`HttpsError::PlatformStores`), and libcurl is not loaded. When it is set later, each call is
  refused while it is set. Code in the app's own process that sets it between that check and the
  handshake is not caught.
- **The environment decides which code and which roots are used.** `LD_LIBRARY_PATH` and the
  program's `RUNPATH` decide which `libcurl.so.4` is loaded. An empty entry in `LD_LIBRARY_PATH`
  means the current folder, so a launcher script must not append to it when it is unset.
  `OPENSSL_CONF` names OpenSSL's configuration, which can load modules. A libcurl built to fall back
  on OpenSSL's default roots follows `SSL_CERT_FILE` and `SSL_CERT_DIR`. The half checks none of
  them.
- **Files.** The trust store and the TLS library's own configuration are read, and no `.netrc`. No
  file is written.
- **Proxies.** libcurl reads `https_proxy`, `HTTPS_PROXY`, `all_proxy`, `ALL_PROXY`, `no_proxy` and
  `NO_PROXY`. TLS stays end to end to the server, and the request's headers go to the server only. A
  proxy reached over TLS is checked as the server is.
- **Headers libcurl adds:** `Host`, `Accept-Encoding` with transparent decoding when the request
  names none, and `Content-Length` on every method but `GET`. It adds no `User-Agent`. After it
  decodes a body, `Content-Encoding` and the compressed `Content-Length` stay in the response's
  headers.
- **Kept headers.** A header sent twice keeps its last value. A kept header folded over two lines
  fails the call.
- **Decoding.** The body cap does not bound the memory decoding needs. libcurl undoes every encoding
  it was built with, up to 4 one over another, and sets no limit of its own on a zstd window, so a
  hostile server among the allowed hosts can make a call use more memory than its cap. libcurl
  decodes no body of a request that names `Accept-Encoding: identity`.
- **A request that changes something is sent once.** libcurl sends a request again when a kept
  connection dies and when an HTTP/2 server refuses it. So every method but `GET` goes over HTTP/1.1
  on a new connection, which is closed afterwards. A server that offers HTTP/2 alone gets no such
  request. A `GET` can be sent again.
- **A stalled DNS lookup** below libcurl 8.20.0 holds one of the half's threads until the lookup
  returns, past the connect bound, the deadline and a cancel. The app still gets its timeout at the
  deadline, from `Https::send`. A connect bound that ends first is reported when the lookup returns.
  As many stalled lookups as the concurrency hold up every later call. From 8.20.0 on the call ends
  on time, and the lookup's threads end when the lookup returns.
- **A cancel** reaches a stalled request within about a second.
- **The header cap** is over every response of a call. Below libcurl 7.64.0 a proxy's lines are not
  counted.
- **`SIGPIPE`.** The half tells libcurl to leave signals alone, so libcurl does not ignore
  `SIGPIPE`. The start-up of a Rust program does. A program with a C `main` has to ignore it itself.

## What a Windows app has to know

- **Windows 10 1809 or later**, and HTTP/1.1 only. A server that offers HTTP/2 alone gets no
  request.
- **TLS.** Where WinHTTP can hold a session to TLS 1.2 or newer itself
  (`WINHTTP_FLAG_SECURE_DEFAULTS`), Windows chooses the versions. On an older Windows the half
  allows TLS 1.2 alone. A server with no version in common can end in `HttpsError::Io`, where Linux
  says `HttpsError::Tls`.
- **Trust.** Windows checks the certificate, its name, its dates and its use, but not whether it was
  revoked.
- **Client certificates.** None is ever sent. A server that only asks for one, and would go on
  without, can end the call with `HttpsError::Tls`.
- **Proxies.** WinHTTP reads the system's and the user's proxy settings, automatic detection
  included. A proxy that asks for a sign-in is not used, and no Windows credential is sent. A
  proxy's own answer is `HttpsError::Io`, never the server's answer.
- **Headers WinHTTP adds:** `Host`, `Accept-Encoding: gzip, deflate` with transparent decoding when
  the request names none, `Content-Length` (0 for a request with no body that is not a `GET`), and
  `Connection: close` where the connection is not kept. There is no `User-Agent`. A kept
  `Content-Length` or `Content-Encoding` can be missing after WinHTTP decoded a body.
- **A request that changes something is sent once.** WinHTTP gets the body piece by piece, so it
  never has a body to send again. Every method but `GET` goes through a session that no `GET` uses
  and asks for a connection that is closed afterwards. When WinHTTP reports that it sends such a
  request again all the same, the half closes it and answers `HttpsError::Io`.
- **A `GET` can go out twice.** When the server closed a kept connection and answers nothing, WinHTTP
  can send the `GET` again by itself, or report an error. The half then sends it once more, within
  the same deadline and asking for a new connection.
- **Kept connections.** The half keeps a `GET`'s connection only where a write is kept off it.
  Windows 11 and Windows Server 2025 have documented options for that. Windows 10 from 2004 on and
  Windows Server 2022 do not, but there separate sessions keep reads and writes apart, which is
  measured and not documented. On Windows 10 1809 to 1909 and Windows Server 2019 sessions share
  their connections, so the half keeps none, and every request makes a connection.
- **A write that would go out on a kept connection.** On every Windows 10 and on Windows Server 2019
  and 2022 the half reads WinHTTP's reports of each write. When WinHTTP is about to send one on a
  connection it did not make for it, the half closes the write, answers `HttpsError::Io` and does
  not send it again. As with every `HttpsError::Io`, the server may have got it. On Windows 10 1809
  to 1909 and Windows Server 2019 a library of the app that also uses WinHTTP with the same server
  can cause this, and so can a request that ended while its connection was being made. The app
  decides whether to send the write again.
- **An address that does not answer.** WinHTTP tries a server's addresses one after the other. Each
  gets half of the connect bound, and a first IPv6 address 300 ms where Windows knows that setting.
- **A body cut short** of its `Content-Length` is `HttpsError::Io`. Three kinds of body have no
  length the half can compare: a chunked one, one that WinHTTP decoded (gzip, deflate), and one that
  ends with its connection. There the half has to trust WinHTTP that the body is whole, and
  Microsoft does not document a cut one as an error. Someone on the network cannot change such a
  body, but can cut it. If that matters, name `Accept-Encoding: identity` and have the server send a
  length, or put the length in the body.
- **A large body and an early answer.** A server can answer before it read the whole body, a 401 or
  a 413, and close. The half then asks for that answer. The system can lose it, and the call is
  `HttpsError::Io`.
- **Tracing.** An administrator can turn on WinHTTP's tracing for the machine, which can record
  requests. The half does not look for it.
- **`winhttp.dll`** is loaded as any library a program links: Windows can look in the program's own
  folder first. Install the program where only an administrator can write.

## Licence

Licensed under either of the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or
the MIT licence ([LICENSE-MIT](LICENSE-MIT)), at your option.
