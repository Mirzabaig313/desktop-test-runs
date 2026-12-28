//! The HTTPS plugin's platform half for desktop systems. It carries the requests of
//! `framebind-plugin-https` over the system's libcurl on Linux and over WinHTTP on Windows.
//!
//! Register one [`HttpsHalf`] in the `app!` line, beside the Rust half
//! `framebind_plugin_https::Https`, which sends the requests:
//!
//! ```ignore
//! framebind_desktop::app!(|| {
//!     use framebind_desktop::AppConfig;
//!     use framebind_plugin_https_desktop::{DEFAULT_CONCURRENCY, HttpsHalf};
//!     // The hosts are constants, so `expect` stops a misspelt one at the first start.
//!     let https = HttpsHalf::new(&["api.example.com"], DEFAULT_CONCURRENCY)
//!         .expect("each host is a name, or a name and a port");
//!     AppConfig::new(root).platform_half(https)
//! });
//! ```
//!
//! On Linux [`HttpsHalf::new`] loads libcurl, so it belongs in the `app!` closure, before the app
//! starts a thread. On Windows the first request opens WinHTTP.
//!
//! The half checks each request again, against its own allowed hosts and the framework's caps,
//! before any I/O. Only `https` is allowed, over TLS 1.2 or later. The server's certificate and its
//! name are checked against the system's trust store. Redirects are not followed: the 3xx is the
//! answer. There are no cookies and no answer to an authentication challenge: a 401 comes with its
//! body. Every method but `GET` is sent once. When the client refuses an option that protects the
//! request, the call fails with nothing sent.
//!
//! # What a Linux app has to know
//!
//! - **The library.** With no libcurl of 7.54.0 or later (`libcurl.so.4`, else
//!   `libcurl-gnutls.so.4`), every call is answered `HttpsError::Unavailable`. A package of the app
//!   should name libcurl as a dependency.
//! - **`SSLKEYLOGFILE`.** A TLS library writes its keys to the file this environment variable
//!   names. When it is set as the half is made, every call is refused for the life of the process
//!   (`HttpsError::PlatformStores`), and libcurl is not loaded. When it is set later, each call is
//!   refused while it is set. Code in the app's own process that sets it between that check and the
//!   handshake is not caught.
//! - **Proxies.** libcurl reads `https_proxy`, `HTTPS_PROXY`, `all_proxy`, `ALL_PROXY`, `no_proxy`
//!   and `NO_PROXY`. TLS stays end to end to the server, and the request's headers go to the server
//!   only. A proxy reached over TLS is checked as the server is. No `.netrc` is read.
//! - **Headers libcurl adds:** `Host`, `Accept-Encoding` with transparent decoding when the request
//!   names none, and `Content-Length` on every method but `GET`. It adds no `User-Agent`. After it
//!   decodes a body, `Content-Encoding` and the compressed `Content-Length` stay in the response's
//!   headers.
//! - **A request that changes something is sent once.** libcurl sends a request again when a kept
//!   connection dies and when an HTTP/2 server refuses it. So every method but `GET` goes over
//!   HTTP/1.1 on a new connection, which is closed afterwards. A server that offers HTTP/2 alone
//!   gets no such request. A `GET` can be sent again.
//! - **A stalled DNS lookup** below libcurl 8.20.0 holds one of the half's pool threads until the
//!   lookup returns, past the connect bound, the deadline and a cancel. The app still gets its
//!   timeout at the deadline, from `Https::send`. A connect bound that ends first is reported when
//!   the lookup returns. As many stalled lookups as the concurrency hold up every later call. From
//!   8.20.0 on the call ends on time, and the lookup's threads end when the lookup returns.
//! - **A cancel** reaches a stalled request within about a second.
//! - **The environment decides which code and which roots are used.** `LD_LIBRARY_PATH` and the
//!   program's `RUNPATH` decide which `libcurl.so.4` is loaded, and an empty entry in
//!   `LD_LIBRARY_PATH` means the current folder. `OPENSSL_CONF` names OpenSSL's configuration,
//!   which can load modules. A libcurl built to fall back on OpenSSL's default roots follows
//!   `SSL_CERT_FILE` and `SSL_CERT_DIR`. The half checks none of them.
//! - **Decoding.** The body cap counts decoded bytes and does not bound the memory decoding needs:
//!   a hostile server among the allowed hosts can make a call use more than its cap.
//! - **`SIGPIPE`.** The half tells libcurl to leave signals alone, so libcurl does not ignore
//!   `SIGPIPE`. The start-up of a Rust program does. A program with a C `main` has to ignore it
//!   itself.
//!
//! # What a Windows app has to know
//!
//! - **Windows 10 1809 or later**, and HTTP/1.1 only.
//! - **TLS.** Where WinHTTP itself holds a session to TLS 1.2 or newer, Windows chooses the
//!   versions. On an older Windows the half allows TLS 1.2 alone.
//! - **Trust.** Windows checks the certificate and its name, but not whether it was revoked. No
//!   client certificate is sent, and a server that asks for one can end the call with
//!   `HttpsError::Tls`.
//! - **Proxies.** WinHTTP reads the system's and the user's settings, automatic detection included.
//!   A proxy that asks for a sign-in is not used, and no Windows credential is sent. A proxy's own
//!   answer is `HttpsError::Io`, never the server's answer.
//! - **Headers WinHTTP adds:** `Host`, `Accept-Encoding` with transparent decoding when the request
//!   names none, `Content-Length` (0 for a request with no body that is not a `GET`), and
//!   `Connection: close` where the connection is not kept. There is no `User-Agent`. A kept
//!   `Content-Length` or `Content-Encoding` can be missing after WinHTTP decoded a body.
//! - **A request that changes something is sent once.** WinHTTP gets a body piece by piece and
//!   never has it to send again. Every method but `GET` goes through a session that no `GET` uses
//!   and asks for a connection that is closed afterwards. When WinHTTP reports that it sends such a
//!   request again all the same, the half closes it, and the call is `HttpsError::Io`.
//! - **Kept connections.** A `GET`'s connection is kept from Windows 10 2004 and Windows Server
//!   2022 on. Before them every request makes a connection. On every Windows 10 and on Server 2019
//!   and 2022 a write that WinHTTP is about to send on a kept connection is closed and is
//!   `HttpsError::Io`. As with every such error, the server may have got it. On Windows 10 1809 to
//!   1909 and Server 2019 another library of the app that uses WinHTTP with the same server can
//!   leave such a connection, and so can a request that ended while its connection was being made.
//! - **A body cut short** of its `Content-Length` is `HttpsError::Io`. A chunked body, one that
//!   WinHTTP decoded and one that ends with its connection have no length to compare, so there the
//!   half has to trust WinHTTP that they are whole.
//! - **Tracing and `winhttp.dll`.** An administrator can turn on WinHTTP's tracing for the machine,
//!   which can record requests. Windows can look for `winhttp.dll` in the program's own folder
//!   first, so only an administrator should be able to write to that folder.
//!
//! # On both
//!
//! The half wipes its own copies of the URL and the headers, the body and the reply it builds. The
//! buffers and copies of libcurl, WinHTTP and the TLS libraries are not wiped. Nothing is logged.
//!
//! On other systems the crate builds, and its half answers every call as with no half.
#![deny(unsafe_code)]
#![warn(missing_docs)]
#![warn(missing_debug_implementations)]

#[cfg(target_os = "linux")]
#[expect(
    unsafe_code,
    reason = "libcurl through dlopen: its functions, the pointers it keeps and the functions it calls; the crate's only unsafe code on Linux"
)]
mod curl;
#[cfg(any(test, target_os = "linux"))]
mod curl_rules;
#[cfg_attr(
    not(any(test, target_os = "linux", target_os = "windows")),
    expect(
        dead_code,
        reason = "no client on this system, so none reads the request"
    )
)]
mod engine;
mod half;
#[cfg(framebind_lab)]
#[cfg_attr(
    not(any(test, target_os = "linux")),
    expect(dead_code, reason = "only Linux has a client, which reads the anchor")
)]
mod lab_anchor;
#[cfg(target_os = "windows")]
#[expect(
    unsafe_code,
    reason = "WinHTTP's functions, the pointer it keeps and the function it reports to; the crate's only unsafe code on Windows"
)]
mod winhttp;
#[cfg(any(test, target_os = "windows"))]
mod winhttp_rules;

pub use framebind_plugin_https::platform::{DEFAULT_CONCURRENCY, MAX_CONCURRENCY};
pub use half::HttpsHalf;

#[cfg(test)]
mod tests;
