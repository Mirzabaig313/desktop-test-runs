//! Everything libcurl is told for one request, as data. Every option is set again for every
//! request, a security option even where libcurl's default is the same value.

use std::ffi::{CStr, c_int};

use framebind_plugin_https::platform::{ErrorCode, TaskSpec};
use zeroize::Zeroizing;

use super::codes::{OK, code_of};

/// The options' numbers, each a `CURLOPTTYPE_*` base plus the number in `curl/curl.h`.
pub(crate) mod option {
    use std::ffi::c_int;

    pub(crate) const WRITEDATA: c_int = 10_001;
    pub(crate) const URL: c_int = 10_002;
    pub(crate) const WRITEFUNCTION: c_int = 20_011;
    pub(crate) const POSTFIELDS: c_int = 10_015;
    pub(crate) const HTTPHEADER: c_int = 10_023;
    pub(crate) const HEADERDATA: c_int = 10_029;
    pub(crate) const SSLVERSION: c_int = 32;
    pub(crate) const CUSTOMREQUEST: c_int = 10_036;
    pub(crate) const VERBOSE: c_int = 41;
    pub(crate) const NOPROGRESS: c_int = 43;
    pub(crate) const NETRC: c_int = 51;
    pub(crate) const FOLLOWLOCATION: c_int = 52;
    pub(crate) const XFERINFODATA: c_int = 10_057;
    pub(crate) const SSL_VERIFYPEER: c_int = 64;
    pub(crate) const FRESH_CONNECT: c_int = 74;
    pub(crate) const FORBID_REUSE: c_int = 75;
    pub(crate) const HEADERFUNCTION: c_int = 20_079;
    pub(crate) const HTTPGET: c_int = 80;
    pub(crate) const SSL_VERIFYHOST: c_int = 81;
    pub(crate) const HTTP_VERSION: c_int = 84;
    pub(crate) const CAPATH: c_int = 10_097;
    pub(crate) const NOSIGNAL: c_int = 99;
    pub(crate) const ACCEPT_ENCODING: c_int = 10_102;
    pub(crate) const POSTFIELDSIZE_LARGE: c_int = 30_120;
    pub(crate) const TIMEOUT_MS: c_int = 155;
    pub(crate) const CONNECTTIMEOUT_MS: c_int = 156;
    pub(crate) const PROTOCOLS: c_int = 181;
    pub(crate) const REDIR_PROTOCOLS: c_int = 182;
    pub(crate) const XFERINFOFUNCTION: c_int = 20_219;
    pub(crate) const HEADEROPT: c_int = 229;
    pub(crate) const PATH_AS_IS: c_int = 234;
    pub(crate) const PROXY_SSL_VERIFYPEER: c_int = 248;
    pub(crate) const PROXY_SSL_VERIFYHOST: c_int = 249;
    pub(crate) const PROXY_SSLVERSION: c_int = 250;
    pub(crate) const SUPPRESS_CONNECT_HEADERS: c_int = 265;
    pub(crate) const HTTP09_ALLOWED: c_int = 285;
    pub(crate) const CAINFO_BLOB: c_int = 40_309;
    pub(crate) const QUICK_EXIT: c_int = 322;
    pub(crate) const PROTOCOLS_STR: c_int = 10_318;
    pub(crate) const REDIR_PROTOCOLS_STR: c_int = 10_319;
}

/// 7.85.0, the first with `CURLOPT_PROTOCOLS_STR` and `CURLOPT_REDIR_PROTOCOLS_STR`.
const PROTOCOLS_STR_SINCE: u32 = 0x07_55_00;
/// 7.64.0, the first with `CURLOPT_HTTP09_ALLOWED`.
const HTTP09_ALLOWED_SINCE: u32 = 0x07_40_00;

/// 8.20.0, whose handles own the threads of their name lookups. From then on `CURLOPT_QUICK_EXIT`
/// only decides whether the cleanup of a handle waits for them.
const HANDLES_OWN_LOOKUPS_SINCE: u32 = 0x08_14_00;

/// `CURL_HTTP_VERSION_1_1`.
const HTTP_1_1: i32 = 2;
/// `CURLPROTO_HTTPS`.
const PROTOCOL_HTTPS: i32 = 1 << 1;
/// `CURL_SSLVERSION_TLSv1_2`: TLS 1.2 or later.
const TLS_1_2: i32 = 6;
/// `CURL_NETRC_IGNORED`.
const NETRC_IGNORED: i32 = 0;
/// `CURLHEADER_SEPARATE`.
const HEADERS_TO_THE_SERVER_ONLY: i32 = 1 << 0;
/// `CURLOPT_SSL_VERIFYHOST`'s value that checks the certificate's name.
const VERIFY_NAME: i32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Callback {
    Write,
    Header,
    Progress,
}

/// One option and its value, in the type libcurl documents for it.
pub(crate) enum Setting<'a> {
    Long(c_int, i32),
    Size(c_int, i64),
    /// A string, which libcurl copies.
    Text(c_int, &'a CStr),
    /// The request's body, which libcurl reads in place.
    Body(c_int, &'a [u8]),
    Clear(c_int),
    /// A certificate in PEM, which libcurl copies.
    Certificate(c_int, &'a [u8]),
    Callback(c_int, Callback),
    /// The pointer the half's functions get.
    Context(c_int),
    /// The list of [`header_lines`].
    HeaderList(c_int),
}

/// A NUL-terminated string that may hold a secret, wiped when it drops.
pub(crate) struct SecretText(Zeroizing<Vec<u8>>);

impl SecretText {
    /// Joins `parts` in one buffer of its exact length, so no partial copy is freed unwiped. `None`
    /// when a part holds a NUL.
    fn of(parts: &[&[u8]]) -> Option<SecretText> {
        let len: usize = parts.iter().map(|part| part.len()).sum();
        let mut text = Zeroizing::new(Vec::with_capacity(len + 1));
        parts.iter().for_each(|part| text.extend_from_slice(part));
        text.push(0);
        CStr::from_bytes_with_nul(&text)
            .is_ok()
            .then_some(SecretText(text))
    }

    pub(crate) fn as_c_str(&self) -> &CStr {
        CStr::from_bytes_with_nul(&self.0).expect("checked in `of`")
    }
}

/// The URL as libcurl takes it.
///
/// # Errors
///
/// [`ErrorCode::Refused`] for a NUL, which the check of a request allows in no URL.
pub(crate) fn url_text(task: &TaskSpec) -> Result<SecretText, ErrorCode> {
    SecretText::of(&[task.url.as_bytes()]).ok_or(ErrorCode::Refused)
}

/// The options of `task`, whose URL is `url`. `version` is libcurl's, as `curl_version_info`
/// numbers it. `only_root`, one certificate in PEM, is then the only trusted root.
pub(crate) fn settings<'a>(
    task: &'a TaskSpec,
    url: &'a CStr,
    version: u32,
    only_root: Option<&'a [u8]>,
) -> Vec<Setting<'a>> {
    let mut table = vec![Setting::Long(option::VERBOSE, 0)];
    allow_https_only(&mut table, version);
    keep_proxy_headers_apart(&mut table, version);
    check_servers(&mut table, only_root);
    table.extend([
        Setting::Long(option::NETRC, NETRC_IGNORED),
        Setting::Long(option::HEADEROPT, HEADERS_TO_THE_SERVER_ONLY),
        // Keeps `.` and `..` in the path. libcurl still drops a `?` with nothing after it.
        Setting::Long(option::PATH_AS_IS, 1),
        Setting::Long(option::NOSIGNAL, 1),
        Setting::Text(option::URL, url),
        Setting::Long(option::CONNECTTIMEOUT_MS, long(task.connect_timeout_ms)),
        Setting::Long(option::TIMEOUT_MS, long(task.deadline_ms)),
        Setting::Callback(option::WRITEFUNCTION, Callback::Write),
        Setting::Context(option::WRITEDATA),
        Setting::Callback(option::HEADERFUNCTION, Callback::Header),
        Setting::Context(option::HEADERDATA),
        Setting::Callback(option::XFERINFOFUNCTION, Callback::Progress),
        Setting::Context(option::XFERINFODATA),
        Setting::Long(option::NOPROGRESS, 0),
        Setting::HeaderList(option::HTTPHEADER),
    ]);
    if version >= HANDLES_OWN_LOOKUPS_SINCE {
        table.push(Setting::Long(option::QUICK_EXIT, 1));
    }
    if !names(task, "Accept-Encoding") {
        // Every encoding that libcurl decodes itself.
        table.push(Setting::Text(option::ACCEPT_ENCODING, c""));
    }
    choose_method(&mut table, task);
    table
}

/// HTTPS for the request, and for a redirect, which is not followed in the first place.
fn allow_https_only(table: &mut Vec<Setting<'_>>, version: u32) {
    table.extend(if version >= PROTOCOLS_STR_SINCE {
        [
            Setting::Text(option::PROTOCOLS_STR, c"https"),
            Setting::Text(option::REDIR_PROTOCOLS_STR, c"https"),
        ]
    } else {
        [
            Setting::Long(option::PROTOCOLS, PROTOCOL_HTTPS),
            Setting::Long(option::REDIR_PROTOCOLS, PROTOCOL_HTTPS),
        ]
    });
    table.push(Setting::Long(option::FOLLOWLOCATION, 0));
}

/// Keeps a proxy's headers from reading as the server's. They come to the half, which counts them
/// and starts over at the server's status line. With HTTP/0.9 a server answers with no status line,
/// so where that cannot be turned off, libcurl keeps the proxy's headers to itself.
fn keep_proxy_headers_apart(table: &mut Vec<Setting<'_>>, version: u32) {
    if version >= HTTP09_ALLOWED_SINCE {
        table.push(Setting::Long(option::HTTP09_ALLOWED, 0));
        table.push(Setting::Long(option::SUPPRESS_CONNECT_HEADERS, 0));
    } else {
        table.push(Setting::Long(option::SUPPRESS_CONNECT_HEADERS, 1));
    }
}

/// Checks the certificate and its name, for the server and for a proxy reached over TLS.
fn check_servers<'a>(table: &mut Vec<Setting<'a>>, only_root: Option<&'a [u8]>) {
    table.extend([
        Setting::Long(option::SSL_VERIFYPEER, 1),
        Setting::Long(option::SSL_VERIFYHOST, VERIFY_NAME),
        Setting::Long(option::SSLVERSION, TLS_1_2),
        Setting::Long(option::PROXY_SSL_VERIFYPEER, 1),
        Setting::Long(option::PROXY_SSL_VERIFYHOST, VERIFY_NAME),
        Setting::Long(option::PROXY_SSLVERSION, TLS_1_2),
    ]);
    if let Some(pem) = only_root {
        // libcurl would read its default folder of roots beside a certificate from memory.
        table.push(Setting::Clear(option::CAPATH));
        table.push(Setting::Certificate(option::CAINFO_BLOB, pem));
    }
}

fn choose_method<'a>(table: &mut Vec<Setting<'a>>, task: &'a TaskSpec) {
    if task.method == c"GET" {
        table.push(Setting::Long(option::HTTPGET, 1));
        return;
    }
    let body = task.body.as_ref().map_or(&[][..], |body| body.bytes());
    // libcurl sends a request again, its body included, when a kept connection dies before the
    // answer, and when an HTTP/2 server refuses the stream or asks for HTTP/1.1. So a request that
    // changes something gets a new connection over HTTP/1.1. It is closed afterwards, or each such
    // request would leave one more connection open.
    table.push(Setting::Long(option::HTTP_VERSION, HTTP_1_1));
    table.push(Setting::Long(option::FRESH_CONNECT, 1));
    table.push(Setting::Long(option::FORBID_REUSE, 1));
    let len = i64::try_from(body.len()).unwrap_or(i64::MAX);
    table.push(Setting::Size(option::POSTFIELDSIZE_LARGE, len));
    table.push(Setting::Body(option::POSTFIELDS, body));
    if task.method != c"POST" {
        table.push(Setting::Text(option::CUSTOMREQUEST, task.method));
    }
}

/// A checked bound is at most `MAX_DEADLINE_MS`, which fits.
fn long(ms: u32) -> i32 {
    i32::try_from(ms).unwrap_or(i32::MAX)
}

fn names(task: &TaskSpec, name: &str) -> bool {
    task.headers
        .iter()
        .any(|(named, _)| named.eq_ignore_ascii_case(name))
}

/// The lines of `CURLOPT_HTTPHEADER`: the request's headers, then `Name:` for each header that
/// libcurl adds by itself and the request does not name, which removes it. No request names
/// `Expect`, as the plugin's check refuses it, so libcurl never waits for a 100 and never sends a
/// request again after a 417.
///
/// # Errors
///
/// [`ErrorCode::Refused`] for a NUL, which the check allows in no header.
pub(crate) fn header_lines(task: &TaskSpec) -> Result<Vec<SecretText>, ErrorCode> {
    let own = task.headers.iter().map(|(name, value)| {
        if value.iter().all(|byte| matches!(byte, b' ' | b'\t')) {
            // `Name:` would remove the header. `Name;` sends it with no value.
            SecretText::of(&[name.as_bytes(), b";"])
        } else {
            SecretText::of(&[name.as_bytes(), b": ", value])
        }
    });
    let removed = ["Expect", "Accept", "Content-Type"]
        .into_iter()
        .filter(|name| !names(task, name))
        .map(|name| SecretText::of(&[name.as_bytes(), b":"]));
    own.chain(removed)
        .collect::<Option<Vec<_>>>()
        .ok_or(ErrorCode::Refused)
}

/// Sets each of `table` with `set`, then runs `perform`. Both return a `CURLcode`.
///
/// # Errors
///
/// [`ErrorCode::Io`] at the first setting that is refused, with nothing sent, and the code of a
/// transfer that failed.
pub(crate) fn send(
    table: &[Setting<'_>],
    mut set: impl FnMut(&Setting<'_>) -> c_int,
    perform: impl FnOnce() -> c_int,
) -> Result<(), ErrorCode> {
    if table.iter().any(|setting| set(setting) != OK) {
        return Err(ErrorCode::Io);
    }
    match perform() {
        OK => Ok(()),
        code => Err(code_of(code)),
    }
}
